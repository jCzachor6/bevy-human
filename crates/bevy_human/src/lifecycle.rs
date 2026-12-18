//! Request intake and one-generation commits. Workers never borrow the world.
//!
//! Each root with a request has one small state machine, kept in `HumanRuntime`.
//! The root shows at most one installed generation and waits for at most one pending
//! generation, whose task runs on a worker. `collect` compares the request of the root
//! with both on every update, and `commit` installs a finished result only while the
//! generation of that result is still the pending one.
//!
//! - A request that differs from the pending one cancels it, even if the new request
//!   cannot be resolved yet. A request that equals the installed one cancels it as well
//!   and keeps the installed generation.
//! - A root without a request cancels its pending generation. The installed one stays.
//! - A failed request is not tried again until the host submits it again.
//!
//! A cancelled task cannot stop, so it runs to its end and its result is dropped.
use crate::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanFailed, HumanReady, HumanRequest,
    assets::HumanRecipeAsset,
    registry::{BuiltBody, HumanPackageRegistry},
};
use bevy::{
    asset::{AssetId, LoadState},
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
use human_core::deform::logical_position_digest;
use human_core::{ErrorCode, HumanError, HumanRecipe, recipe::Skinning, rig::gpu4_weights};

const MAX_ACTIVE_BUILDS: usize = 2;

#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum HumanSet {
    Collect,
    Commit,
}

/// The input of one generation: the recipe and, for an asset, which asset it came from.
#[derive(Clone, PartialEq)]
enum Fingerprint {
    Inline(HumanRecipe),
    Asset(AssetId<HumanRecipeAsset>, HumanRecipe),
}

impl Fingerprint {
    fn recipe(&self) -> &HumanRecipe {
        match self {
            Self::Inline(recipe) | Self::Asset(_, recipe) => recipe,
        }
    }

    /// Whether the request asks for this input. An asset that changed on disk is still the
    /// requested asset: its new recipe makes a new fingerprint, not another request.
    fn is_requested_by(&self, request: &HumanRequest) -> bool {
        match (self, request) {
            (Self::Inline(recipe), HumanRequest::Recipe(requested)) => recipe == &**requested,
            (Self::Asset(id, _), HumanRequest::Asset(handle)) => *id == handle.id(),
            _ => false,
        }
    }
}

/// The generation whose task runs.
struct Pending {
    generation: u64,
    fingerprint: Fingerprint,
}

/// The generation that the root shows. The warnings come back if a later request fails or
/// is cancelled, because the diagnostics of the root describe the latest request.
struct Installed {
    generation: u64,
    fingerprint: Fingerprint,
    warnings: Vec<String>,
}

/// Why the latest attempt of a root failed. The root does not try again until the host
/// submits the request again, except after `NoRegistry`, which made no attempt.
enum Failure {
    /// The app has no `HumanPackageRegistry`. A registry that appears later starts the build.
    NoRegistry,
    /// The recipe asset did not load. The message tells why.
    Load {
        asset: AssetId<HumanRecipeAsset>,
        message: String,
    },
    /// The build or the installation of this input failed.
    Build(Box<Fingerprint>),
}

impl Failure {
    /// Whether the failure is about this request, so that a repeat of it needs no new report.
    fn concerns(&self, request: &HumanRequest) -> bool {
        match (self, request) {
            (Self::NoRegistry, _) => true,
            (Self::Load { asset, .. }, HumanRequest::Asset(handle)) => *asset == handle.id(),
            (Self::Build(fingerprint), request) => fingerprint.is_requested_by(request),
            _ => false,
        }
    }
}

/// The state of one root.
#[derive(Component, Default)]
struct HumanRuntime {
    /// The number of the latest generation. Every build and every failed load takes the
    /// next number, so a number is never reused and a late result cannot match a new one.
    generation: u64,
    /// The generation whose result may still be installed. Replacing or removing the
    /// request clears it, and so does an installation or a failure.
    pending: Option<Pending>,
    /// The generation that is shown. It stays until a newer one is installed.
    installed: Option<Installed>,
    /// The latest attempt, if it failed and nothing newer was started or shown since.
    failed: Option<Failure>,
}

impl HumanRuntime {
    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }
}

enum Resolution {
    Waiting,
    Ready(Box<Fingerprint>),
    Failed(HumanError),
}

/// A request that the host wrote, and whether it wrote it since the last update.
struct Submitted {
    request: HumanRequest,
    resubmitted: bool,
}

struct Job {
    entity: Entity,
    generation: u64,
    task: Task<human_core::HumanResult<BuiltBody>>,
}

#[derive(Resource, Default)]
pub(crate) struct BuildJobs {
    jobs: Vec<Job>,
}

pub fn collect(world: &mut World) {
    let registry = world.get_resource::<HumanPackageRegistry>().cloned();
    let server = world.resource::<AssetServer>().clone();
    for (entity, submitted) in query_roots(world) {
        let Some(Submitted {
            request,
            resubmitted,
        }) = submitted
        else {
            release(world, entity);
            continue;
        };
        ensure_runtime(world, entity);
        match &registry {
            Some(registry) => accept(world, &server, registry, entity, &request, resubmitted),
            None => refuse_without_registry(world, entity, &request),
        }
    }
    refresh_in_flight(world);
}

pub fn commit(world: &mut World) {
    let taken = std::mem::take(&mut world.resource_mut::<BuildJobs>().jobs);
    let mut finished = Vec::new();
    let mut pending = Vec::new();
    for mut job in taken {
        // A running synchronous decoder cannot stop midway through a poll.
        // Keep even despawned roots' jobs in the bound until their buffers are released.
        match future::block_on(future::poll_once(&mut job.task)) {
            Some(result) => finished.push((job.entity, job.generation, result)),
            None => pending.push(job),
        }
    }
    world.resource_mut::<BuildJobs>().jobs = pending;
    for (entity, generation, result) in finished {
        apply(world, entity, generation, result);
    }
    refresh_in_flight(world);
}

/// Every root: the entities that have a request, and the entities that had one. The
/// second kind has no request now, and its pending generation is obsolete.
fn query_roots(world: &mut World) -> Vec<(Entity, Option<Submitted>)> {
    let mut query = world.query_filtered::<
        (Entity, Option<Ref<HumanRequest>>),
        Or<(With<HumanRequest>, With<HumanRuntime>)>,
    >();
    query
        .iter(world)
        .map(|(entity, request)| {
            let submitted = request.map(|request| Submitted {
                resubmitted: request.is_changed(),
                request: HumanRequest::clone(&request),
            });
            (entity, submitted)
        })
        .collect()
}

fn ensure_runtime(world: &mut World, entity: Entity) {
    if world.get::<HumanRuntime>(entity).is_none() {
        world.entity_mut(entity).insert((
            HumanRuntime::default(),
            HumanBuildState::Loading,
            HumanDiagnostics::default(),
        ));
    }
}

fn resolve(world: &World, server: &AssetServer, request: &HumanRequest) -> Resolution {
    match request {
        HumanRequest::Recipe(recipe) => {
            Resolution::Ready(Box::new(Fingerprint::Inline((**recipe).clone())))
        }
        HumanRequest::Asset(handle) => match server.load_state(handle) {
            LoadState::Loaded => match world.get_resource::<Assets<HumanRecipeAsset>>() {
                Some(assets) => assets.get(handle).map_or_else(
                    || {
                        Resolution::Failed(HumanError::new(
                            ErrorCode::HumanMissingAsset,
                            "",
                            "loaded recipe asset is missing",
                        ))
                    },
                    |asset| {
                        Resolution::Ready(Box::new(Fingerprint::Asset(
                            handle.id(),
                            asset.0.recipe().clone(),
                        )))
                    },
                ),
                None => Resolution::Waiting,
            },
            LoadState::Failed(error) => Resolution::Failed(HumanError::new(
                ErrorCode::HumanSyntax,
                "",
                format!("recipe failed to load: {error}"),
            )),
            LoadState::NotLoaded | LoadState::Loading => Resolution::Waiting,
        },
    }
}

/// Compare the request of the root with its generations and start, keep or cancel work.
fn accept(
    world: &mut World,
    server: &AssetServer,
    registry: &HumanPackageRegistry,
    entity: Entity,
    request: &HumanRequest,
    resubmitted: bool,
) {
    match resolve(world, server, request) {
        Resolution::Waiting => wait(world, entity, request),
        Resolution::Failed(error) => refuse(world, server, entity, request, error, resubmitted),
        Resolution::Ready(fingerprint) => {
            decide(world, registry, entity, *fingerprint, resubmitted)
        }
    }
}

/// The recipe of the request is known and can be built.
fn decide(
    world: &mut World,
    registry: &HumanPackageRegistry,
    entity: Entity,
    fingerprint: Fingerprint,
    resubmitted: bool,
) {
    let Some(runtime) = world.get::<HumanRuntime>(entity) else {
        return;
    };
    if let Some(pending) = &runtime.pending
        && pending.fingerprint == fingerprint
    {
        return;
    }
    let installed = runtime
        .installed
        .as_ref()
        .is_some_and(|installed| installed.fingerprint == fingerprint);
    let failed = !installed
        && matches!(&runtime.failed, Some(Failure::Build(failed)) if **failed == fingerprint);
    // Whatever is pending was made for another request.
    cancel_pending(world, entity);
    if installed {
        // A request that equals the installed one needs no build, also when it was
        // submitted again. Only the cloth of the root starts over.
        show_installed(world, entity);
        #[cfg(feature = "tinynedo")]
        if resubmitted && let Some(mut epoch) = world.get_mut::<crate::cloth::ClothEpoch>(entity) {
            epoch.0 = epoch.0.wrapping_add(1);
        }
    } else if !failed || resubmitted {
        start(world, registry, entity, fingerprint);
    }
}

/// The recipe asset of the request has not loaded yet. Work for any other request is
/// obsolete already. The installed generation stays until the asset is built.
fn wait(world: &mut World, entity: Entity, request: &HumanRequest) {
    let Some(runtime) = world.get::<HumanRuntime>(entity) else {
        return;
    };
    if runtime
        .pending
        .as_ref()
        .is_some_and(|pending| pending.fingerprint.is_requested_by(request))
    {
        return;
    }
    let installed = runtime
        .installed
        .as_ref()
        .is_some_and(|installed| installed.fingerprint.is_requested_by(request));
    cancel_pending(world, entity);
    if installed {
        show_installed(world, entity);
        return;
    }
    // Another load of the file can start while the failure is recorded. Its result counts anew.
    forget_failure(world, entity);
    if !matches!(
        world.get::<HumanBuildState>(entity),
        Some(HumanBuildState::Loading)
    ) {
        world.entity_mut(entity).insert(HumanBuildState::Loading);
    }
}

/// The recipe asset of the request failed to load. Submitting the request again loads the
/// file again, once, and waits for the new result.
fn refuse(
    world: &mut World,
    server: &AssetServer,
    entity: Entity,
    request: &HumanRequest,
    error: HumanError,
    resubmitted: bool,
) {
    let HumanRequest::Asset(handle) = request else {
        return;
    };
    let message = error.to_string();
    let known = world
        .get::<HumanRuntime>(entity)
        .and_then(|runtime| match &runtime.failed {
            Some(Failure::Load {
                asset,
                message: reported,
            }) if *asset == handle.id() => Some(*reported == message),
            _ => None,
        });
    cancel_pending(world, entity);
    match known {
        Some(_) if resubmitted => {
            reload(server, handle);
            forget_failure(world, entity);
            world.entity_mut(entity).insert(HumanBuildState::Loading);
        }
        Some(true) => {}
        _ => {
            let generation = next_generation(world, entity);
            let failure = Failure::Load {
                asset: handle.id(),
                message,
            };
            fail(world, entity, generation, error, failure);
        }
    }
}

/// Load the file of a recipe asset again. `reload` would leave the old failure in place
/// until the new load ends, but `load` of a failed asset starts it and says `Loading` at once.
fn reload(server: &AssetServer, handle: &Handle<HumanRecipeAsset>) {
    if let Some(path) = handle.path() {
        drop(server.load::<HumanRecipeAsset>(path.clone()));
    }
}

/// The app has no registry. A root that builds its request, shows it or has failed with it
/// is left as it is. Any other request fails once, and a registry that appears later builds it.
fn refuse_without_registry(world: &mut World, entity: Entity, request: &HumanRequest) {
    let handled = world.get::<HumanRuntime>(entity).is_some_and(|runtime| {
        runtime
            .failed
            .as_ref()
            .is_some_and(|failure| failure.concerns(request))
            || runtime
                .pending
                .as_ref()
                .is_some_and(|pending| pending.fingerprint.is_requested_by(request))
            || runtime
                .installed
                .as_ref()
                .is_some_and(|installed| installed.fingerprint.is_requested_by(request))
    });
    if handled {
        return;
    }
    cancel_pending(world, entity);
    let generation = next_generation(world, entity);
    fail(
        world,
        entity,
        generation,
        HumanError::new(
            ErrorCode::HumanInfrastructure,
            "",
            "install HumanPackageRegistry before requesting a human",
        ),
        Failure::NoRegistry,
    );
}

/// The root has no request. Pending work is obsolete, and the installed generation stays.
fn release(world: &mut World, entity: Entity) {
    cancel_pending(world, entity);
    let installed = world
        .get::<HumanRuntime>(entity)
        .is_some_and(|runtime| runtime.installed.is_some());
    if installed {
        show_installed(world, entity);
    } else {
        show_pending(world, entity);
    }
}

fn cancel_pending(world: &mut World, entity: Entity) {
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity)
        && runtime.pending.is_some()
    {
        runtime.pending = None;
    }
}

fn forget_failure(world: &mut World, entity: Entity) {
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity)
        && runtime.failed.is_some()
    {
        runtime.failed = None;
    }
}

fn next_generation(world: &mut World, entity: Entity) -> u64 {
    world
        .get_mut::<HumanRuntime>(entity)
        .map_or(1, |mut runtime| runtime.next_generation())
}

/// Show the installed generation as the current one, with the diagnostics it had.
fn show_installed(world: &mut World, entity: Entity) {
    forget_failure(world, entity);
    if matches!(
        world.get::<HumanBuildState>(entity),
        Some(HumanBuildState::Ready)
    ) {
        return;
    }
    let Some((generation, warnings)) = world
        .get::<HumanRuntime>(entity)
        .and_then(|runtime| runtime.installed.as_ref())
        .map(|installed| (installed.generation, installed.warnings.clone()))
    else {
        return;
    };
    world.entity_mut(entity).insert(HumanBuildState::Ready);
    if let Some(mut diagnostics) = world.get_mut::<HumanDiagnostics>(entity) {
        diagnostics.errors.clear();
        diagnostics.warnings = warnings;
        diagnostics.generation = generation;
    }
}

/// A root without a request and without a generation has nothing to show.
fn show_pending(world: &mut World, entity: Entity) {
    forget_failure(world, entity);
    if matches!(
        world.get::<HumanBuildState>(entity),
        Some(HumanBuildState::Pending)
    ) {
        return;
    }
    let generation = world
        .get::<HumanRuntime>(entity)
        .map_or(0, |runtime| runtime.generation);
    world.entity_mut(entity).insert((
        HumanBuildState::Pending,
        HumanDiagnostics {
            generation,
            ..default()
        },
    ));
}

/// Start a build of the input as a new generation. This also accepts a retry. If no build
/// slot is free, the next update tries again.
fn start(
    world: &mut World,
    registry: &HumanPackageRegistry,
    entity: Entity,
    fingerprint: Fingerprint,
) {
    forget_failure(world, entity);
    // Obsolete jobs still hold buffers until they finish. Count them in the bound.
    if world.resource::<BuildJobs>().jobs.len() >= MAX_ACTIVE_BUILDS {
        world.entity_mut(entity).insert(HumanBuildState::Loading);
        return;
    }
    let generation = next_generation(world, entity);
    let Some(pool) = AsyncComputeTaskPool::try_get() else {
        fail(
            world,
            entity,
            generation,
            HumanError::new(
                ErrorCode::HumanInfrastructure,
                "",
                "AsyncComputeTaskPool is not initialized",
            ),
            Failure::Build(Box::new(fingerprint)),
        );
        return;
    };
    let recipe = fingerprint.recipe().clone();
    let registry = registry.clone();
    let task = pool.spawn(async move { registry.build(recipe.validate()?) });
    world.resource_mut::<BuildJobs>().jobs.push(Job {
        entity,
        generation,
        task,
    });
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
        runtime.pending = Some(Pending {
            generation,
            fingerprint,
        });
    }
    world.entity_mut(entity).insert(HumanBuildState::Building);
}

/// Take the pending generation if `generation` is that one. A result of any other
/// generation, or of a root that no longer exists, is obsolete.
fn take_pending(world: &mut World, entity: Entity, generation: u64) -> Option<Pending> {
    world
        .get_mut::<HumanRuntime>(entity)?
        .pending
        .take_if(|pending| pending.generation == generation)
}

fn apply(
    world: &mut World,
    entity: Entity,
    generation: u64,
    result: human_core::HumanResult<BuiltBody>,
) {
    let Some(pending) = take_pending(world, entity, generation) else {
        return;
    };
    // The host can write the request after the intake of this update. The next update
    // decides what happens then; this result is not what the root asks for.
    let requested = world
        .get::<HumanRequest>(entity)
        .is_some_and(|request| pending.fingerprint.is_requested_by(request));
    if !requested {
        return;
    }
    let keep_animation = keeps_animation(world, entity, &pending.fingerprint);
    let result =
        result.and_then(|body| install_body(world, entity, generation, body, keep_animation));
    match result {
        Ok(()) => {
            let warnings = world
                .get::<HumanDiagnostics>(entity)
                .map(|diagnostics| diagnostics.warnings.clone())
                .unwrap_or_default();
            if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
                runtime.failed = None;
                runtime.installed = Some(Installed {
                    generation,
                    fingerprint: pending.fingerprint,
                    warnings,
                });
            }
        }
        Err(error) => fail(
            world,
            entity,
            generation,
            error,
            Failure::Build(Box::new(pending.fingerprint)),
        ),
    }
}

/// Whether the new recipe asks for the same animation as the installed one: the same clip,
/// start time, speed, loop and root motion. Then the clip that plays keeps its time, speed and
/// paused state through the rebuild. A recipe that changes any of these starts its clip as it says.
fn keeps_animation(world: &World, entity: Entity, next: &Fingerprint) -> bool {
    world
        .get::<HumanRuntime>(entity)
        .and_then(|runtime| runtime.installed.as_ref())
        .is_some_and(|installed| {
            installed.fingerprint.recipe().pose.animation == next.recipe().pose.animation
        })
}

fn fail(world: &mut World, entity: Entity, generation: u64, error: HumanError, failure: Failure) {
    let previous = world.get::<HumanActive>(entity).is_some();
    world.entity_mut(entity).insert((
        HumanBuildState::Failed(error.clone()),
        HumanDiagnostics {
            errors: vec![error.clone()],
            warnings: Vec::new(),
            generation,
            in_flight: 0,
        },
    ));
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
        runtime.failed = Some(failure);
    }
    world
        .resource_mut::<Messages<HumanFailed>>()
        .write(HumanFailed {
            entity,
            error,
            previous_generation_active: previous,
        });
}

/// Count the tasks of each root that have not finished. A task that was cancelled counts
/// until it ends, whether or not the root still has a request.
fn refresh_in_flight(world: &mut World) {
    let roots: Vec<Entity> = world
        .resource::<BuildJobs>()
        .jobs
        .iter()
        .map(|job| job.entity)
        .collect();
    let mut query = world.query_filtered::<(Entity, &mut HumanDiagnostics), With<HumanRuntime>>();
    for (entity, mut diagnostics) in query.iter_mut(world) {
        let in_flight = roots.iter().filter(|root| **root == entity).count();
        if diagnostics.in_flight != in_flight {
            diagnostics.in_flight = in_flight;
        }
    }
}

/// The parts of a built body every build installs, with or without a renderer.
struct Plan {
    generated: std::sync::Arc<human_core::build::GeneratedHuman>,
    skinning: Option<Skinning>,
    animation: Option<std::sync::Arc<human_core::animation::AdaptedClip>>,
    playback: Option<human_core::animation::ClipPlayback>,
    outfit: std::sync::Arc<human_core::attachment::OutfitAssets>,
    packages: std::sync::Arc<[human_core::recipe::PackagePin]>,
    visible_min_y: f32,
    dimensions: human_core::deform::BodyDimensions,
    skin_stats: crate::HumanSkinning,
}

/// The parts of a built body that only a renderer shows.
#[cfg(feature = "render")]
struct RenderParts {
    surfaces: Vec<crate::surfaces::PreparedSurface>,
    #[cfg(feature = "tinynedo")]
    cloth_profile: bool,
    #[cfg(feature = "tinynedo")]
    profile: crate::cloth::Profile,
    #[cfg(feature = "tinynedo")]
    physics: human_core::recipe::Physics,
    #[cfg(feature = "tinynedo")]
    hair_profile: Option<crate::cloth::HairKind>,
}

/// Install one complete generation. Every step that can fail runs before the first
/// change of the world, so an error leaves the previous generation fully in place: its joints,
/// surfaces, `HumanActive`, `HumanInspection`, sockets and the game state of the root.
///
/// The steps run in this order, so that no system sees a socket that names a despawned joint:
/// the new skeleton, the sockets of the root bound to it, the children of the host moved to it,
/// the surfaces, then the despawn of the previous generation. `keep_animation` says that the
/// recipe plays the same animation as the one before, so a clip that plays goes on.
fn install_body(
    world: &mut World,
    entity: Entity,
    generation: u64,
    body: BuiltBody,
    keep_animation: bool,
) -> human_core::HumanResult<()> {
    #[cfg(feature = "render")]
    if body.surfaces.len() != body.generated.attachments.len() + 1 {
        return Err(HumanError::new(
            ErrorCode::HumanInfrastructure,
            "",
            "prepared surface count differs",
        ));
    }
    let skin_stats = skin_statistics(&body.generated, body.skinning)?;
    #[cfg(feature = "render")]
    let mut render = RenderParts {
        surfaces: body.surfaces,
        #[cfg(feature = "tinynedo")]
        cloth_profile: body.cloth_profile,
        #[cfg(feature = "tinynedo")]
        profile: body.profile,
        #[cfg(feature = "tinynedo")]
        physics: body.physics,
        #[cfg(feature = "tinynedo")]
        hair_profile: body.hair_profile,
    };
    let plan = Plan {
        generated: std::sync::Arc::new(body.generated),
        skinning: body.skinning,
        animation: body.animation,
        playback: body.playback,
        outfit: body.outfit,
        packages: body.packages,
        visible_min_y: body.visible_min_y,
        dimensions: body.dimensions,
        skin_stats,
    };
    let previous = owned_entities(world, entity);
    let orphans = host_children(world, entity, &previous);
    let rig_change = install_skeleton(world, entity, generation, &plan, keep_animation);
    // The previous joints are still alive here. Bind the items to the new ones before they go.
    crate::sockets::rebind_sockets(world, entity);
    keep_host_children(world, entity, orphans);
    #[cfg(feature = "render")]
    let mut warnings = install_surfaces(world, entity, generation, &plan, &mut render);
    #[cfg(not(feature = "render"))]
    let mut warnings = Vec::new();
    for child in previous {
        // A parent joint can already have removed this descendant.
        let _ = world.try_despawn(child);
    }
    #[cfg(feature = "render")]
    finish_render(world, entity, &render);
    warnings.extend(
        plan.generated
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.to_string()),
    );
    if plan.skinning == Some(Skinning::Gpu4) && plan.skin_stats.gpu4_max_discarded_weight > 0.0 {
        warnings.push(format!(
            "gpu4 discarded weight: max {:.6}, total {:.6} across the body and attachments",
            plan.skin_stats.gpu4_max_discarded_weight, plan.skin_stats.gpu4_total_discarded_weight
        ));
    }
    commit_ready(world, entity, generation, plan, warnings, rig_change);
    Ok(())
}

/// Count the weights the GPU path drops and the error of the bind pose. This is the only
/// fallible work of an installation besides the render checks.
fn skin_statistics(
    generated: &human_core::build::GeneratedHuman,
    skinning: Option<Skinning>,
) -> human_core::HumanResult<crate::HumanSkinning> {
    let Some(rig) = generated.rig.as_ref() else {
        return Ok(crate::HumanSkinning::default());
    };
    let gpu = gpu4_weights(&generated.body_weights)?;
    let mut max_discarded = gpu.max_discarded();
    let mut total_discarded = gpu.total_discarded();
    for part in &generated.attachments {
        let gpu = gpu4_weights(&part.skin_weights)?;
        max_discarded = max_discarded.max(gpu.max_discarded());
        total_discarded += gpu.total_discarded();
    }
    Ok(crate::HumanSkinning {
        mode: skinning,
        joints: rig.bones.len(),
        canonical_joints: rig.canonical_joints,
        gpu4_max_discarded_weight: max_discarded,
        gpu4_total_discarded_weight: total_discarded,
        bind_pose_max_error: human_core::rig::bind_pose_max_error_for(
            rig,
            &generated.logical_positions,
        )?,
        attachment_skin_vertices: generated
            .attachments
            .iter()
            .map(|part| part.skin_weights.len())
            .sum(),
    })
}

/// Every entity the plugin created for this root so far.
fn owned_entities(world: &mut World, root: Entity) -> Vec<Entity> {
    let mut query = world.query::<(Entity, &crate::HumanOwned)>();
    query
        .iter(world)
        .filter_map(|(child, owned)| (owned.root == root).then_some(child))
        .collect()
}

/// A child of an entity of the previous generation that the host owns, for example a sword
/// that the host spawned under a joint. `joint` is the name of the old joint, if its parent was one.
struct HostChild {
    entity: Entity,
    joint: Option<String>,
}

/// The children of the previous generation that the plugin did not create. Despawning their
/// parents would despawn them too.
fn host_children(world: &World, root: Entity, previous: &[Entity]) -> Vec<HostChild> {
    let names = world
        .get::<crate::HumanSkeleton>(root)
        .map(|skeleton| skeleton.names.as_slice());
    let mut found = Vec::new();
    for parent in previous {
        let joint = world
            .get::<crate::HumanJoint>(*parent)
            .and_then(|joint| names?.get(joint.index as usize).cloned());
        for child in world.get::<Children>(*parent).into_iter().flatten() {
            if world.get::<crate::HumanOwned>(*child).is_none() {
                found.push(HostChild {
                    entity: *child,
                    joint: joint.clone(),
                });
            }
        }
    }
    found
}

/// Move the children of the host to the new generation, before the old one is despawned.
/// A child of a joint goes to the joint of the same name and keeps its local transform. Any
/// other child goes to the root and keeps its place in the world.
fn keep_host_children(world: &mut World, root: Entity, children: Vec<HostChild>) {
    let joints: Vec<(String, Entity)> = world
        .get::<crate::HumanSkeleton>(root)
        .map(|skeleton| {
            skeleton
                .names
                .iter()
                .cloned()
                .zip(skeleton.joints.iter().copied())
                .collect()
        })
        .unwrap_or_default();
    let root_world = world_transform(world, root);
    for child in children {
        let joint = child.joint.and_then(|name| {
            joints
                .iter()
                .find_map(|(joint, entity)| (*joint == name).then_some(*entity))
        });
        if let Some(joint) = joint {
            world.entity_mut(child.entity).insert(ChildOf(joint));
            continue;
        }
        let local = world_transform(world, child.entity)
            .zip(root_world)
            .map(|(child_world, root_world)| child_world.reparented_to(&root_world));
        let mut moved = world.entity_mut(child.entity);
        moved.insert(ChildOf(root));
        if let Some(local) = local {
            moved.insert(local);
        }
    }
}

/// The world transform of an entity, from the local transforms of it and its ancestors. The
/// stored `GlobalTransform` can be one frame old.
fn world_transform(world: &World, entity: Entity) -> Option<GlobalTransform> {
    let mut global = GlobalTransform::from(*world.get::<Transform>(entity)?);
    let mut current = entity;
    while let Some(parent) = world.get::<ChildOf>(current) {
        current = parent.parent();
        global = *world.get::<Transform>(current)? * global;
    }
    Some(global)
}

/// Replace the skeleton, the pose and the drivers of the root. A rebuild can remove a rig,
/// clip, or face layer, so no driver whose joint list belongs to the old skeleton stays.
///
/// A recipe that plays the same clip as the one before (`keep_animation`) on a compatible rig
/// continues it: the new `HumanAnimation` takes the time, the speed and the paused state of the
/// old one, and its root motion starts at that time. Returns how the new rig relates to the old.
fn install_skeleton(
    world: &mut World,
    entity: Entity,
    generation: u64,
    plan: &Plan,
    keep_animation: bool,
) -> crate::HumanRigChange {
    let generated = &plan.generated;
    let (before, animation) = {
        let mut root = world.entity_mut(entity);
        let before = root.take::<crate::HumanSkeleton>();
        let animation = root.take::<crate::HumanAnimation>();
        root.remove::<(
            crate::HumanFacialPose,
            crate::HumanRootMotion,
            crate::HumanJointRoles,
        )>();
        (before, animation)
    };
    let Some(rig) = generated.rig.as_ref() else {
        return crate::HumanRigChange::between(before.as_ref(), None);
    };
    let mut joints = Vec::with_capacity(rig.bones.len());
    for (index, bone) in rig.bones.iter().enumerate() {
        let parent = bone
            .parent
            .map(|parent| joints[parent as usize])
            .unwrap_or(entity);
        let local = generated
            .pose
            .as_ref()
            .and_then(|pose| pose.local.get(index))
            .copied()
            .unwrap_or(bone.rest_local);
        let joint = world
            .spawn((
                ChildOf(parent),
                crate::HumanOwned {
                    root: entity,
                    generation,
                },
                crate::HumanJoint {
                    root: entity,
                    generation,
                    index: index as u32,
                },
                Transform::from_matrix(local.matrix()),
            ))
            .id();
        // Bevy stops propagating at an entity without a `Visibility`, so a joint needs one
        // to pass a hidden root or parent on to the items under it.
        #[cfg(feature = "render")]
        world.entity_mut(joint).insert(Visibility::Inherited);
        joints.push(joint);
    }
    let skeleton = crate::HumanSkeleton {
        root: entity,
        generation,
        names: rig.bones.iter().map(|bone| bone.name.clone()).collect(),
        joints: joints.clone(),
        inverse_binds: std::sync::Arc::new(rig.inverse_binds.clone()),
        canonical_joints: rig.canonical_joints,
        signature: rig.signature,
    };
    let rig_change = crate::HumanRigChange::between(before.as_ref(), Some(&skeleton));
    let roles = crate::HumanJointRoles::resolve(rig.roles(), &skeleton);
    world.entity_mut(entity).insert((skeleton, roles));
    if let Some(clip) = plan.animation.clone() {
        let base_local = generated
            .pose
            .as_ref()
            .map(|pose| pose.base_local.clone())
            .unwrap_or_else(|| rig.bones.iter().map(|bone| bone.rest_local).collect());
        let mut next = crate::HumanAnimation::new(
            entity,
            joints.clone(),
            clip,
            plan.playback.clone().unwrap_or_default(),
            base_local,
        );
        if keep_animation
            && rig_change == crate::HumanRigChange::Compatible
            && let Some(previous) = animation.as_ref()
        {
            next.continue_from(previous);
        }
        world
            .entity_mut(entity)
            .insert((next, crate::HumanRootMotion::default()));
    } else if world.get::<crate::HumanGameDriven>(entity).is_some() {
        // The game layer writes an identity root motion for the actor that it drives.
        world
            .entity_mut(entity)
            .insert(crate::HumanRootMotion::default());
    }
    if let Some(pose) = generated.pose.as_ref()
        && !pose.face.mask.is_empty()
    {
        world.entity_mut(entity).insert(crate::HumanFacialPose::new(
            entity,
            joints.clone(),
            pose.face.clone(),
        ));
    }
    rig_change
}

/// Mark the generation as the one shown and report it. The counts come from the
/// generated geometry, so they do not depend on a renderer.
fn commit_ready(
    world: &mut World,
    entity: Entity,
    generation: u64,
    plan: Plan,
    mut warnings: Vec<String>,
    rig_change: crate::HumanRigChange,
) {
    let Plan {
        generated,
        outfit,
        packages,
        visible_min_y,
        dimensions,
        skin_stats,
        ..
    } = plan;
    let render_vertices = generated.body.positions.len()
        + generated
            .attachments
            .iter()
            .map(|part| part.geometry.positions.len())
            .sum::<usize>();
    let triangles = (generated.body.indices.len()
        + generated
            .attachments
            .iter()
            .map(|part| part.geometry.indices.len())
            .sum::<usize>())
        / 3;
    warnings.sort();
    warnings.dedup();
    crate::dimensions::install(world, entity, dimensions);
    world.entity_mut(entity).insert((
        HumanBuildState::Ready,
        HumanActive {
            generation,
            build_key: generated.build_key,
            logical_vertices: generated.logical_positions.len(),
            render_vertices,
            triangles,
            rest_bounds: generated.rest_bounds,
            visible_min_y,
            position_digest: logical_position_digest(&generated.logical_positions),
            rig_change,
        },
        HumanDiagnostics {
            errors: Vec::new(),
            warnings,
            generation,
            in_flight: 0,
        },
        skin_stats,
        crate::HumanInspection {
            generated,
            outfit,
            packages,
        },
    ));
    world
        .resource_mut::<Messages<HumanReady>>()
        .write(HumanReady { entity, generation });
}

/// Add the images, materials, meshes and skins of the surfaces under the root. Returns
/// the warnings of the materials.
#[cfg(feature = "render")]
fn install_surfaces(
    world: &mut World,
    entity: Entity,
    generation: u64,
    plan: &Plan,
    render: &mut RenderParts,
) -> Vec<String> {
    use bevy::render::render_resource::Face;
    let joint_entities = world
        .get::<crate::HumanSkeleton>(entity)
        .map(|skeleton| skeleton.joints.clone())
        .unwrap_or_default();
    let generated = &plan.generated;
    let skinning = plan.skinning;
    let inverse_bindposes = generated.rig.as_ref().map(|rig| {
        world
            .resource_mut::<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>()
            .add(bevy::mesh::skinning::SkinnedMeshInverseBindposes::from(
                rig.inverse_binds.clone(),
            ))
    });
    let mut warnings = Vec::new();
    // Keep fitted tangents so the host can enable cloth after the body is installed.
    #[cfg(feature = "tinynedo")]
    let pose_tangents = (render.profile.eligible
        || (render.cloth_profile
            && generated
                .attachments
                .iter()
                .any(|a| a.asset.as_str() == crate::cloth::TUNIC)))
        && crate::cloth::live_renderer(world)
        && skinning == Some(Skinning::CpuFull);
    // All fallible decoding and tangent work finished in the worker. Install one complete generation.
    for (index, surface) in std::mem::take(&mut render.surfaces).into_iter().enumerate() {
        warnings.extend(
            surface
                .material
                .diagnostics
                .iter()
                .map(|message| format!("{}: {message}", surface.material.id)),
        );
        let [
            color,
            normal,
            occlusion,
            surface_map,
            coat,
            thickness,
            anisotropy,
        ] = surface
            .images
            .map(|image| image.map(|image| world.resource_mut::<Assets<Image>>().add(image)));
        let data = surface.material;
        let mut material = StandardMaterial {
            base_color: Color::srgba(
                data.color_srgba[0],
                data.color_srgba[1],
                data.color_srgba[2],
                data.color_srgba[3],
            ),
            base_color_texture: color,
            normal_map_texture: normal,
            occlusion_texture: occlusion,
            flip_normal_map_y: data.flip_normal_y,
            perceptual_roughness: data.roughness,
            metallic: data.metallic,
            double_sided: data.double_sided,
            cull_mode: if data.double_sided {
                None
            } else {
                Some(Face::Back)
            },
            alpha_mode: if let Some(cutoff) = data.alpha_cutoff {
                AlphaMode::Mask(cutoff)
            } else if data.alpha_blend {
                AlphaMode::Blend
            } else {
                AlphaMode::Opaque
            },
            ..default()
        };
        if let Some(finish) = surface.hair {
            // The afro consists of intersecting cards in one draw. Depth
            // coverage keeps the silhouette independent of triangle order.
            if finish.volume {
                material.alpha_mode = AlphaMode::AlphaToCoverage;
                // Keep both faces visible without reversing the outward normal.
                material.double_sided = false;
                material.cull_mode = None;
            }
            material.reflectance = finish.reflectance;
            material.anisotropy_strength = finish.anisotropy;
            material.anisotropy_rotation = finish.rotation;
        }
        crate::surfaces::apply_maps(
            &mut material,
            &surface.kinds,
            &crate::surfaces::MapImages {
                surface: surface_map,
                coat,
                thickness,
                anisotropy,
            },
        );
        // Light that passes through a thin part comes only from where the light reaches
        // its other side.
        let transmits = material.diffuse_transmission > 0.0;
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(material);
        // Preserve the fitted MikkTSpace tangent, including the sign at each UV seam.
        let keep_tangents = skinning == Some(Skinning::CpuFull)
            && (surface.hair.is_some() || surface.kinds.contains(&human_face::MapKind::Anisotropy));
        #[cfg(feature = "tinynedo")]
        let keep_tangents = keep_tangents || (index == 0 && pose_tangents);
        let fitted = match surface.mesh.attribute(Mesh::ATTRIBUTE_TANGENT) {
            Some(bevy::mesh::VertexAttributeValues::Float32x4(rest)) if keep_tangents => {
                Some(crate::skin::FittedTangents(rest.clone()))
            }
            _ => None,
        };
        let mesh = world.resource_mut::<Assets<Mesh>>().add(surface.mesh);
        let part = if index == 0 {
            crate::HumanPart::Body
        } else {
            crate::HumanPart::Attachment(generated.attachments[index - 1].asset.clone())
        };
        // A part inherits the visibility of the root unless the root keeps it hidden.
        let visibility = if world
            .get::<crate::HumanHiddenParts>(entity)
            .is_some_and(|hidden| hidden.is_hidden(&part))
        {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        let mesh_entity = world
            .spawn((
                ChildOf(entity),
                crate::HumanOwned {
                    root: entity,
                    generation,
                },
                part,
                Transform::default(),
                Mesh3d(mesh),
                MeshMaterial3d(material),
                visibility,
            ))
            .id();
        if transmits {
            world
                .entity_mut(mesh_entity)
                .insert(bevy::light::TransmittedShadowReceiver);
        }
        if let Some(tangents) = fitted {
            world.entity_mut(mesh_entity).insert(tangents);
        }
        #[cfg(feature = "tinynedo")]
        if let Some(kind) = render.hair_profile
            && index > 0
            && generated.attachments[index - 1].asset.as_str() == kind.asset()
        {
            world.entity_mut(mesh_entity).insert(kind);
        }
        #[cfg(feature = "tinynedo")]
        if render.cloth_profile
            && index > 0
            && generated.attachments[index - 1].asset.as_str() == crate::cloth::TUNIC
        {
            world.entity_mut(mesh_entity).insert(crate::cloth::Tunic);
        }
        if let Some(rig) = generated.rig.as_ref() {
            match skinning {
                Some(Skinning::Gpu4) => {
                    world.entity_mut(mesh_entity).insert((
                        bevy::mesh::skinning::SkinnedMesh {
                            inverse_bindposes: inverse_bindposes
                                .clone()
                                .expect("gpu4 has an inverse bind asset"),
                            joints: joint_entities.clone(),
                        },
                        bevy::camera::visibility::DynamicSkinnedMeshBounds,
                    ));
                }
                Some(Skinning::CpuFull) => {
                    let weights = if index == 0 {
                        generated.body_weights.clone()
                    } else {
                        generated.attachments[index - 1].skin_weights.clone()
                    };
                    let rest = if index == 0 {
                        &generated.body
                    } else {
                        &generated.attachments[index - 1].geometry
                    };
                    let mut skin =
                        crate::HumanCpuSkin::from_rig(entity, rig, &joint_entities, weights, rest);
                    if let Some(normals) = surface.volume_normals {
                        std::sync::Arc::make_mut(&mut skin.rest_geometry).normals = normals;
                    }
                    world.entity_mut(mesh_entity).insert(skin);
                }
                None => {}
            }
        }
    }
    warnings
}

/// Hand the cloth of the recipe to the host, after the previous generation has gone. The
/// root inherits the visibility of its parent unless the host has set one.
#[cfg(feature = "render")]
fn finish_render(world: &mut World, entity: Entity, render: &RenderParts) {
    if world.get::<Visibility>(entity).is_none() {
        world.entity_mut(entity).insert(Visibility::Inherited);
    }
    #[cfg(feature = "tinynedo")]
    crate::cloth::install(world, entity, render.profile, render.physics);
    #[cfg(not(feature = "tinynedo"))]
    let _ = render;
}

/// Set the visibility of the parts of each root whose `HumanHiddenParts` changed or was
/// removed. Runs before the visibility propagation, so a change shows in the same frame.
#[cfg(feature = "render")]
pub(crate) fn apply_hidden_parts(
    changed: Query<Entity, Changed<crate::HumanHiddenParts>>,
    mut removed: RemovedComponents<crate::HumanHiddenParts>,
    hidden: Query<&crate::HumanHiddenParts>,
    mut parts: Query<(&crate::HumanOwned, &crate::HumanPart, &mut Visibility)>,
) {
    let mut roots: Vec<Entity> = changed.iter().collect();
    roots.extend(removed.read());
    if roots.is_empty() {
        return;
    }
    for (owned, part, mut visibility) in &mut parts {
        if !roots.contains(&owned.root) {
            continue;
        }
        let is_hidden = hidden
            .get(owned.root)
            .is_ok_and(|hidden| hidden.is_hidden(part));
        visibility.set_if_neq(if is_hidden {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

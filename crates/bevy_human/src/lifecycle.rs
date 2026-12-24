//! Request intake and one-generation commits. Workers never borrow the world.
//!
//! Change detection and asset events wake requests. A root has one installed
//! generation and at most one subscription. Only that subscription may commit.
mod queue;
#[cfg(all(test, feature = "render", feature = "ips"))]
mod stage_tests;
use crate::{
    HumanActive, HumanBuildState, HumanComplete, HumanDiagnostics, HumanFailed, HumanProgressive,
    HumanReady, HumanRequest, HumanStage,
    assets::HumanRecipeAsset,
    registry::{BuiltBody, HumanPackageRegistry},
};
use bevy::{
    asset::{AssetId, LoadState},
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
pub(crate) use queue::{BuildJobs, RequestChanges, commit, watch};
pub use queue::{HumanBuildFocus, HumanResourceLimits};
use std::sync::Arc;

use human_core::{ErrorCode, HumanError, HumanRecipe, recipe::Skinning, rig::gpu4_weights};

#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum HumanSet {
    Collect,
    Commit,
}

/// The input of one generation: the recipe and, for an asset, which asset it came from.
#[derive(Clone, PartialEq)]
enum Fingerprint {
    Inline(Arc<HumanRecipe>),
    Asset(AssetId<HumanRecipeAsset>, Arc<HumanRecipe>),
}

impl Fingerprint {
    fn current(&self, world: &World, root: Entity) -> bool {
        if !world
            .get::<HumanRequest>(root)
            .is_some_and(|request| self.is_requested_by(request))
        {
            return false;
        }
        match self {
            Self::Inline(_) => true,
            Self::Asset(id, recipe) => {
                world
                    .resource::<Assets<HumanRecipeAsset>>()
                    .get(*id)
                    .is_some_and(|asset| asset.0.recipe() == recipe.as_ref())
                    && !matches!(
                        world.resource::<AssetServer>().load_state(*id),
                        LoadState::Failed(_)
                    )
            }
        }
    }

    fn shared(&self) -> Arc<HumanRecipe> {
        match self {
            Self::Inline(recipe) | Self::Asset(_, recipe) => recipe.clone(),
        }
    }

    fn recipe(&self) -> &HumanRecipe {
        match self {
            Self::Inline(recipe) | Self::Asset(_, recipe) => recipe,
        }
    }

    /// Whether the request asks for this input. An asset that changed on disk is still the
    /// requested asset: its new recipe makes a new fingerprint, not another request.
    fn is_requested_by(&self, request: &HumanRequest) -> bool {
        match (self, request) {
            (Self::Inline(recipe), HumanRequest::Recipe(requested)) => {
                recipe.as_ref() == &**requested
            }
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
    sources: Arc<[human_core::export::SourceLock]>,
    generation: u64,
    fingerprint: Fingerprint,
    warnings: Vec<String>,
    variant: Arc<crate::registry::Variant>,
}

/// Use only committed inputs, including while a replacement is pending or failed.
pub(crate) fn installed(
    world: &World,
    root: Entity,
) -> Option<(&HumanRecipe, &[human_core::export::SourceLock])> {
    let current = world.get::<HumanRuntime>(root)?.installed.as_ref()?;
    Some((current.fingerprint.recipe(), &current.sources))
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
    Build(Fingerprint),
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
pub(crate) struct HumanRuntime {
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
    pub(crate) fn installed_recipe(&self) -> Option<&HumanRecipe> {
        Some(self.installed.as_ref()?.fingerprint.recipe())
    }

    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }
}

enum Resolution {
    Waiting,
    Ready(Fingerprint),
    Failed(HumanError),
}

pub(crate) fn collect(world: &mut World) {
    if world.is_resource_changed::<HumanPackageRegistry>()
        && let Some(registry) = world.get_resource::<HumanPackageRegistry>()
    {
        #[cfg(feature = "render")]
        let relief = world
            .contains_resource::<crate::surfaces::Draws>()
            .then(|| {
                let disk = world.get_resource::<crate::HumanDiskCache>().cloned();
                (crate::surfaces::blocks::Blocks::of_device(world), disk)
            });
        registry.read_ahead(move || {
            #[cfg(feature = "render")]
            if let Some((blocks, disk)) = relief {
                crate::shading::prepare_relief(blocks, disk.as_ref());
            }
        });
    }
    let changes = std::mem::take(&mut world.resource_mut::<RequestChanges>().dirty);
    if !changes.is_empty() {
        let registry = world.get_resource::<HumanPackageRegistry>().cloned();
        let server = world.resource::<AssetServer>().clone();
        for (entity, resubmitted) in changes {
            let Some(request) = world.get::<HumanRequest>(entity).cloned() else {
                if world.get::<HumanRuntime>(entity).is_some() {
                    release(world, entity);
                }
                continue;
            };
            ensure_runtime(world, entity);
            match &registry {
                Some(registry) => match request {
                    HumanRequest::Recipe(recipe) => decide(
                        world,
                        registry,
                        entity,
                        Fingerprint::Inline(Arc::from(recipe)),
                        resubmitted,
                    ),
                    HumanRequest::Asset(ref handle) => match resolve(world, &server, handle) {
                        Resolution::Waiting => wait(world, entity, &request),
                        Resolution::Failed(error) => {
                            refuse(world, &server, entity, &request, error, resubmitted)
                        }
                        Resolution::Ready(fingerprint) => {
                            decide(world, registry, entity, fingerprint, resubmitted)
                        }
                    },
                },
                None => refuse_without_registry(world, entity, &request),
            }
        }
    }
    queue::dispatch(world);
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

fn resolve(world: &World, server: &AssetServer, handle: &Handle<HumanRecipeAsset>) -> Resolution {
    match server.load_state(handle) {
        LoadState::Loaded | LoadState::NotLoaded => {
            if let Some(asset) = world.resource::<Assets<HumanRecipeAsset>>().get(handle) {
                Resolution::Ready(Fingerprint::Asset(
                    handle.id(),
                    Arc::new(asset.0.recipe().clone()),
                ))
            } else if matches!(server.load_state(handle), LoadState::Loaded) {
                Resolution::Failed(HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    "",
                    "loaded recipe asset is missing",
                ))
            } else {
                Resolution::Waiting
            }
        }
        LoadState::Failed(error) => Resolution::Failed(HumanError::new(
            ErrorCode::HumanSyntax,
            "",
            format!("recipe failed to load: {error}"),
        )),
        LoadState::Loading => Resolution::Waiting,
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
    if !installed
        && let Some(old) = &runtime.installed
        && fingerprint
            .recipe()
            .same_build_inputs(old.fingerprint.recipe())
        && fingerprint.recipe().clone().validate().is_ok()
    {
        cancel_pending(world, entity);
        world
            .get_mut::<HumanRuntime>(entity)
            .unwrap()
            .installed
            .as_mut()
            .unwrap()
            .fingerprint = fingerprint;
        show_installed(world, entity);
        return;
    }
    let failed = !installed
        && matches!(&runtime.failed, Some(Failure::Build(failed)) if *failed == fingerprint);
    // Whatever is pending was made for another request.
    cancel_pending(world, entity);
    if installed {
        // A request that equals the installed one needs no build, also when it was
        // submitted again. Only the solvers of the root start over.
        show_installed(world, entity);
        #[cfg(feature = "render")]
        if resubmitted
            && let Some(mut epoch) = world.get_mut::<crate::simulation::SimulationEpoch>(entity)
        {
            epoch.next();
        }
    } else if !failed || resubmitted {
        queue::enqueue(world, registry, entity, fingerprint);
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

/// The root has no request. Pending work is obsolete, and the installed generation stays. Only the
/// rest of a generation that shows a simple form goes on.
fn release(world: &mut World, entity: Entity) {
    let completes = world.get::<HumanRuntime>(entity).is_some_and(|runtime| {
        let installed = runtime.installed.as_ref().map(|of| of.generation);
        installed.is_some() && installed == runtime.pending.as_ref().map(|of| of.generation)
    });
    if !completes {
        cancel_pending(world, entity);
    }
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
    sub: &mut queue::Subscriber,
    result: human_core::HumanResult<&BuiltBody>,
) {
    let (entity, generation) = (sub.root, sub.generation);
    let Some(pending) = take_pending(world, entity, generation) else {
        return;
    };
    let keep_animation = keeps_animation(world, entity, &pending.fingerprint);
    let result = result.map(|body| {
        install_body(
            world,
            entity,
            generation,
            body,
            keep_animation,
            &pending.fingerprint,
            #[cfg(feature = "render")]
            std::mem::take(&mut sub.uploads),
        );
        (body.variant.clone(), body.sources.clone())
    });
    match result {
        Ok((variant, sources)) => {
            let warnings = world
                .get::<HumanDiagnostics>(entity)
                .map(|diagnostics| diagnostics.warnings.clone())
                .unwrap_or_default();
            if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
                runtime.failed = None;
                runtime.installed = Some(Installed {
                    sources,
                    generation,
                    fingerprint: pending.fingerprint,
                    warnings,
                    variant,
                });
            }
        }
        Err(error) => fail(
            world,
            entity,
            generation,
            error,
            Failure::Build(pending.fingerprint),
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

/// All fallible work, including admission and staging, is complete. Retire only
/// displaced entities, and move host children before removing their parents.
fn install_body(
    world: &mut World,
    entity: Entity,
    generation: u64,
    body: &BuiltBody,
    keep_animation: bool,
    next: &Fingerprint,
    #[cfg(feature = "render")] uploads: crate::surfaces::Uploads,
) {
    let variant = &body.variant;
    let keys = &variant.products.keys;
    #[cfg(feature = "render")]
    let completes = world
        .get::<HumanActive>(entity)
        .is_some_and(|active| active.generation == generation);
    let old = world
        .get::<HumanRuntime>(entity)
        .and_then(|r| r.installed.as_ref());
    let reuse = old.is_some_and(|old| {
        old.variant.products.keys.coverage == keys.coverage
            && old.variant.skin_stats.mode == body.skinning
            && variant.products.generated.rig.as_ref().is_none_or(|rig| {
                world.get::<crate::HumanSkeleton>(entity).is_some_and(|s| {
                    s.signature == rig.signature
                        && s.joints.len() == rig.bones.len()
                        && s.joints.iter().all(|j| {
                            world.get::<crate::HumanJoint>(*j).is_some()
                                && world.get::<crate::HumanOwned>(*j).is_some()
                        })
                })
            })
    });
    let keep_pose = reuse
        && keep_animation
        && old.is_some_and(|old| {
            old.variant.products.keys.pose == keys.pose
                && old.variant.products.keys.clip == keys.clip
        });
    let keep_clips = old
        .filter(|old| {
            old.variant.products.keys.rig == keys.rig
                && old.fingerprint.recipe().packages == next.recipe().packages
        })
        .map(|old| old.generation);
    let mut previous = owned_entities(world, entity);
    previous.retain(|child| {
        #[cfg(feature = "render")]
        if uploads.keeps(*child) {
            return false;
        }
        !(reuse && world.get::<crate::HumanJoint>(*child).is_some())
    });
    let orphans = host_children(world, entity, &previous);
    let rig_change = install_skeleton(
        world,
        entity,
        generation,
        body,
        keep_animation,
        reuse,
        keep_pose,
    );
    if let Some(before) = keep_clips {
        crate::game::reuse_clips(world, entity, before, generation);
    }
    crate::sockets::rebind_sockets(world, entity);
    keep_host_children(world, entity, orphans);
    #[cfg(feature = "render")]
    let mut warnings = uploads.install(world, entity, generation, body);
    #[cfg(not(feature = "render"))]
    let mut warnings = Vec::new();
    for child in previous {
        #[cfg(feature = "render")]
        if completes && world.get::<crate::surfaces::Binding>(child).is_some() {
            crate::surfaces::leaving::begin(world, child);
            continue;
        }
        let _ = world.try_despawn(child);
    }
    #[cfg(feature = "render")]
    if world.get::<Visibility>(entity).is_none() {
        world.entity_mut(entity).insert(Visibility::Inherited);
    }
    #[cfg(feature = "render")]
    {
        let rig = variant.products.generated.rig.as_ref();
        crate::jelly::install(world, entity, next.recipe(), rig);
    }
    #[cfg(feature = "hair-motion")]
    crate::hair_motion::install(world, entity, next.recipe(), keys);
    #[cfg(feature = "cloth-motion")]
    {
        let wanted = next.recipe().physics.cloth.enabled;
        crate::cloth_motion::install(world, entity, &variant.outfit, wanted, keys);
        crate::cloth_motion::dress(world, entity, body.surfaces.cloth.as_ref());
    }
    warnings.extend(
        variant
            .products
            .generated
            .diagnostics
            .iter()
            .map(ToString::to_string),
    );
    if body.skinning == Some(Skinning::Gpu4) && variant.skin_stats.gpu4_max_discarded_weight > 0.0 {
        warnings.push(format!(
            "gpu4 discarded weight: max {:.6}, total {:.6} across the body and attachments",
            variant.skin_stats.gpu4_max_discarded_weight,
            variant.skin_stats.gpu4_total_discarded_weight
        ));
    }
    commit_ready(world, entity, generation, body, warnings, rig_change);
    #[cfg(feature = "render")]
    if body.surfaces.has_source() {
        crate::lod::remember(world, entity, generation, body);
    }
}

/// Count the weights the GPU path drops and the error of the bind pose. Run this on the worker.
pub(super) fn skin_statistics(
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
pub(crate) fn world_transform(world: &World, entity: Entity) -> Option<GlobalTransform> {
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
    plan: &BuiltBody,
    keep_animation: bool,
    reuse: bool,
    keep_pose: bool,
) -> crate::HumanRigChange {
    let generated = &plan.variant.products.generated;
    // The clothes can change without the skeleton.
    match &plan.variant.outline {
        Some(outline) => {
            let room = crate::playback::ArmRoom::new(outline.clone());
            world.entity_mut(entity).insert(room);
        }
        None => {
            world
                .entity_mut(entity)
                .remove::<crate::playback::ArmRoom>();
        }
    }
    if reuse && let Some(mut skeleton) = world.get_mut::<crate::HumanSkeleton>(entity) {
        skeleton.generation = generation;
        let joints = skeleton.joints.clone();
        for joint in joints {
            world
                .get_mut::<crate::HumanJoint>(joint)
                .unwrap()
                .generation = generation;
            world
                .get_mut::<crate::HumanOwned>(joint)
                .unwrap()
                .generation = generation;
        }
        if let Some(mut roles) = world.get_mut::<crate::HumanJointRoles>(entity) {
            roles.generation = generation;
        }
        if keep_pose {
            return crate::HumanRigChange::Compatible;
        }
    }
    let (before, animation) = {
        let mut root = world.entity_mut(entity);
        let before = root.take::<crate::HumanSkeleton>();
        let animation = root.take::<crate::HumanAnimation>();
        root.remove::<(
            crate::HumanFacialPose,
            crate::HumanRootMotion,
            crate::HumanJointRoles,
            crate::playback::SkinHelpers,
        )>();
        (before, animation)
    };
    let Some(rig) = generated.rig.as_ref() else {
        return crate::HumanRigChange::between(before.as_ref(), None);
    };
    let hosted = world.get::<crate::HumanHostPose>(entity).is_some();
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
        if reuse && let Some(old) = &before {
            let joint = old.joints[index];
            if !hosted || index >= rig.canonical_joints {
                world
                    .entity_mut(joint)
                    .insert(Transform::from_matrix(local.matrix()));
            }
            joints.push(joint);
            continue;
        }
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
        inverse_binds: plan.variant.inverse_binds.clone(),
        canonical_joints: rig.canonical_joints,
        signature: rig.signature,
    };
    let rig_change = crate::HumanRigChange::between(before.as_ref(), Some(&skeleton));
    let roles = crate::HumanJointRoles::resolve(rig.roles(), &skeleton);
    let helpers = crate::playback::SkinHelpers::new(rig, &joints);
    world.entity_mut(entity).insert((skeleton, roles, helpers));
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
    plan: &BuiltBody,
    mut warnings: Vec<String>,
    rig_change: crate::HumanRigChange,
) {
    let variant = &plan.variant;
    let generated = &variant.products.generated;
    // The rest of a generation that is there in a simple form.
    let completes = world
        .get::<HumanActive>(entity)
        .is_some_and(|active| active.generation == generation);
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
    if let Some(reason) = &variant.rebuild_reason {
        warnings.push(format!(
            "prebuilt variant rejected, rebuilt from pinned packages: {reason}"
        ));
    }
    warnings.sort();
    warnings.dedup();
    if world
        .get::<crate::HumanFittedDimensions>(entity)
        .is_none_or(|fitted| fitted.0 != variant.dimensions)
    {
        crate::dimensions::install(world, entity, variant.dimensions);
    }
    world.entity_mut(entity).insert((
        HumanBuildState::Ready,
        variant.source,
        HumanActive {
            generation,
            build_key: generated.build_key,
            logical_vertices: generated.logical_positions.len(),
            render_vertices,
            triangles,
            rest_bounds: generated.rest_bounds,
            visible_min_y: variant.visible_min_y,
            position_digest: variant.position_digest,
            rig_change,
        },
        HumanDiagnostics {
            errors: Vec::new(),
            warnings,
            generation,
            in_flight: 0,
        },
        variant.skin_stats.clone(),
        plan.times,
        plan.stage,
        crate::HumanInspection {
            hair: variant.products.hair.clone(),
            generated: generated.clone(),
            outfit: variant.outfit.clone(),
            packages: plan.packages.clone(),
        },
    ));
    if !completes {
        world
            .resource_mut::<Messages<HumanReady>>()
            .write(HumanReady { entity, generation });
    }
    if plan.stage == HumanStage::Complete {
        world
            .resource_mut::<Messages<HumanComplete>>()
            .write(HumanComplete { entity, generation });
    }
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

/// Replacing visuals must never touch a joint, a socket binding or a pose driver.
#[cfg(feature = "render")]
pub(crate) fn swap_visuals(
    world: &mut World,
    root: Entity,
    generation: u64,
    body: &BuiltBody,
    uploads: crate::surfaces::Uploads,
) {
    let previous: Vec<_> = world
        .get::<Children>(root)
        .into_iter()
        .flatten()
        .copied()
        .filter(|&child| {
            world.get::<crate::surfaces::Binding>(child).is_some()
                && world
                    .get::<crate::HumanOwned>(child)
                    .is_some_and(|o| o.root == root && o.generation == generation)
                && !uploads.keeps(child)
        })
        .collect();
    let orphans = host_children(world, root, &previous);
    keep_host_children(world, root, orphans);
    if let Some(mut epoch) = world.get_mut::<crate::simulation::SimulationEpoch>(root) {
        epoch.next();
    }
    uploads.install(world, root, generation, body);
    #[cfg(feature = "cloth-motion")]
    crate::cloth_motion::dress(world, root, body.surfaces.cloth.as_ref());
    for child in previous {
        crate::surfaces::retire(world, child);
        let _ = world.try_despawn(child);
    }
}

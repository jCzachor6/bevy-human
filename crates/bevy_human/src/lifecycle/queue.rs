//! One job per requested recipe. Subscriptions, upload progress and generations are
//! private to each actor. A synchronous decoder occupies its slot until it returns.
use super::*;
use bevy::asset::{AssetEvent, AssetLoadFailedEvent};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Bounds for the request queue and for resident render buffers in one world.
/// A zero scheduling limit pauses that stage. A zero byte limit admits no new buffers.
#[derive(Resource, Clone, Copy, Debug)]
pub struct HumanResourceLimits {
    pub max_active_builds: usize,
    pub max_uploads_per_frame: usize,
    pub max_commits_per_frame: usize,
    pub image_bytes: usize,
    pub mesh_bytes: usize,
}

impl Default for HumanResourceLimits {
    fn default() -> Self {
        Self {
            max_active_builds: 2,
            max_uploads_per_frame: 32,
            max_commits_per_frame: 8,
            image_bytes: 512 * 1024 * 1024,
            mesh_bytes: 256 * 1024 * 1024,
        }
    }
}

/// Optional world-space point to prioritize instead of the active cameras.
/// Without cameras or a focus, the queue uses the world origin.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct HumanBuildFocus(pub Vec3);

#[derive(Default, Resource)]
pub(crate) struct RequestChanges {
    pub(super) dirty: BTreeMap<Entity, bool>,
    assets: HashMap<AssetId<HumanRecipeAsset>, HashSet<Entity>>,
    watching: HashMap<Entity, AssetId<HumanRecipeAsset>>,
    missing_registry: HashSet<Entity>,
}

impl RequestChanges {
    fn unwatch(&mut self, entity: Entity) {
        self.missing_registry.remove(&entity);
        if let Some(id) = self.watching.remove(&entity)
            && let Some(roots) = self.assets.get_mut(&id)
        {
            roots.remove(&entity);
            if roots.is_empty() {
                self.assets.remove(&id);
            }
        }
    }
}

pub(crate) fn watch(
    changed: Query<(Entity, &HumanRequest), Changed<HumanRequest>>,
    mut removed: RemovedComponents<HumanRequest>,
    mut events: MessageReader<AssetEvent<HumanRecipeAsset>>,
    mut failures: MessageReader<AssetLoadFailedEvent<HumanRecipeAsset>>,
    registry: Option<Res<HumanPackageRegistry>>,
    mut changes: ResMut<RequestChanges>,
) {
    let changes = &mut *changes;
    for root in removed.read() {
        changes.unwatch(root);
        changes.dirty.insert(root, false);
    }
    for (root, request) in &changed {
        changes.unwatch(root);
        if let HumanRequest::Asset(handle) = request {
            changes.assets.entry(handle.id()).or_default().insert(root);
            changes.watching.insert(root, handle.id());
        }
        changes.dirty.insert(root, true);
    }
    for id in events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id }
            | AssetEvent::Removed { id } => Some(*id),
            AssetEvent::Unused { .. } => None,
        })
        .chain(failures.read().map(|event| event.id))
    {
        if let Some(roots) = changes.assets.get(&id) {
            for root in roots {
                changes.dirty.entry(*root).or_default();
            }
        }
    }
    if registry.is_some() {
        for root in changes.missing_registry.drain() {
            changes.dirty.entry(root).or_default();
        }
    } else {
        changes.missing_registry.extend(
            changes
                .dirty
                .keys()
                .filter(|e| changed.contains(**e) || changes.watching.contains_key(*e)),
        );
    }
}

pub(crate) struct Subscriber {
    pub root: Entity,
    pub generation: u64,
    age: u64,
    /// The root shows the simple form of this generation and waits for the rest.
    completes: bool,
    #[cfg(feature = "render")]
    pub uploads: crate::surfaces::Uploads,
    #[cfg(feature = "render")]
    target: crate::lod::Target,
}

type ResultBody = human_core::HumanResult<Box<BuiltBody>>;

enum Stage {
    Waiting,
    Running(Task<ResultBody>),
    Ready(ResultBody),
}

struct Job {
    recipe: Arc<HumanRecipe>,
    /// What this job builds.
    wanted: HumanStage,
    registry: HumanPackageRegistry,
    subscribers: Vec<Subscriber>,
    // Keep diagnostics for a cancelled actor only while its worker is still running.
    running: BTreeSet<Entity>,
    stage: Stage,
    #[cfg(feature = "render")]
    initial: crate::lod::Initial,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
}

impl Job {
    fn still_needed(&mut self) -> bool {
        let needed = !self.subscribers.is_empty() || matches!(self.stage, Stage::Running(_));
        #[cfg(feature = "render")]
        let needed = needed || self.initial.finishing();
        needed
    }
}

#[derive(Resource, Default)]
pub(crate) struct BuildJobs {
    jobs: Vec<Job>,
    reporting: BTreeSet<Entity>,
    /// The roots that show a simple form, with the registry that made it.
    simple: BTreeMap<Entity, HumanPackageRegistry>,
}

/// The stage in which a new build of a root appears: never less than what the root shows.
fn first_stage(world: &World, root: Entity) -> HumanStage {
    let progressive = world.get_resource::<HumanProgressive>().copied();
    let complete = world.get(root) == Some(&HumanStage::Complete);
    if progressive.unwrap_or_default().0 && draws(world) && !complete {
        HumanStage::Simple
    } else {
        HumanStage::Complete
    }
}

/// A simple form is for the eyes. Without a renderer it only costs time.
fn draws(world: &World) -> bool {
    #[cfg(feature = "render")]
    return world.contains_resource::<crate::surfaces::Draws>();
    #[cfg(not(feature = "render"))]
    {
        let _ = world;
        false
    }
}

pub(super) fn enqueue(
    world: &mut World,
    registry: &HumanPackageRegistry,
    root: Entity,
    fingerprint: Fingerprint,
) {
    forget_failure(world, root);
    let generation = next_generation(world, root);
    let wanted = first_stage(world, root);
    subscribe(world, registry, root, fingerprint, generation, wanted);
}

/// Build the rest of each human that shows a simple form, unless a build for it runs already. It
/// stays the same generation, so its skeleton, its pose, its clip and its items go on.
fn complete(world: &mut World) {
    if world.resource::<BuildJobs>().simple.is_empty() {
        return;
    }
    let mut simple = std::mem::take(&mut world.resource_mut::<BuildJobs>().simple);
    simple.retain(|root, registry| {
        let Some(runtime) = world.get::<HumanRuntime>(*root) else {
            return false;
        };
        let shown = world.get::<HumanStage>(*root);
        let Some(installed) = &runtime.installed else {
            return false;
        };
        if shown != Some(&HumanStage::Simple) {
            return false;
        }
        if runtime.pending.is_none() {
            let (generation, fingerprint) = (installed.generation, installed.fingerprint.clone());
            let wanted = HumanStage::Complete;
            subscribe(world, registry, *root, fingerprint, generation, wanted);
        }
        true
    });
    world.resource_mut::<BuildJobs>().simple = simple;
}

fn subscribe(
    world: &mut World,
    registry: &HumanPackageRegistry,
    root: Entity,
    fingerprint: Fingerprint,
    generation: u64,
    wanted: HumanStage,
) {
    let completes = world
        .get::<HumanActive>(root)
        .is_some_and(|active| active.generation == generation);
    let recipe = fingerprint.shared();
    world.get_mut::<HumanRuntime>(root).unwrap().pending = Some(Pending {
        generation,
        fingerprint,
    });
    let mut jobs = world.resource_mut::<BuildJobs>();
    // A late subscriber can use an existing upload batch. Close the batch once
    // another build is waiting so a continuous stream cannot hold a slot forever.
    let waiting = jobs
        .jobs
        .iter()
        .any(|job| matches!(job.stage, Stage::Waiting));
    let job = if let Some(job) = jobs.jobs.iter_mut().find(|job| {
        !job.subscribers.is_empty()
            && job.wanted == wanted
            && (!matches!(job.stage, Stage::Ready(_))
                || (!waiting && matches!(job.stage, Stage::Ready(Ok(_)))))
            && job.registry.same_source(registry)
            && (job.recipe == recipe
                || (job.recipe.same_build_inputs(&recipe)
                    && (*recipe).clone().validate().is_ok()
                    && (*job.recipe).clone().validate().is_ok()))
    }) {
        job
    } else {
        jobs.jobs.push(Job {
            recipe,
            wanted,
            registry: registry.clone(),
            subscribers: Vec::new(),
            running: BTreeSet::new(),
            stage: Stage::Waiting,
            #[cfg(feature = "render")]
            initial: default(),
            cancelled: default(),
        });
        jobs.jobs.last_mut().unwrap()
    };
    job.subscribers.push(Subscriber {
        root,
        generation,
        age: 0,
        completes,
        #[cfg(feature = "render")]
        uploads: default(),
        #[cfg(feature = "render")]
        target: default(),
    });
    let state = if matches!(job.stage, Stage::Waiting) {
        HumanBuildState::Loading
    } else {
        job.running.insert(root);
        HumanBuildState::Building
    };
    if !completes {
        world.entity_mut(root).insert(state);
    }
}

fn subscribed(world: &World, sub: &Subscriber) -> bool {
    world
        .get::<HumanRuntime>(sub.root)
        .and_then(|r| r.pending.as_ref())
        .is_some_and(|p| p.generation == sub.generation)
}

fn foci(world: &mut World) -> Vec<Vec3> {
    if let Some(focus) = world.get_resource::<HumanBuildFocus>() {
        return vec![focus.0];
    }
    #[cfg(feature = "render")]
    {
        let cameras: Vec<_> = world
            .query::<(Entity, &Camera)>()
            .iter(world)
            .filter(|(_, camera)| camera.is_active)
            .filter_map(|(entity, _)| world_transform(world, entity).map(|t| t.translation()))
            .collect();
        if !cameras.is_empty() {
            return cameras;
        }
    }
    vec![Vec3::ZERO]
}

fn priority(distance: f32, age: u64, completes: bool) -> i128 {
    // At most 120 frames of distance advantage, even for an endless stream at the camera. A human
    // that shows nothing yet goes before the details of another one, but not for ever.
    let shown = if completes { 600 } else { 0 };
    i128::from(age) - i128::from(distance.clamp(0., 120.).ceil() as u32) - shown
}

pub(super) fn dispatch(world: &mut World) {
    complete(world);
    if world.resource::<BuildJobs>().jobs.is_empty() {
        return;
    }
    let mut jobs = std::mem::take(&mut world.resource_mut::<BuildJobs>().jobs);
    for job in &mut jobs {
        job.subscribers.retain(|sub| subscribed(world, sub));
        if job.subscribers.is_empty() {
            job.cancelled
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for sub in &mut job.subscribers {
            sub.age = sub.age.saturating_add(1);
        }
    }
    jobs.retain_mut(Job::still_needed);
    if jobs.len() > 1 || jobs.first().is_some_and(|job| job.subscribers.len() > 1) {
        let foci = foci(world);
        let rank = |sub: &Subscriber| {
            let distance = world_transform(world, sub.root).map_or(f32::INFINITY, |t| {
                foci.iter()
                    .map(|focus| focus.distance(t.translation()))
                    .fold(f32::INFINITY, f32::min)
            });
            std::cmp::Reverse(priority(distance, sub.age, sub.completes))
        };
        for job in &mut jobs {
            job.subscribers.sort_by_cached_key(rank);
        }
        jobs.sort_by_cached_key(|job| job.subscribers.first().map(rank));
    }
    // Completed buffers waiting for an upload still occupy a slot. This bounds the
    // backlog even if the host pauses uploads during a scene change.
    let occupied = jobs
        .iter()
        .filter(|job| !matches!(job.stage, Stage::Waiting))
        .count();
    #[cfg(feature = "render")]
    let occupied = occupied + crate::lod::occupied(world);
    let slots = world
        .resource::<HumanResourceLimits>()
        .max_active_builds
        .saturating_sub(occupied);
    for job in jobs
        .iter_mut()
        .filter(|job| matches!(job.stage, Stage::Waiting))
        .take(slots)
    {
        for sub in &job.subscribers {
            job.running.insert(sub.root);
            if !sub.completes {
                world.entity_mut(sub.root).insert(HumanBuildState::Building);
            }
        }
        let Some(pool) = AsyncComputeTaskPool::try_get() else {
            job.stage = Stage::Ready(Err(HumanError::new(
                ErrorCode::HumanInfrastructure,
                "",
                "AsyncComputeTaskPool is not initialized",
            )));
            continue;
        };
        let cancelled = job.cancelled.clone();
        let recipe = job.recipe.clone();
        let registry = job.registry.clone();
        let wanted = job.wanted;
        #[cfg(feature = "render")]
        let render = {
            let mut render = crate::surfaces::RenderCache::of(world);
            render.fine_skin = job
                .subscribers
                .iter()
                .any(|sub| crate::shading::has_fine_skin(world, sub.root));
            // The detail level of the complete form decides later. The simple form has none.
            #[cfg(feature = "cloth-motion")]
            {
                let mut roots = job.subscribers.iter().map(|sub| sub.root);
                render.moves &= wanted == HumanStage::Complete
                    || roots.any(|root| crate::lod::is_near(world, root));
            }
            render
        };
        job.stage = Stage::Running(pool.spawn(async move {
            registry
                .build(
                    (*recipe).clone().validate()?,
                    wanted,
                    &cancelled,
                    #[cfg(feature = "render")]
                    &render,
                )
                .map(Box::new)
        }));
    }
    world.resource_mut::<BuildJobs>().jobs = jobs;
    refresh(world);
}

pub(crate) fn commit(world: &mut World) {
    if world.resource::<BuildJobs>().jobs.is_empty() {
        #[cfg(feature = "render")]
        {
            let limits = *world.resource::<HumanResourceLimits>();
            let (mut uploads, mut commits) =
                (limits.max_uploads_per_frame, limits.max_commits_per_frame);
            crate::lod::update(world, limits.max_active_builds, &mut uploads, &mut commits);
        }
        return;
    }
    let limits = *world.resource::<HumanResourceLimits>();
    #[cfg(feature = "render")]
    let mut budget = limits.max_uploads_per_frame;
    let mut commits = limits.max_commits_per_frame;
    let mut simple = Vec::new();
    let mut jobs = std::mem::take(&mut world.resource_mut::<BuildJobs>().jobs);
    for job in &mut jobs {
        if let Stage::Running(task) = &mut job.stage
            && let Some(result) = future::block_on(future::poll_once(task))
        {
            job.stage = Stage::Ready(result);
            job.running.clear();
        }
        let Stage::Ready(result) = &job.stage else {
            continue;
        };
        job.subscribers.retain_mut(|sub| {
            if !subscribed(world, sub) {
                return false;
            }
            if commits == 0 {
                return true;
            }
            #[cfg(feature = "render")]
            if budget == 0 && result.is_ok() {
                return true;
            }
            let pending = world
                .get::<HumanRuntime>(sub.root)
                .unwrap()
                .pending
                .as_ref()
                .unwrap();
            // A host can take its request away: the human that is there still gets its details.
            if !sub.completes && !pending.fingerprint.current(world, sub.root) {
                cancel_pending(world, sub.root);
                return false;
            }
            let result = result.as_deref().map_err(Clone::clone);
            #[cfg(feature = "render")]
            let prepared;
            #[cfg(feature = "render")]
            let result = match result {
                Ok(body) if body.surfaces.has_source() => match job.initial.prepare(
                    world,
                    sub.root,
                    &mut sub.target,
                    &mut sub.uploads,
                    body,
                ) {
                    Ok(Some(value)) => {
                        prepared = value;
                        Ok(&prepared)
                    }
                    Ok(None) => return true,
                    Err(error) => Err(error),
                },
                result => result,
            };
            #[cfg(feature = "render")]
            let result = match result {
                Ok(body) => match sub.uploads.advance(world, sub.root, body, &mut budget) {
                    Ok(false) => return true,
                    Ok(true) => Ok(body),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            #[cfg(feature = "cloth-motion")]
            if let Ok(body) = &result
                && let cloth = body.surfaces.cloth.as_ref()
                && !crate::cloth_motion::admits(world, sub.root, body.stage, cloth)
            {
                return true;
            }
            commits -= 1;
            let rest = match result {
                Ok(body) => (body.stage != HumanStage::Complete).then(|| job.registry.clone()),
                // A failure of the rest leaves the simple form, and no second try.
                Err(_) => None,
            };
            simple.push((sub.root, rest));
            apply(world, sub, result);
            false
        });
    }
    jobs.retain_mut(Job::still_needed);
    #[cfg(feature = "render")]
    let slots = limits.max_active_builds.saturating_sub(jobs.len());
    world.resource_mut::<BuildJobs>().jobs = jobs;
    let waiting = &mut world.resource_mut::<BuildJobs>().simple;
    for (root, registry) in simple {
        match registry {
            Some(registry) => waiting.insert(root, registry),
            None => waiting.remove(&root),
        };
    }
    refresh(world);
    #[cfg(feature = "render")]
    crate::lod::update(world, slots, &mut budget, &mut commits);
}

fn refresh(world: &mut World) {
    let mut counts = BTreeMap::<Entity, usize>::new();
    let mut jobs = world.resource_mut::<BuildJobs>();
    for job in &jobs.jobs {
        if matches!(job.stage, Stage::Running(_)) {
            for root in &job.running {
                *counts.entry(*root).or_default() += 1;
            }
        } else if matches!(job.stage, Stage::Ready(_)) {
            for sub in &job.subscribers {
                *counts.entry(sub.root).or_default() += 1;
            }
        }
    }
    let previous = std::mem::replace(&mut jobs.reporting, counts.keys().copied().collect());
    for root in previous {
        counts.entry(root).or_default();
    }
    for (entity, count) in counts {
        if let Some(mut diagnostics) = world.get_mut::<HumanDiagnostics>(entity)
            && diagnostics.in_flight != count
        {
            diagnostics.in_flight = count;
        }
    }
}

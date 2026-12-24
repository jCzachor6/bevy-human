//! Detail changes use the same staged uploads and commit budgets as a recipe
//! generation. The source of a transition is the installed generation only.
pub(crate) mod pose;
mod views;

use crate::{
    HumanActive, HumanBuildState, HumanCharacter, HumanLod, HumanLodLevel as Level,
    HumanLodShadows, HumanLodState, HumanOwned, HumanPart, HumanResourceLimits, HumanSet,
    HumanShadowProxy,
    lifecycle::swap_visuals,
    registry::BuiltBody,
    surfaces::{Prepared, RenderCache, Residency, Spec, Uploads, prepare_level},
};
use bevy::{
    camera::visibility::RenderLayers,
    light::NotShadowCaster,
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
use human_core::{HumanError, HumanResult, face::FaceKind};
use std::collections::BTreeMap;
use views::Selection;

pub(crate) fn install(app: &mut App) {
    app.world_mut()
        .resource_mut::<RenderCache>()
        .enable_detail();
    app.init_resource::<Actors>()
        .init_resource::<views::Views>()
        .add_systems(Update, views::collect.before(HumanSet::Commit))
        .add_systems(
            PostUpdate,
            pose::schedule
                .after(crate::HumanGameSet::Actions)
                .before(crate::HumanGameSet::Pose),
        );
}

type Preparation = Task<HumanResult<Prepared>>;

fn start(world: &World, body: &BuiltBody, spec: Spec) -> Preparation {
    let source = body.clone();
    let cache = RenderCache::of(world);
    AsyncComputeTaskPool::get().spawn(async move { prepare_level(&source, &cache, spec) })
}

fn poll(task: &mut Preparation) -> Option<HumanResult<Prepared>> {
    future::block_on(future::poll_once(task))
}

/// A shared generation may have both a close and a distant subscriber. Prepare
/// one complete set at a time in the job's slot. Never upload an interim L0.
#[derive(Default)]
pub(crate) struct Initial {
    task: Option<(Spec, Preparation)>,
    ready: BTreeMap<Spec, HumanResult<Prepared>>,
}

#[derive(Default)]
pub(crate) struct Target {
    selection: Selection,
    spec: Option<Spec>,
}

impl Initial {
    /// Called only after the last subscriber has left the job.
    pub fn finishing(&mut self) -> bool {
        self.task
            .as_mut()
            .is_some_and(|(_, task)| poll(task).is_none())
    }

    pub fn prepare(
        &mut self,
        world: &World,
        root: Entity,
        target: &mut Target,
        uploads: &mut Uploads,
        body: &BuiltBody,
    ) -> HumanResult<Option<BuiltBody>> {
        if let Some((spec, task)) = &mut self.task
            && let Some(result) = poll(task)
        {
            self.ready.insert(spec.clone(), result);
            self.task = None;
        }
        let mut spec = if world.get::<HumanCharacter>(root).is_some() {
            target
                .selection
                .update(world, root, body.variant.dimensions.bounds, 0.);
            Spec::new(world, root, target.selection.requested)
        } else {
            Spec::default()
        };
        if spec.level != Level::L0 && self.ready.get(&spec).is_some_and(Result::is_err) {
            spec = Spec::default();
        }
        if target.spec.as_ref() != Some(&spec) {
            *uploads = Uploads::default();
            target.spec = Some(spec.clone());
        }
        if let Some(ready) = self.ready.get(&spec) {
            let mut initial = body.clone();
            initial.surfaces = ready.clone()?;
            initial.times.add(&initial.surfaces.times);
            return Ok(Some(initial));
        }
        if self.task.is_none() {
            self.task = Some((spec.clone(), start(world, body, spec)));
        }
        Ok(None)
    }
}

struct Transition {
    spec: Spec,
    task: Option<Preparation>,
    ready: Option<HumanResult<Prepared>>,
    uploads: Uploads,
}

struct Actor {
    generation: u64,
    source: BuiltBody,
    active: Spec,
    selection: Selection,
    work: Option<Transition>,
    failure: Option<(Spec, HumanError)>,
    shadows: HumanLodShadows,
    layers: Option<RenderLayers>,
    opted_in: bool,
}

#[derive(Resource, Default)]
struct Actors {
    live: BTreeMap<Entity, Actor>,
    // A synchronous worker can finish after a camera cut. Keep it in the
    // slot count until it returns, without ever publishing its result.
    abandoned: Vec<Preparation>,
}

pub(crate) fn occupied(world: &World) -> usize {
    world.get_resource::<Actors>().map_or(0, |actors| {
        actors.abandoned.len()
            + actors
                .live
                .values()
                .filter(|a| {
                    a.work
                        .as_ref()
                        .is_some_and(|w| w.task.is_some() || w.spec.level == a.selection.requested)
                })
                .count()
    })
}

/// Whether a root would show all its details now, before its body is known.
#[cfg(feature = "cloth-motion")]
pub(crate) fn is_near(world: &World, root: Entity) -> bool {
    if world.get::<HumanCharacter>(root).is_none() || !world.contains_resource::<Actors>() {
        return true;
    }
    let person = human_core::geometry::Bounds {
        min: Vec3::new(-0.4, 0.0, -0.3),
        max: Vec3::new(0.4, 1.75, 0.3),
    };
    let mut selection = Selection::default();
    selection.update(world, root, person, 0.);
    selection.requested == Level::L0 && !selection.hidden
}

pub(crate) fn remember(world: &mut World, root: Entity, generation: u64, body: &BuiltBody) {
    let active = body.surfaces.spec.clone();
    let mut source = body.clone();
    source.surfaces = body.surfaces.source_only();
    let opted_in = world.get::<HumanCharacter>(root).is_some();
    let mut actor = Actor {
        generation,
        source,
        active,
        selection: Selection::default(),
        work: None,
        failure: None,
        shadows: world
            .get::<HumanLodShadows>(root)
            .copied()
            .unwrap_or_default(),
        layers: world.get::<RenderLayers>(root).cloned(),
        opted_in,
    };
    if opted_in {
        actor
            .selection
            .update(world, root, body.variant.dimensions.bounds, 0.);
        actor.applied(world, root, &body.surfaces);
        actor.publish(world, root);
    } else {
        world
            .entity_mut(root)
            .remove::<(HumanLodState, pose::Display)>();
    }
    let mut actors = world.resource_mut::<Actors>();
    if let Some(old) = actors.live.insert(root, actor)
        && let Some(task) = old.work.and_then(|w| w.task)
    {
        actors.abandoned.push(task);
    }
}

impl Actor {
    fn applied(&mut self, world: &mut World, root: Entity, prepared: &Prepared) {
        self.active = prepared.spec.clone();
        let (vertices, triangles, bounds) = prepared.counts();
        if let Some(mut active) = world.get_mut::<HumanActive>(root) {
            active.render_vertices = vertices;
            active.triangles = triangles;
            active.rest_bounds = if self.active.level == Level::L0 {
                self.source.variant.products.generated.rest_bounds
            } else {
                bounds.unwrap_or(self.source.variant.products.generated.rest_bounds)
            };
        }
        self.policy(world, root);
        pose::reset(world, root, self.active.level);
    }

    fn policy(&mut self, world: &mut World, root: Entity) {
        let layers = world.get::<RenderLayers>(root).cloned();
        let shadows = world
            .get::<HumanLodShadows>(root)
            .copied()
            .unwrap_or_default();
        let children: Vec<_> = world
            .get::<Children>(root)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        for child in children {
            if !world
                .get::<HumanOwned>(child)
                .is_some_and(|o| o.root == root)
            {
                continue;
            }
            let proxy = world.get::<HumanShadowProxy>(child).is_some();
            let part = world.get::<HumanPart>(child);
            if !proxy && part.is_none() {
                continue;
            }
            let face = matches!(part, Some(HumanPart::Attachment(id)) if FaceKind::ALL.iter().any(|k| k.asset()==*id));
            // The hairs of the face are finer than a shadow map, and the strips below them are
            // shade already.
            let shade = part.is_some_and(crate::surfaces::is_face_hair);
            let cast = match shadows {
                _ if shade => false,
                HumanLodShadows::Disabled => false,
                HumanLodShadows::Geometry => !proxy,
                HumanLodShadows::Proxy => proxy || !self.active.proxy,
                HumanLodShadows::Automatic => match self.active.level {
                    Level::L0 => !proxy,
                    Level::L1 => !proxy && !face,
                    Level::L2 => proxy,
                    Level::L3 => false,
                },
            };
            let mut e = world.entity_mut(child);
            if cast {
                e.remove::<NotShadowCaster>();
            } else {
                e.insert(NotShadowCaster);
            }
            if let Some(layers) = &layers {
                e.insert(layers.clone());
            } else if self.layers.is_some() {
                e.remove::<RenderLayers>();
            }
        }
        self.layers = layers;
        self.shadows = shadows;
    }

    fn publish(&self, world: &mut World, root: Entity) {
        if !self.opted_in && self.active == Spec::default() {
            if world.get::<HumanLodState>(root).is_some() {
                world.entity_mut(root).remove::<HumanLodState>();
            }
            return;
        }
        let state = HumanLodState {
            requested: self.selection.requested,
            active: self.active.level,
            projected_height: self.selection.projected,
            problem: self.failure.as_ref().map(|(_, e)| e.clone()),
        };
        if world.get::<HumanLodState>(root) != Some(&state) {
            world.entity_mut(root).insert(state);
        }
    }

    fn select(&mut self, world: &mut World, root: Entity, dt: f32) -> Option<Spec> {
        let game = world.get::<HumanCharacter>(root).is_some();
        if !game && !self.opted_in && self.active == Spec::default() {
            return None;
        }
        if self.opted_in != game {
            self.opted_in = game;
            self.selection = Selection::default();
            pose::reset(world, root, self.active.level);
            self.policy(world, root);
        }
        if game {
            self.selection
                .update(world, root, self.source.variant.dimensions.bounds, dt);
            if self.layers.as_ref() != world.get::<RenderLayers>(root)
                || self.shadows
                    != world
                        .get::<HumanLodShadows>(root)
                        .copied()
                        .unwrap_or_default()
            {
                self.policy(world, root);
            }
        }
        // Recipe staging can retain an entity from the installed set.
        // Leave those entities alone until the new generation commits or fails.
        if matches!(
            world.get::<HumanBuildState>(root),
            Some(HumanBuildState::Loading | HumanBuildState::Building)
        ) {
            return None;
        }
        let requested = if game {
            Spec::new(world, root, self.selection.requested)
        } else {
            Spec::default()
        };
        if self
            .failure
            .as_ref()
            .is_some_and(|(spec, _)| *spec != requested)
            || world.is_resource_changed::<HumanResourceLimits>()
        {
            self.failure = None;
        }
        if self.selection.hidden && !matches!(world.get::<HumanLod>(root), Some(HumanLod::Fixed(_)))
        {
            return None;
        }
        if requested != self.active {
            return self.failure.is_none().then_some(requested);
        }
        self.selection
            .prefetch
            .map(|level| Spec::new(world, root, level))
    }

    fn advance(
        &mut self,
        world: &mut World,
        root: Entity,
        uploads: &mut usize,
        commits: &mut usize,
    ) {
        let Some(work) = &mut self.work else {
            return;
        };
        if let Some(task) = &mut work.task
            && let Some(ready) = poll(task)
        {
            work.ready = Some(ready);
            work.task = None;
        }
        if work.spec.level != self.selection.requested || *commits == 0 || *uploads == 0 {
            return;
        }
        let Some(ready) = &work.ready else {
            return;
        };
        let result = ready.as_ref().map_err(Clone::clone).and_then(|set| {
            let mut body = self.source.clone();
            body.surfaces = set.clone();
            if !work.uploads.advance(world, root, &body, uploads)? {
                return Ok(None);
            }
            #[cfg(feature = "cloth-motion")]
            let cloth = body.surfaces.cloth.as_ref();
            #[cfg(feature = "cloth-motion")]
            if !crate::cloth_motion::admits(world, root, body.stage, cloth) {
                return Ok(None);
            }
            Ok(Some(body))
        });
        match result {
            Ok(None) => return,
            Ok(Some(body)) => {
                *commits -= 1;
                swap_visuals(
                    world,
                    root,
                    self.generation,
                    &body,
                    std::mem::take(&mut work.uploads),
                );
                self.applied(world, root, &body.surfaces);
                self.failure = None;
            }
            Err(error) => self.failure = Some((work.spec.clone(), error)),
        }
        self.work = None;
    }
}

pub(crate) fn update(world: &mut World, slots: usize, uploads: &mut usize, commits: &mut usize) {
    if !world.contains_resource::<Actors>() {
        return;
    }
    let dt = world.resource::<Time>().delta_secs();
    world.resource_scope(|world, mut actors: Mut<Actors>| {
        let Actors { live, abandoned } = &mut *actors;
        let busy = abandoned.len();
        abandoned.retain_mut(|task| poll(task).is_none());
        if abandoned.len() < busy {
            // Such a worker can be the last one that held the images of an actor.
            world.resource_mut::<Residency>().set_changed();
        }
        live.retain(|root, a| {
            let current = world
                .get::<HumanActive>(*root)
                .is_some_and(|v| v.generation == a.generation);
            if !current && let Some(task) = a.work.take().and_then(|w| w.task) {
                abandoned.push(task);
            }
            current
        });
        let mut queue = Vec::new();
        let mut running = 0;
        let mut prefetched = 0;
        for (&root, a) in &mut *live {
            let target = a.select(world, root, dt);
            if a.work
                .as_ref()
                .is_some_and(|w| Some(&w.spec) != target.as_ref())
                && let Some(task) = a.work.take().and_then(|w| w.task)
            {
                abandoned.push(task);
            }
            if let Some(spec) = target {
                if a.work.is_some() {
                    a.advance(world, root, uploads, commits);
                    if let Some(w) = &a.work {
                        let speculative = w.spec.level != a.selection.requested;
                        prefetched += usize::from(speculative);
                        running += usize::from(w.task.is_some() || !speculative);
                    }
                } else {
                    queue.push((spec.level != a.selection.requested, root, spec));
                }
            }
            a.publish(world, root);
        }
        // A speculative build never goes ahead of a requested replacement.
        queue.sort_by_key(|(prefetch, root, _)| (*prefetch, *root));
        // Bound the completed, unuploaded speculative sets as well as running jobs.
        let limit = world.resource::<HumanResourceLimits>().max_active_builds;
        for (speculative, root, spec) in queue
            .into_iter()
            .take(slots.saturating_sub(running + abandoned.len()))
        {
            if speculative && prefetched >= limit {
                break;
            }
            prefetched += usize::from(speculative);
            let a = live.get_mut(&root).unwrap();
            let task = start(world, &a.source, spec.clone());
            a.work = Some(Transition {
                spec,
                task: Some(task),
                ready: None,
                uploads: Uploads::default(),
            });
        }
    });
}

//! Moves the garments of the humans: skirts, coats, cloaks, aprons and straps.
//!
//! A garment moves where its package gives it free weights, see
//! [`Cloth`](human_core::attachment::Cloth). All moving garments of an actor have one solver on the
//! GPU, which keeps them apart from each other, from the body and from the floor. The rest data
//! of a dressed body comes from a background task and is shared.
//!
//! This module gives each solver the pose, the clock and the wind of each frame, and shows the
//! moving garments once the solver has them. Until then, and wherever the solver cannot run, the
//! same garments follow the skin.
mod limbs;
mod rig;
mod sheet;
mod solver;
#[cfg(test)]
mod tests;

use crate::{
    HumanAnimation, HumanClock, HumanGameDriven, HumanInspection, HumanOwned, HumanPart,
    HumanResourceLimits, HumanSkeleton, HumanSkinning, HumanStage,
    lod::pose::Display,
    registry::each,
    simulation::{EpochSystems, HumanWind, RootBind, Seen, SimulationEpoch, one_scale, pose},
    skin::{GpuPosed, VisibilitySupport},
    surfaces::{Lease, Residency},
};
use bevy::{
    camera::{
        primitives::Aabb,
        visibility::{DynamicSkinnedMeshBounds, NoAutoAabb, VisibilitySystems},
    },
    core_pipeline::schedule::camera_driver,
    mesh::skinning::SkinnedMesh,
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        diagnostic::RecordDiagnostics,
        mesh::{RenderMesh, allocator::MeshAllocator},
        render_asset::RenderAssets,
        render_resource::{DownlevelFlags, PipelineCache},
        renderer::{RenderAdapter, RenderContext, RenderDevice, RenderGraph, RenderQueue},
    },
    tasks::{AsyncComputeTaskPool, Task},
};
use human_core::{AssetId as HumanAssetId, ContentDigest, recipe::Skinning};
use rig::{BodySkin, ClothRig, MovingWear, Wear};
use solver::{ClothFrame, Gpu, Input, Report, Solver};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, Weak},
};

/// Moves the garments of one human on the GPU. A recipe with `physics.cloth` puts it on the
/// root. Insert it yourself to move the garments of another recipe, and remove it to return to
/// ordinary skinning.
///
/// The garments move at the detail level L0 while they are visible. Their solver follows the
/// clock of the actor, so a pause freezes them. A seek, another clip, a teleport and
/// [`HumanSimulationReset`](crate::HumanSimulationReset) start them again from the current pose.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(HumanClothMotionStatus, SimulationEpoch)]
pub struct HumanClothMotion;

/// What the solver does with the garments of a [`HumanClothMotion`].
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum HumanClothMotionStatus {
    /// There is nothing to move now: the human is not ready, wears no garment with free cloth, is
    /// hidden or is at a reduced detail level.
    #[default]
    Inactive,
    /// The solver prepares. The garments follow the skin meanwhile.
    Pending,
    /// The garments move. The counts are those of this solver. A reset is a start from the rest
    /// shape in the current pose, and the first start counts.
    Simulated { steps: u64, resets: u64 },
    /// The solver cannot move these garments, for this reason. They follow the skin.
    Skinned(String),
}

/// The dressed body of the installed build, for a build with cloth.
#[derive(Component, Clone, Copy, PartialEq)]
struct Source(ContentDigest);

/// The recipe put the marker on the root. A marker of the host stays when the recipe changes.
#[derive(Component)]
struct FromRecipe;

/// Take the garments of a new build. Only a marker that a recipe put on the root goes away again.
pub(crate) fn install(
    world: &mut World,
    root: Entity,
    outfit: &human_core::attachment::OutfitAssets,
    wanted: bool,
    keys: &human_core::build::ProductKeys,
) {
    let mut worn = outfit.attachments.values();
    let moves = worn.any(|part| part.cloth.as_ref().is_some_and(|cloth| cloth.moves()));
    let mut root = world.entity_mut(root);
    if moves {
        root.insert(Source(keys.coverage));
    } else {
        root.remove::<Source>();
    }
    if wanted && !root.contains::<HumanClothMotion>() {
        root.insert((HumanClothMotion, FromRecipe));
    } else if !wanted && root.contains::<FromRecipe>() {
        root.remove::<(HumanClothMotion, FromRecipe)>();
    }
}

/// What a rig is made of: the dressed body and the layout of its meshes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    body: ContentDigest,
    gpu: bool,
}

type Made = Result<Option<Arc<ClothRig>>, String>;

enum Work {
    Running(Task<Result<Option<ClothRig>, String>>),
    Done(Weak<ClothRig>),
    /// No garment can move, or why the rig failed.
    Nothing(Option<String>),
}

/// The rest data of all moving garments. Actors with the same key share one rig.
#[derive(Resource, Default)]
struct Rigs {
    work: HashMap<Key, Work>,
    /// The keys that an actor uses or waits for in this frame.
    wanted: HashSet<Key>,
}

impl Rigs {
    /// The rig of a key, `None` while a task makes it. `most` bounds the running tasks.
    fn get(
        &mut self,
        key: Key,
        most: usize,
        make: impl FnOnce() -> Option<Task<Result<Option<ClothRig>, String>>>,
    ) -> Option<Made> {
        self.wanted.insert(key);
        if let Some(Work::Running(task)) = self.work.get_mut(&key) {
            let poll = futures_lite::future::poll_once(task);
            let done = futures_lite::future::block_on(poll)?;
            let (work, made) = match done {
                Ok(Some(rig)) => {
                    let rig = Arc::new(rig);
                    (Work::Done(Arc::downgrade(&rig)), Ok(Some(rig)))
                }
                Ok(None) => (Work::Nothing(None), Ok(None)),
                Err(reason) => (Work::Nothing(Some(reason.clone())), Err(reason)),
            };
            self.work.insert(key, work);
            return Some(made);
        }
        match self.work.get(&key) {
            Some(Work::Nothing(None)) => return Some(Ok(None)),
            Some(Work::Nothing(Some(reason))) => return Some(Err(reason.clone())),
            Some(Work::Done(rig)) => {
                if let Some(rig) = rig.upgrade() {
                    return Some(Ok(Some(rig)));
                }
            }
            _ => {}
        }
        let running = |work: &&Work| matches!(work, Work::Running(_));
        if self.work.values().filter(running).count() < most
            && let Some(task) = make()
        {
            self.work.insert(key, Work::Running(task));
        }
        None
    }

    /// Drop the tasks and the results that no actor wants, and the rigs without holders. True
    /// while an unwanted rig is still in memory.
    fn trim(&mut self) -> bool {
        let wanted = std::mem::take(&mut self.wanted);
        self.work.retain(|key, work| match work {
            Work::Done(rig) => rig.strong_count() > 0,
            Work::Running(_) | Work::Nothing(_) => wanted.contains(key),
        });
        self.work.keys().any(|key| !wanted.contains(key))
    }
}

/// The garments of a dressed body. `tangents` are those whose mesh has tangents.
fn wears<'a>(
    human: &'a HumanInspection,
    tangents: &HashSet<HumanAssetId>,
    skinning: Option<Skinning>,
) -> Result<Vec<Wear<'a>>, String> {
    let generated = &human.generated;
    let mut wears = Vec::new();
    for part in &generated.attachments {
        let Some(definition) = human.outfit.attachments.get(&part.asset) else {
            continue;
        };
        let finer = definition.refinement().map_err(|e| e.to_string())?;
        let finer = finer.as_deref();
        let cloth = definition.cloth.as_ref().filter(|cloth| cloth.moves());
        let cloth = cloth.filter(|_| !part.geometry.indices.is_empty());
        let moving = cloth
            .map(|cloth| {
                let logical = &part.geometry.render_to_logical;
                let free = match finer {
                    Some(finer) => finer.values(&cloth.free)?,
                    None => logical.iter().map(|v| cloth.free[*v as usize]).collect(),
                };
                let tangents = tangents.contains(&part.asset);
                human_core::HumanResult::Ok(MovingWear {
                    free,
                    fabric: cloth.fabric,
                    mesh: crate::surfaces::garment_mesh(part, tangents, skinning)?,
                })
            })
            .transpose()
            .map_err(|e| e.to_string())?;
        let indices = finer.map_or(&definition.render.indices[..], |finer| finer.triangles());
        wears.push(Wear {
            part,
            indices: indices.to_vec(),
            depth: definition.z_depth,
            moving,
        });
    }
    Ok(wears)
}

/// Make the rest data of the garments of a dressed body. It runs on a task pool.
fn rig(
    human: &HumanInspection,
    tangents: &HashSet<HumanAssetId>,
    skinning: Option<Skinning>,
) -> Result<Option<ClothRig>, String> {
    let generated = &human.generated;
    let rig = generated.rig.as_ref().ok_or("moving cloth needs a rig")?;
    let wears = wears(human, tangents, skinning)?;
    let whole = generated
        .body
        .indices
        .iter()
        .chain(&generated.masked_body_indices)
        .copied()
        .collect::<Vec<_>>();
    let body = BodySkin {
        places: &generated.body.positions,
        weights: &generated.body_weights,
        indices: &whole,
    };
    ClothRig::new(body, &wears, rig)
}

/// The garments of an actor and their solver.
#[derive(Component)]
struct Moving {
    key: Key,
    rig: Arc<ClothRig>,
    surfaces: Vec<MovingSurface>,
    shown: bool,
    seen: Seen,
    start: u64,
    /// The memory of the solver counts against the limits of the host until this drops.
    _lease: Lease,
}

struct MovingSurface {
    entity: Entity,
    /// The mesh of the views while the garment follows the skin, for a mesh that actors share.
    skinned: Option<(Handle<Mesh>, SkinnedMesh)>,
    /// The mesh that the solver writes.
    mesh: Handle<Mesh>,
}

/// The solver of an actor stopped, or never began. It stays so for the same key.
#[derive(Component)]
struct Stopped {
    key: Key,
    reason: String,
    /// The rig of a solver that waits for memory. It begins when the limits of the host allow.
    waits: Option<Arc<ClothRig>>,
}

/// What the renderer needs from an actor in a frame.
#[derive(Component, Clone)]
struct Driven {
    rig: Arc<ClothRig>,
    meshes: Vec<Handle<Mesh>>,
    frame: ClothFrame,
    /// The number of each garment among the surfaces that the hair knows.
    #[cfg(feature = "hair-motion")]
    numbers: Vec<Option<u32>>,
}

type Reported = (Weak<ClothRig>, Report);

/// The reports of the renderer, by the root of the actor.
#[derive(Resource, Default, Clone)]
struct Reports(Arc<Mutex<HashMap<Entity, Reported>>>);

/// True where the app can draw. Without a renderer nothing moves cloth.
#[derive(Resource)]
struct Renders(bool);

pub(crate) fn plugin(app: &mut App) {
    let renders = app.get_sub_app(RenderApp).is_some();
    let reports = Reports::default();
    app.insert_resource(Renders(renders))
        .insert_resource(reports.clone())
        .init_resource::<Rigs>()
        .add_systems(
            PostUpdate,
            advance
                .after(EpochSystems)
                .after(crate::jelly::JellySystems)
                .after(VisibilitySystems::CalculateBounds)
                .after(VisibilitySystems::VisibilityPropagate)
                .before(crate::skin::prepare_bounds)
                .before(VisibilitySystems::CheckVisibility),
        );
    if !renders {
        return;
    }
    bevy::asset::embedded_asset!(app, "cloth_motion/solver.wesl");
    let assets = app.world().resource::<AssetServer>();
    let shader = bevy::asset::load_embedded_asset!(assets, "cloth_motion/solver.wesl");
    app.sub_app_mut(RenderApp)
        .insert_resource(reports)
        .insert_resource(Solver::new(shader))
        .init_resource::<Inputs>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(RenderGraph, solve.before(camera_driver));
    // The hair touches the clothes of this frame.
    #[cfg(feature = "hair-motion")]
    app.sub_app_mut(RenderApp).configure_sets(
        RenderGraph,
        bevy_human_hair::motion::HairMotionSystems.after(solve),
    );
}

type Root<'a> = (
    Entity,
    &'a GlobalTransform,
    Option<&'a Children>,
    Option<&'a InheritedVisibility>,
    Option<&'a Source>,
    Option<&'a HumanInspection>,
    Option<&'a HumanSkeleton>,
    Option<&'a HumanSkinning>,
    Option<&'a HumanAnimation>,
    Option<&'a HumanClock>,
    (
        Has<HumanGameDriven>,
        Option<&'a Display>,
        Option<&'a HumanStage>,
    ),
    &'a SimulationEpoch,
    &'a mut HumanClothMotionStatus,
    (
        Option<&'a mut Moving>,
        Option<&'a mut Driven>,
        Option<&'a Stopped>,
    ),
);

type Surface<'a> = (
    &'a HumanOwned,
    &'a HumanPart,
    &'a Mesh3d,
    Option<&'a SkinnedMesh>,
    Option<&'a mut Aabb>,
);

type Solved = Or<(With<Moving>, With<Stopped>)>;
/// A root whose marker is gone.
type Unmarked = (With<HumanClothMotionStatus>, Without<HumanClothMotion>);

/// The resources that give a solver its data and its memory.
#[derive(bevy::ecs::system::SystemParam)]
struct Stock<'w> {
    renders: Res<'w, Renders>,
    bind: Res<'w, RootBind>,
    limits: Res<'w, HumanResourceLimits>,
    reports: Res<'w, Reports>,
    rigs: ResMut<'w, Rigs>,
    resident: ResMut<'w, Residency>,
    meshes: ResMut<'w, Assets<Mesh>>,
}

/// Drive the solver of each actor, after its pose is complete.
#[allow(clippy::too_many_arguments)]
fn advance(
    mut commands: Commands,
    time: Res<Time>,
    wind: Res<HumanWind>,
    support: Res<VisibilitySupport>,
    mut stock: Stock,
    mut roots: Query<Root, With<HumanClothMotion>>,
    mut surfaces: Query<Surface>,
    solved: Query<Entity, Solved>,
    unmarked: Query<Entity, Unmarked>,
    joints: Query<&GlobalTransform>,
) {
    let mut kept = HashSet::new();
    for (
        root,
        transform,
        children,
        visible,
        source,
        human,
        skeleton,
        skinning,
        animation,
        clock,
        (driven, display, stage),
        epoch,
        mut status,
        (mut moving, frames, stopped),
    ) in &mut roots
    {
        let next = (|| {
            let (Some(source), Some(human), Some(skeleton)) = (source, human, skeleton) else {
                return HumanClothMotionStatus::Inactive;
            };
            let hidden = support.0 && visible.is_some_and(|v| !v.get());
            if hidden || display.is_some_and(Display::suspended) {
                return HumanClothMotionStatus::Inactive;
            }
            // The surfaces of the simple form go away soon.
            if stage == Some(&HumanStage::Simple) {
                return HumanClothMotionStatus::Pending;
            }
            let skinned = |reason: &str| HumanClothMotionStatus::Skinned(reason.into());
            if !stock.renders.0 {
                return skinned("the app has no renderer");
            }
            if !one_scale(transform) {
                return skinned("moving cloth needs one scale on all axes");
            }
            let mode = skinning.and_then(|s| s.mode);
            let key = Key {
                body: source.0,
                gpu: mode == Some(Skinning::Gpu4),
            };
            if let Some(stopped) = stopped
                && stopped.key == key
                && stopped.waits.is_none()
            {
                return HumanClothMotionStatus::Skinned(stopped.reason.clone());
            }
            let Some(pose) = pose(skeleton, transform, &joints) else {
                return skinned("the pose of the human is not finite");
            };
            // The surface of each garment.
            let mut worn = HashMap::new();
            for &child in children.into_iter().flatten() {
                if let Ok((owner, HumanPart::Attachment(asset), ..)) = surfaces.get(child)
                    && owner.root == root
                {
                    worn.insert(asset.clone(), child);
                }
            }
            let delta = if animation.is_some_and(|a| a.playback.paused) {
                0.0
            } else if driven {
                clock.map_or(0.0, HumanClock::delta_secs)
            } else {
                time.delta_secs()
            };
            let seen = Seen::new(epoch, animation);
            let mut frame = ClothFrame {
                joints: pose,
                root: transform.to_matrix(),
                delta,
                wind: wind.0,
                start: 0,
            };
            let stop = |commands: &mut Commands, reason: String, waits| {
                if *status != HumanClothMotionStatus::Skinned(reason.clone()) {
                    warn!("the garments of {root:?} follow the skin: {reason}");
                }
                commands.entity(root).insert(Stopped {
                    key,
                    reason: reason.clone(),
                    waits,
                });
                HumanClothMotionStatus::Skinned(reason)
            };

            if let Some(moving) = &moving {
                stock.rigs.wanted.insert(moving.key);
            }
            // A new build can replace the surfaces of the same garments.
            let known = moving.as_ref().is_some_and(|moving| {
                let mut all = moving.surfaces.iter();
                moving.key == key && all.all(|s| worn.values().any(|w| *w == s.entity))
            });
            let ready = if known {
                None
            } else if let Some(rig) = stopped.and_then(|s| s.waits.clone().filter(|_| s.key == key))
            {
                Some(rig)
            } else {
                let make = || {
                    let mut tangents = HashSet::new();
                    for (asset, surface) in &worn {
                        let mesh = surfaces.get(*surface).ok()?.2;
                        let mesh = stock.meshes.get(&mesh.0)?;
                        if mesh.contains_attribute(Mesh::ATTRIBUTE_TANGENT) {
                            tangents.insert(asset.clone());
                        }
                    }
                    let human = human.clone();
                    let pool = AsyncComputeTaskPool::try_get()?;
                    Some(pool.spawn(async move { rig(&human, &tangents, mode) }))
                };
                match stock.rigs.get(key, stock.limits.max_active_builds, make) {
                    Some(Ok(Some(rig))) => Some(rig),
                    Some(Ok(None)) => return HumanClothMotionStatus::Inactive,
                    Some(Err(reason)) => return stop(&mut commands, reason, None),
                    None => None,
                }
            };

            let Some(ready) = ready else {
                // Drive the solver that is there. While a task makes the rig of new clothes, the
                // garments that stay move on with the old one.
                let (Some(moving), Some(mut frames)) = (&mut moving, frames) else {
                    return HumanClothMotionStatus::Pending;
                };
                if !known {
                    return HumanClothMotionStatus::Pending;
                }
                let report = {
                    let reports = stock.reports.0.lock().unwrap();
                    let report = reports.get(&root);
                    let same = |(rig, _): &&Reported| rig.as_ptr() == Arc::as_ptr(&moving.rig);
                    report.filter(same).map(|(_, report)| report.clone())
                };
                if let Some(Report::Failed(reason)) = report {
                    return stop(&mut commands, reason, None);
                }
                if !moving.seen.same(&seen) {
                    moving.seen = seen;
                    moving.start = moving.start.wrapping_add(1);
                }
                frame.start = moving.start;
                kept.insert(root);
                let next = match report {
                    Some(Report::Simulated { steps, starts }) => {
                        if !moving.shown {
                            moving.shown = true;
                            for part in &mut moving.surfaces {
                                let Ok((_, _, mesh, skin, _)) = surfaces.get(part.entity) else {
                                    continue;
                                };
                                let mut surface = commands.entity(part.entity);
                                surface.insert((GpuPosed, NoAutoAabb));
                                if let Some(skin) = skin {
                                    part.skinned = Some((mesh.0.clone(), skin.clone()));
                                    let skin = SkinnedMesh {
                                        inverse_bindposes: stock.bind.0.clone(),
                                        joints: vec![root],
                                    };
                                    surface
                                        .insert((Mesh3d(part.mesh.clone()), skin))
                                        .remove::<DynamicSkinnedMeshBounds>();
                                }
                            }
                        }
                        HumanClothMotionStatus::Simulated {
                            steps,
                            resets: starts,
                        }
                    }
                    _ => HumanClothMotionStatus::Pending,
                };
                if moving.shown
                    && let Some(all) = moving.rig.bounds(&frame.joints)
                {
                    for part in &moving.surfaces {
                        if let Ok((.., Some(mut bounds))) = surfaces.get_mut(part.entity) {
                            bounds.set_if_neq(Aabb::from_min_max(all.min, all.max));
                        }
                    }
                }
                frames.frame = frame;
                return next;
            };

            let bytes = ready.bytes();
            let own = bytes.actor + if key.gpu { bytes.meshes } else { 0 };
            let limit = stock.limits.mesh_bytes;
            let lease = match stock.resident.lease((&ready, bytes.shared), own, limit) {
                Ok(lease) => lease,
                Err(error) => return stop(&mut commands, error.to_string(), Some(ready)),
            };
            if let Some(old) = &mut moving {
                for part in &mut old.surfaces {
                    follow_skin(&mut commands, part);
                }
            }
            let mut parts = Vec::new();
            for (i, asset) in ready.assets().enumerate() {
                let Some(&entity) = worn.get(asset) else {
                    return HumanClothMotionStatus::Pending;
                };
                // `cpu_full` gives each actor its own mesh. With `gpu4` the actors share one.
                let mesh = if key.gpu {
                    stock.meshes.add(ready.mesh(i))
                } else {
                    let Ok((_, _, mesh, ..)) = surfaces.get(entity) else {
                        return HumanClothMotionStatus::Pending;
                    };
                    mesh.0.clone()
                };
                parts.push(MovingSurface {
                    entity,
                    skinned: None,
                    mesh,
                });
            }
            let frames = Driven {
                rig: ready.clone(),
                meshes: parts.iter().map(|part| part.mesh.clone()).collect(),
                frame,
                #[cfg(feature = "hair-motion")]
                numbers: ready
                    .assets()
                    .map(|asset| {
                        let mut worn = crate::hair_motion::garments(human);
                        worn.position(|part| part.asset == *asset)
                            .map(|i| i as u32 + 1)
                    })
                    .collect(),
            };
            commands.entity(root).remove::<Stopped>().insert((
                Moving {
                    key,
                    rig: ready,
                    surfaces: parts,
                    shown: false,
                    seen,
                    start: 0,
                    _lease: lease,
                },
                frames,
            ));
            kept.insert(root);
            HumanClothMotionStatus::Pending
        })();
        // A solver without a frame releases its memory, and its garments follow the skin again.
        if !kept.contains(&root)
            && let Some(mut moving) = moving
        {
            release(&mut commands, root, &mut moving, &mut surfaces);
            stock.resident.set_changed();
        }
        status.set_if_neq(next);
    }
    for root in &solved {
        if !roots.contains(root) {
            commands.queue(move |world: &mut World| forget(world, root));
            stock.resident.set_changed();
        }
    }
    for root in &unmarked {
        commands.entity(root).remove::<HumanClothMotionStatus>();
    }
    // The renderer holds a rig for one more frame than its last actor.
    if stock.rigs.trim() {
        stock.resident.set_changed();
    }
}

/// Give a surface back to the skin.
fn follow_skin(commands: &mut Commands, part: &mut MovingSurface) {
    let Ok(mut surface) = commands.get_entity(part.entity) else {
        return;
    };
    surface.try_remove::<(GpuPosed, NoAutoAabb)>();
    if let Some((mesh, skin)) = part.skinned.take() {
        surface.try_insert((Mesh3d(mesh), skin, DynamicSkinnedMeshBounds));
    }
}

fn release(
    commands: &mut Commands,
    root: Entity,
    moving: &mut Moving,
    surfaces: &mut Query<Surface>,
) {
    for part in &mut moving.surfaces {
        follow_skin(commands, part);
        if let Ok((.., Some(mut bounds))) = surfaces.get_mut(part.entity) {
            // The bounds of the skin come back in this frame.
            bounds.set_changed();
        }
    }
    commands.entity(root).remove::<(Moving, Driven)>();
}

/// The marker of a root is gone: give its garments back to the skin.
fn forget(world: &mut World, root: Entity) {
    show_skinned(world, root);
    let Ok(mut entity) = world.get_entity_mut(root) else {
        return;
    };
    entity.remove::<Stopped>();
    let Some(moving) = entity.take::<Moving>() else {
        return;
    };
    entity.remove::<Driven>();
    for part in moving.surfaces {
        if let Ok(mut surface) = world.get_entity_mut(part.entity) {
            surface.remove::<(GpuPosed, NoAutoAabb)>();
        }
    }
}

/// Show the skinned meshes of a root before a build changes its skin. The next frame of the
/// solver takes the surfaces that stay.
pub(crate) fn show_skinned(world: &mut World, root: Entity) {
    let Some(mut moving) = world.get_mut::<Moving>(root) else {
        return;
    };
    moving.shown = false;
    let parts = moving
        .surfaces
        .iter_mut()
        .filter_map(|part| Some((part.entity, part.skinned.take()?)))
        .collect::<Vec<_>>();
    for (entity, (mesh, skin)) in parts {
        if let Ok(mut surface) = world.get_entity_mut(entity) {
            surface.insert((Mesh3d(mesh), skin, DynamicSkinnedMeshBounds));
        }
    }
}

/// The actors of this frame, in the render world.
#[derive(Resource, Default)]
struct Inputs(Vec<(Input, Vec<Option<u32>>)>);

fn extract(mut inputs: ResMut<Inputs>, actors: Extract<Query<(Entity, &Driven)>>) {
    inputs.0.clear();
    for (actor, driven) in &actors {
        let input = Input {
            actor,
            rig: driven.rig.clone(),
            meshes: driven.meshes.iter().map(Handle::id).collect(),
            frame: driven.frame.clone(),
        };
        #[cfg(feature = "hair-motion")]
        let numbers = driven.numbers.clone();
        #[cfg(not(feature = "hair-motion"))]
        let numbers = Vec::new();
        inputs.0.push((input, numbers));
    }
}

#[allow(clippy::too_many_arguments)]
fn solve(
    mut context: RenderContext,
    mut solver: ResMut<Solver>,
    inputs: Res<Inputs>,
    reports: Res<Reports>,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    #[cfg(feature = "hair-motion")] mut hair: ResMut<bevy_human_hair::motion::HairLiveSurfaces>,
) {
    let all = inputs.0.iter().map(|(input, _)| input);
    solver.retain(&all.clone().cloned().collect::<Vec<_>>());
    let mut reports = reports.0.lock().unwrap();
    reports.retain(|actor, _| all.clone().any(|input| input.actor == *actor));
    if inputs.0.is_empty() {
        return;
    }
    let computes = adapter
        .get_downlevel_capabilities()
        .flags
        .contains(DownlevelFlags::COMPUTE_SHADERS);
    let gpu = Gpu {
        device: &device,
        queue: &queue,
        cache: &cache,
        meshes: &meshes,
        allocator: &allocator,
    };
    // With `RenderDiagnosticsPlugin` a host sees the time of the solvers as `cloth_motion`.
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = context.command_encoder();
    let span = diagnostics.time_span(encoder, "cloth_motion");
    for (input, _numbers) in &inputs.0 {
        // An actor that failed stays with its reason until it gets another rig.
        if let Some((rig, Report::Failed(_))) = reports.get(&input.actor)
            && rig.as_ptr() == Arc::as_ptr(&input.rig)
        {
            solver.release(input.actor);
            continue;
        }
        let report = if computes {
            solver.advance(&gpu, encoder, input)
        } else {
            Err("the device has no compute shaders".into())
        };
        let report = report.unwrap_or_else(Report::Failed);
        #[cfg(feature = "hair-motion")]
        if matches!(report, Report::Simulated { .. }) {
            let moved = solver.vertices(input.actor).iter();
            let garments = input.rig.words().zip(moved).zip(_numbers);
            let live = garments.filter_map(|((words, vertices), number)| {
                Some(bevy_human_hair::motion::HairLiveSurface {
                    surface: (*number)?,
                    vertices: vertices.clone(),
                    stride: words.stride,
                    position: words.position,
                    normal: words.normal,
                })
            });
            hair.0.entry(input.actor).or_default().extend(live);
        }
        reports.insert(input.actor, (Arc::downgrade(&input.rig), report));
    }
    span.end(encoder);
}

//! Moves the hair and the beards of the humans with the solver of `bevy_human_hair`.
//!
//! The rest data of a dressed body comes from a background task and is shared. Each actor
//! has its own solver: this module gives it the pose, the clock and the wind of each frame,
//! and shows the moving hair once the solver has it. Until then, and wherever the solver
//! cannot run, the same hair follows the skin.
use crate::{
    HumanAnimation, HumanClock, HumanGameDriven, HumanInspection, HumanOwned, HumanPart,
    HumanResourceLimits, HumanSkeleton, HumanSkinning,
    lod::pose::Display,
    simulation::{EpochSystems, SimulationEpoch},
    skin::{GpuPosed, VisibilitySupport},
    surfaces::{Binding, Lease, Residency},
};
use bevy::{
    camera::{
        primitives::Aabb,
        visibility::{DynamicSkinnedMeshBounds, NoAutoAabb, VisibilitySystems},
    },
    mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    prelude::*,
    render::RenderApp,
    tasks::{AsyncComputeTaskPool, Task},
};
use bevy_human_hair::{
    FiberImages, HairBody, HairFrame, HairKind, HairMotion, HairMotionStatus, HairObstacle,
    HairRig, HairSpec, ScalpLandmarks, Style,
};
use human_core::{
    ContentDigest,
    animation::AdaptedClip,
    build::{GeneratedHuman, GeneratedPart},
    recipe::{HumanRecipe, RootMotion, Skinning},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Weak},
};

/// The joint that carries the scalp in the rig of the hair.
const HEAD: &str = "Head";

/// Moves the hair and the beard of one human on the GPU. A recipe with `hair.motion` or
/// `beard.motion` puts it on the root. Insert it yourself to move those of another recipe, and
/// remove it to return to ordinary skinning.
///
/// The hair moves at the detail level L0 while it is visible. Its solver follows the clock of
/// the actor, so a pause freezes it. A seek, another clip, a teleport and
/// [`HumanSimulationReset`](crate::HumanSimulationReset) start it again from the current pose.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(HumanHairMotionStatus, SimulationEpoch)]
pub struct HumanHairMotion {
    /// Move the hair of the scalp.
    pub hair: bool,
    /// Move the beard. Only a long one moves.
    pub beard: bool,
}

impl Default for HumanHairMotion {
    fn default() -> Self {
        Self {
            hair: true,
            beard: true,
        }
    }
}

impl HumanHairMotion {
    fn moves(self, kind: HairKind) -> bool {
        match kind {
            HairKind::Scalp => self.hair,
            HairKind::Beard => self.beard,
        }
    }
}

/// What the solver does with the hair and the beard of a [`HumanHairMotion`]. Where the two
/// differ, it is the first of `Skinned`, `Pending`, `Simulated` and `Inactive`.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum HumanHairMotionStatus {
    /// There is no hair to move now: the human is not ready, has none that moves, is hidden or
    /// is at a reduced detail level.
    #[default]
    Inactive,
    /// The solver prepares. The hair follows the skin meanwhile.
    Pending,
    /// The hair moves. The counts are those of its solver. A reset is a start from the
    /// skinned pose, and the first start counts.
    Simulated { steps: u64, resets: u64 },
    /// The solver cannot move this hair, for this reason. The same hair follows the skin.
    Skinned(String),
}

impl HumanHairMotionStatus {
    /// The state of the hair and the beard together.
    fn with(self, other: Self) -> Self {
        let rank = |status: &Self| match status {
            Self::Inactive => 0,
            Self::Simulated { .. } => 1,
            Self::Pending => 2,
            Self::Skinned(_) => 3,
        };
        if rank(&other) > rank(&self) {
            other
        } else {
            self
        }
    }
}

/// The velocity of the air in meters per second, in world space. It moves the hair of every
/// [`HumanHairMotion`]. The solver adds the changes of a natural wind to it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct HumanWind(pub Vec3);

/// The hair and the beard of the installed build.
#[derive(Component, Clone, PartialEq)]
struct Source {
    /// The style and the fit of each one that can move.
    hair: BTreeMap<HairKind, (Style, ContentDigest)>,
    /// The dressed body that they touch.
    body: ContentDigest,
}

/// The recipe put the marker on the root. A marker of the host stays when the recipe changes.
#[derive(Component)]
struct FromRecipe;

/// Take the hair of a new build. Only a marker that a recipe put on the root goes away again.
pub(crate) fn install(
    world: &mut World,
    root: Entity,
    recipe: &HumanRecipe,
    keys: &human_core::build::ProductKeys,
) {
    let hair = |kind| HairSpec::of(recipe, kind).filter(|hair| hair.style.moves());
    let fitted = keys.hair.iter();
    let fitted = fitted.filter_map(|(&kind, &key)| Some((kind, (hair(kind)?.style, key))));
    let source = Source {
        hair: fitted.collect(),
        body: keys.coverage,
    };
    let asked = |kind| source.hair.contains_key(&kind) && hair(kind).is_some_and(|h| h.motion);
    let motion = HumanHairMotion {
        hair: asked(HairKind::Scalp),
        beard: asked(HairKind::Beard),
    };
    let mut root = world.entity_mut(root);
    root.insert(source);
    let own = root.contains::<FromRecipe>() || !root.contains::<HumanHairMotion>();
    if own && (motion.hair || motion.beard) {
        root.insert((motion, FromRecipe));
    } else if own {
        root.remove::<(HumanHairMotion, FromRecipe)>();
    }
}

/// The garments of a human, in the order in which the hair knows them after the skin.
pub(crate) fn garments(human: &HumanInspection) -> impl Iterator<Item = &GeneratedPart> {
    let worn = &human.outfit.attachments;
    human.generated.attachments.iter().filter(move |part| {
        worn.values().any(|data| data.id == part.asset) && !part.geometry.positions.is_empty()
    })
}

/// What a rig is made of: the fitted hair, the dressed body, and the layout of the mesh.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    hair: ContentDigest,
    body: ContentDigest,
    gpu: bool,
}

enum Work {
    Running(Task<Result<HairRig, String>>),
    Done(Weak<HairRig>),
    Failed(String),
}

/// The rest data of all moving hair. Actors with the same key share one rig.
#[derive(Resource, Default)]
struct Rigs {
    work: HashMap<Key, Work>,
    /// The keys that an actor uses or waits for in this frame.
    wanted: HashSet<Key>,
}

impl Rigs {
    /// The rig of a key, or `None` while a task makes it. `most` bounds the running tasks.
    fn get(
        &mut self,
        key: Key,
        most: usize,
        make: impl FnOnce() -> Option<Task<Result<HairRig, String>>>,
    ) -> Result<Option<Arc<HairRig>>, String> {
        self.wanted.insert(key);
        if let Some(Work::Running(task)) = self.work.get_mut(&key) {
            let poll = futures_lite::future::poll_once(task);
            let Some(done) = futures_lite::future::block_on(poll) else {
                return Ok(None);
            };
            return match done {
                Ok(rig) => {
                    let rig = Arc::new(rig);
                    self.work.insert(key, Work::Done(Arc::downgrade(&rig)));
                    Ok(Some(rig))
                }
                Err(reason) => {
                    self.work.insert(key, Work::Failed(reason.clone()));
                    Err(reason)
                }
            };
        }
        match self.work.get(&key) {
            Some(Work::Failed(reason)) => return Err(reason.clone()),
            Some(Work::Done(rig)) => {
                if let Some(rig) = rig.upgrade() {
                    return Ok(Some(rig));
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
        Ok(None)
    }

    /// Drop the tasks and the results that no actor wants, and the rigs without holders. True
    /// while an unwanted rig is still in memory.
    fn trim(&mut self) -> bool {
        let wanted = std::mem::take(&mut self.wanted);
        self.work.retain(|key, work| match work {
            Work::Done(rig) => rig.strong_count() > 0,
            Work::Running(_) | Work::Failed(_) => wanted.contains(key),
        });
        self.work.keys().any(|key| !wanted.contains(key))
    }
}

/// Make the rest data of the hair of a dressed body. It runs on a task pool.
fn rig(
    human: &HumanInspection,
    atlas: &FiberImages,
    style: Style,
    skinning: Option<Skinning>,
) -> Result<HairRig, String> {
    let generated: &GeneratedHuman = &human.generated;
    let kind = style.kind();
    let build = human.hair.get(&kind);
    let build = build.ok_or("the build has no hair guides")?;
    let mut parts = generated.attachments.iter();
    let part = parts.find(|part| part.asset == kind.part());
    let part = part.ok_or("the build has no hair surface")?;
    let bones = &generated
        .rig
        .as_ref()
        .ok_or("moving hair needs a rig")?
        .bones;
    let mut head = Vec::<bool>::with_capacity(bones.len());
    for bone in bones {
        let below = bone.parent.is_some_and(|p| head[p as usize]);
        head.push(below || bone.name == HEAD);
    }
    if !head.contains(&true) {
        return Err("the rig has no head joint".into());
    }
    let mut surfaces = vec![HairObstacle {
        geometry: &generated.body,
        weights: &generated.body_weights,
    }];
    surfaces.extend(garments(human).map(|part| HairObstacle {
        geometry: &part.geometry,
        weights: &part.skin_weights,
    }));
    let body = HairBody {
        landmarks: ScalpLandmarks::hm08(&generated.logical_positions).map_err(|e| e.to_string())?,
        head: &head,
        surfaces: &surfaces,
    };
    let mesh = crate::surfaces::hair_mesh(part, atlas, skinning).map_err(|e| e.to_string())?;
    HairRig::new((build, part), style, &mesh, body).map_err(|e| e.to_string())
}

/// True where the app can draw. Without a renderer nothing moves hair.
#[derive(Resource)]
struct Renders(bool);

/// The inverse bind pose of a mesh that follows the root alone.
#[derive(Resource)]
struct RootBind(Handle<SkinnedMeshInverseBindposes>);

pub(crate) fn plugin(app: &mut App) {
    let renders = app.get_sub_app(RenderApp).is_some();
    let bind = app
        .world_mut()
        .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
        .add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]));
    app.insert_resource(Renders(renders))
        .insert_resource(RootBind(bind))
        .init_resource::<HumanWind>()
        .init_resource::<Rigs>()
        .add_systems(
            PostUpdate,
            advance
                .after(EpochSystems)
                .after(VisibilitySystems::CalculateBounds)
                .after(VisibilitySystems::VisibilityPropagate)
                .before(crate::skin::prepare_bounds)
                .before(VisibilitySystems::CheckVisibility),
        );
}

/// The solver of one hair surface.
#[derive(Component)]
struct Moving {
    key: Key,
    /// The mesh of the views while the hair follows the skin, for a mesh that actors share.
    skinned: Option<(Handle<Mesh>, SkinnedMesh)>,
    /// The mesh that the solver writes.
    mesh: Handle<Mesh>,
    shown: bool,
    seen: Seen,
    start: u64,
    /// The memory of the solver counts against the limits of the host until this drops.
    _lease: Lease,
}

/// The solver of a hair surface stopped, or never began. It stays so for the same key.
#[derive(Component)]
struct Stopped {
    key: Key,
    reason: String,
    /// The rig of a solver that waits for memory. It begins when the limits of the host allow.
    waits: Option<Arc<HairRig>>,
}

/// What starts the hair again when it changes.
#[derive(Clone)]
struct Seen {
    epoch: u64,
    playback: u64,
    policy: Option<RootMotion>,
    clip: Option<Arc<AdaptedClip>>,
}

impl Seen {
    fn same(&self, other: &Self) -> bool {
        let clip = match (&self.clip, &other.clip) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        clip && self.epoch == other.epoch
            && self.playback == other.playback
            && self.policy == other.policy
    }
}

type Root<'a> = (
    Entity,
    &'a HumanHairMotion,
    &'a GlobalTransform,
    Option<&'a Children>,
    Option<&'a Source>,
    Option<&'a HumanInspection>,
    Option<&'a HumanSkeleton>,
    Option<&'a HumanSkinning>,
    Option<&'a HumanAnimation>,
    Option<&'a HumanClock>,
    Has<HumanGameDriven>,
    Option<&'a Display>,
    &'a SimulationEpoch,
    &'a mut HumanHairMotionStatus,
);

type Surface<'a> = (
    &'a HumanOwned,
    &'a HumanPart,
    &'a Binding,
    &'a Mesh3d,
    Option<&'a SkinnedMesh>,
    Option<&'a InheritedVisibility>,
    Option<&'a mut Aabb>,
    Option<&'a mut Moving>,
    Option<&'a mut HairMotion>,
    Option<&'a HairMotionStatus>,
    Option<&'a Stopped>,
);

type Solved = Or<(With<Moving>, With<Stopped>)>;
/// A root whose marker is gone.
type Unmarked = (With<HumanHairMotionStatus>, Without<HumanHairMotion>);

/// The resources that give a solver its data and its memory.
#[derive(bevy::ecs::system::SystemParam)]
struct Stock<'w> {
    renders: Res<'w, Renders>,
    bind: Res<'w, RootBind>,
    limits: Res<'w, HumanResourceLimits>,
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
    mut roots: Query<Root>,
    mut surfaces: Query<Surface>,
    solved: Query<(Entity, &HumanOwned), Solved>,
    unmarked: Query<Entity, Unmarked>,
    joints: Query<&GlobalTransform>,
) {
    let mut kept = HashSet::new();
    for (
        root,
        marker,
        transform,
        children,
        source,
        human,
        skeleton,
        skinning,
        animation,
        clock,
        driven,
        display,
        epoch,
        mut status,
    ) in &mut roots
    {
        let mut both = HumanHairMotionStatus::Inactive;
        for kind in HairKind::ALL.into_iter().filter(|kind| marker.moves(*kind)) {
            let hair = children.into_iter().flatten().copied().find(|&child| {
                surfaces
                    .get(child)
                    .is_ok_and(|s| s.0.root == root && s.1.hair() == Some(kind))
            });
            let fitted = source.and_then(|source| Some((*source.hair.get(&kind)?, source.body)));
            let next = (|| {
                let (Some(hair), Some(((style, fit), body)), Some(human), Some(skeleton)) =
                    (hair, fitted, human, skeleton)
                else {
                    return HumanHairMotionStatus::Inactive;
                };
                let (_, _, binding, mesh, skin, visible, bounds, moving, motion, reported, stopped) =
                    surfaces.get_mut(hair).expect("found above");
                let hidden = support.0 && visible.is_some_and(|v| !v.get());
                if hidden || display.is_some_and(Display::suspended) {
                    return HumanHairMotionStatus::Inactive;
                }
                let skinned = |reason: &str| HumanHairMotionStatus::Skinned(reason.into());
                if !stock.renders.0 {
                    return skinned("the app has no renderer");
                }
                if !human.hair.contains_key(&kind) {
                    return skinned("the baked human has no hair guides");
                }
                if !one_scale(transform) {
                    return skinned("moving hair needs one scale on all axes");
                }
                let key = Key {
                    hair: fit,
                    body,
                    gpu: skin.is_some(),
                };
                if let Some(stopped) = stopped
                    && stopped.key == key
                    && stopped.waits.is_none()
                {
                    return HumanHairMotionStatus::Skinned(stopped.reason.clone());
                }
                let Some(pose) = pose(skeleton, transform, &joints) else {
                    return skinned("the pose of the human is not finite");
                };
                let delta = if animation.is_some_and(|a| a.playback.paused) {
                    0.0
                } else if driven {
                    clock.map_or(0.0, HumanClock::delta_secs)
                } else {
                    time.delta_secs()
                };
                let seen = Seen {
                    epoch: epoch.count,
                    playback: animation.map_or(0, |a| a.playback.discontinuity()),
                    policy: animation.map(|a| a.playback.root_motion),
                    clip: animation.map(|a| a.clip.clone()),
                };
                let mut frame = HairFrame {
                    joints: pose,
                    root: transform.to_matrix(),
                    delta,
                    wind: wind.0,
                    start: 0,
                };
                let stop = |commands: &mut Commands, reason: String, waits| {
                    if *status != HumanHairMotionStatus::Skinned(reason.clone()) {
                        warn!(
                            "the {} of {root:?} follows the skin: {reason}",
                            kind.field()
                        );
                    }
                    commands.entity(hair).insert(Stopped {
                        key,
                        reason: reason.clone(),
                        waits,
                    });
                    HumanHairMotionStatus::Skinned(reason)
                };

                if let Some(moving) = &moving {
                    stock.rigs.wanted.insert(moving.key);
                }
                let known = moving.as_ref().is_some_and(|moving| moving.key == key);
                let ready = if known {
                    None
                } else if let Some(rig) =
                    stopped.and_then(|s| s.waits.clone().filter(|_| s.key == key))
                {
                    Some(rig)
                } else {
                    let make = || {
                        let atlas = binding.hair_atlas()?;
                        let human = human.clone();
                        let skinning = skinning.and_then(|s| s.mode);
                        let pool = AsyncComputeTaskPool::try_get()?;
                        Some(pool.spawn(async move { rig(&human, &atlas, style, skinning) }))
                    };
                    match stock.rigs.get(key, stock.limits.max_active_builds, make) {
                        Ok(ready) => ready,
                        Err(reason) => return stop(&mut commands, reason, None),
                    }
                };

                let Some(ready) = ready else {
                    // Drive the solver that is there. While a task makes the rig of new clothes,
                    // the hair moves on with the old one.
                    let (Some(mut moving), Some(mut motion)) = (moving, motion) else {
                        return HumanHairMotionStatus::Pending;
                    };
                    if let Some(HairMotionStatus::Failed(reason)) = reported {
                        return stop(&mut commands, reason.clone(), None);
                    }
                    if !moving.seen.same(&seen) {
                        moving.seen = seen;
                        moving.start = moving.start.wrapping_add(1);
                    }
                    frame.start = moving.start;
                    kept.insert(hair);
                    let next = match reported {
                        Some(&HairMotionStatus::Simulated { steps, starts }) => {
                            if !moving.shown {
                                moving.shown = true;
                                let mut surface = commands.entity(hair);
                                surface.insert((GpuPosed, NoAutoAabb));
                                if let Some(skin) = skin {
                                    moving.skinned = Some((mesh.0.clone(), skin.clone()));
                                    let skin = SkinnedMesh {
                                        inverse_bindposes: stock.bind.0.clone(),
                                        joints: vec![root],
                                    };
                                    surface
                                        .insert((Mesh3d(moving.mesh.clone()), skin))
                                        .remove::<DynamicSkinnedMeshBounds>();
                                }
                            }
                            HumanHairMotionStatus::Simulated {
                                steps,
                                resets: starts,
                            }
                        }
                        _ => HumanHairMotionStatus::Pending,
                    };
                    if moving.shown
                        && let Some(mut bounds) = bounds
                        && let Some(all) = motion.rig.bounds(&frame.joints)
                    {
                        bounds.set_if_neq(Aabb::from_min_max(all.min, all.max));
                    }
                    motion.frame = frame;
                    return next;
                };

                let bytes = ready.bytes();
                let own = bytes.actor + if key.gpu { bytes.mesh } else { 0 };
                let limit = stock.limits.mesh_bytes;
                let lease = match stock.resident.lease((&ready, bytes.shared), own, limit) {
                    Ok(lease) => lease,
                    Err(error) => return stop(&mut commands, error.to_string(), Some(ready)),
                };
                // `cpu_full` gives each actor its own mesh. With `gpu4` the actors share one.
                let target = if key.gpu {
                    stock.meshes.add(ready.mesh())
                } else {
                    mesh.0.clone()
                };
                let mut surface = commands.entity(hair);
                if let Some(mut old) = moving {
                    follow_skin(&mut surface, old.skinned.take());
                }
                surface.remove::<Stopped>().insert((
                    Moving {
                        key,
                        skinned: None,
                        mesh: target.clone(),
                        shown: false,
                        seen,
                        start: 0,
                        _lease: lease,
                    },
                    HairMotion {
                        rig: ready,
                        mesh: target,
                        actor: root,
                        frame,
                    },
                    HairMotionStatus::Pending,
                ));
                kept.insert(hair);
                HumanHairMotionStatus::Pending
            })();
            both = both.with(next);
        }
        status.set_if_neq(both);
    }
    // A solver without a frame releases its memory, and its hair follows the skin again.
    for (surface, owner) in &solved {
        if !roots.contains(owner.root) {
            commands.entity(surface).remove::<Stopped>();
        }
        if kept.contains(&surface) {
            continue;
        }
        if let Ok((.., bounds, Some(mut moving), _, _, _)) = surfaces.get_mut(surface) {
            let mut surface = commands.entity(surface);
            follow_skin(&mut surface, moving.skinned.take());
            surface.remove::<(Moving, HairMotion, HairMotionStatus)>();
            if let Some(mut bounds) = bounds {
                // The bounds of the skin come back in this frame.
                bounds.set_changed();
            }
            stock.resident.set_changed();
        }
    }
    for root in &unmarked {
        commands.entity(root).remove::<HumanHairMotionStatus>();
    }
    // The renderer holds a rig for one more frame than its last actor.
    if stock.rigs.trim() {
        stock.resident.set_changed();
    }
}

/// Give a surface back to the skin.
fn follow_skin(surface: &mut EntityCommands, skinned: Option<(Handle<Mesh>, SkinnedMesh)>) {
    surface.remove::<(GpuPosed, NoAutoAabb)>();
    if let Some((mesh, skin)) = skinned {
        surface.insert((Mesh3d(mesh), skin, DynamicSkinnedMeshBounds));
    }
}

/// The skin matrices of the joints, in the space of the root.
fn pose(
    skeleton: &HumanSkeleton,
    root: &GlobalTransform,
    joints: &Query<&GlobalTransform>,
) -> Option<Vec<Mat4>> {
    let space = root.affine().inverse();
    let bound = skeleton.joints.iter().zip(skeleton.inverse_binds.iter());
    bound
        .map(|(&joint, bind)| {
            let matrix = Mat4::from(space * joints.get(joint).ok()?.affine()) * *bind;
            matrix.is_finite().then_some(matrix)
        })
        .collect()
}

/// A root that grows from nothing has no scale at first. Its hair waits for one.
fn one_scale(root: &GlobalTransform) -> bool {
    let [x, y, z] = root.affine().matrix3.to_cols_array_2d().map(Vec3::from);
    let scale = x.length();
    scale > 1e-4
        && [y, z]
            .iter()
            .all(|a| (a.length() - scale).abs() < 1e-3 * scale)
        && x.dot(y).abs() < 1e-3 * scale * scale
        && x.cross(y).dot(z) > 0.0
}

/// Show the skinned mesh of each surface of a root before a build changes its skin. The next
/// frame of the solver takes the surfaces that stay.
pub(crate) fn show_skinned(world: &mut World, root: Entity) {
    let children = world.get::<Children>(root).map(|c| c.to_vec());
    for child in children.into_iter().flatten() {
        let Some(mut moving) = world.get_mut::<Moving>(child) else {
            continue;
        };
        if let Some((mesh, skin)) = moving.skinned.take() {
            moving.shown = false;
            world
                .entity_mut(child)
                .insert((Mesh3d(mesh), skin, DynamicSkinnedMeshBounds));
        }
    }
}

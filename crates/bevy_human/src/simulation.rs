//! What the solvers of an actor share: the wind, the pose, and what makes them start again: the
//! marker of the host, and a jump of the root.
use crate::HumanAnimation;
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
use crate::HumanSkeleton;
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::*;
use human_core::{animation::AdaptedClip, recipe::RootMotion};
use std::sync::Arc;

/// The velocity of the air in meters per second, in world space. It moves the hair and the
/// garments of every actor that has moving ones. The solvers add the changes of a natural wind
/// to it.
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct HumanWind(pub Vec3);

/// The inverse bind pose of a mesh that follows the root alone.
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
#[derive(Resource)]
pub(crate) struct RootBind(pub Handle<SkinnedMeshInverseBindposes>);

/// What starts a solver again when it changes.
#[derive(Clone)]
pub(crate) struct Seen {
    epoch: u64,
    playback: u64,
    policy: Option<RootMotion>,
    clip: Option<Arc<AdaptedClip>>,
}

impl Seen {
    /// `epoch` is a count of [`SimulationEpoch`].
    pub fn new(epoch: u64, animation: Option<&HumanAnimation>) -> Self {
        Self {
            epoch,
            playback: animation.map_or(0, |a| a.playback.discontinuity()),
            policy: animation.map(|a| a.playback.root_motion),
            clip: animation.map(|a| a.clip.clone()),
        }
    }

    pub fn same(&self, other: &Self) -> bool {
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

/// The skin matrices of the joints, in the space of the root.
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
pub(crate) fn pose(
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

/// A root that grows from nothing has no scale at first. Its solvers wait for one.
pub(crate) fn one_scale(root: &GlobalTransform) -> bool {
    let [x, y, z] = root.affine().matrix3.to_cols_array_2d().map(Vec3::from);
    let scale = x.length();
    scale > 1e-4
        && [y, z]
            .iter()
            .all(|a| (a.length() - scale).abs() < 1e-3 * scale)
        && x.dot(y).abs() < 1e-3 * scale * scale
        && x.cross(y).dot(z) > 0.0
}

/// Insert on the root for a teleport or a discontinuous host pose. Consumed
/// once after transform propagation. All solvers start at the current pose.
#[derive(Component, Default)]
pub struct HumanSimulationReset;

/// The way in meters and the turn in radians that a root can make in a frame. A longer one is
/// a teleport.
const FARTHEST: f32 = 1.0;
const WIDEST: f32 = 1.3;

/// Counts the starts of the solvers of a root.
#[derive(Component, Default)]
pub(crate) struct SimulationEpoch {
    pub count: u64,
    /// The jumps of the root. Its pose goes on as if nothing had happened.
    pub jumps: u64,
    /// The place and the turn of the root in the last frame.
    last: Option<(Vec3, Quat)>,
    /// The velocity of the root in meters per second, as a mean of the last frames.
    pub speed: Vec3,
}

impl SimulationEpoch {
    /// Start the solvers again from the pose of this frame.
    pub fn next(&mut self) {
        self.count = self.count.wrapping_add(1);
    }

    /// The count for a solver that also starts again after a jump.
    pub fn with_jumps(&self) -> u64 {
        self.count.wrapping_add(self.jumps)
    }
}

#[cfg(feature = "hair-motion")]
type NoHair = Without<crate::HumanHairMotion>;
#[cfg(not(feature = "hair-motion"))]
type NoHair = ();
#[cfg(feature = "cloth-motion")]
type NoGarments = Without<crate::HumanClothMotion>;
#[cfg(not(feature = "cloth-motion"))]
type NoGarments = ();

/// The systems in `PostUpdate` that prepare the epochs of this frame.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EpochSystems;

pub(crate) fn install(app: &mut App) {
    #[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
    {
        let bind = app
            .world_mut()
            .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
            .add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]));
        app.insert_resource(RootBind(bind))
            .init_resource::<HumanWind>();
    }
    app.add_systems(
        PostUpdate,
        (watch, retire)
            .in_set(EpochSystems)
            .after(bevy::transform::TransformSystems::Propagate),
    );
}

type Root<'a> = (
    Entity,
    &'a GlobalTransform,
    Option<&'a mut SimulationEpoch>,
    Has<HumanSimulationReset>,
);

type Watched = Or<(With<SimulationEpoch>, With<HumanSimulationReset>)>;

pub(crate) fn watch(mut commands: Commands, time: Res<Time>, mut roots: Query<Root, Watched>) {
    let delta = time.delta_secs();
    for (entity, transform, epoch, reset) in &mut roots {
        if let Some(mut epoch) = epoch {
            let (at, turn) = (transform.translation(), transform.rotation());
            let last = epoch.last.replace((at, turn));
            let jumped = last.is_some_and(|(place, last)| {
                at.distance(place) > FARTHEST || turn.angle_between(last) > WIDEST
            });
            if reset {
                epoch.next();
            } else if jumped {
                epoch.jumps = epoch.jumps.wrapping_add(1);
            } else if let Some((place, _)) = last
                && delta > 0.0
            {
                // A host can move a root in steps of its own.
                let speed = (at - place) / delta;
                let share = (delta * 10.0).min(1.0);
                epoch.speed = epoch.speed.lerp(speed, share);
            }
        }
        if reset {
            commands.entity(entity).remove::<HumanSimulationReset>();
        }
    }
}

type Idle = (
    With<SimulationEpoch>,
    Without<crate::HumanJelly>,
    NoHair,
    NoGarments,
);

/// Removing a marker leaves its required components on the entity. Check the final state, so
/// that a remove and an insert in the same frame keep the epoch.
fn retire(mut commands: Commands, idle: Query<Entity, Idle>) {
    for entity in &idle {
        commands.entity(entity).remove::<SimulationEpoch>();
    }
}

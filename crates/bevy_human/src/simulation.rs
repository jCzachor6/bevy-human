//! What makes the solvers of an actor start again: the marker of the host, and a jump of the
//! root. The cloth, the soft body and the hair share it.
use bevy::prelude::*;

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
    /// The place and the turn of the root in the last frame.
    last: Option<(Vec3, Quat)>,
}

impl SimulationEpoch {
    /// Start the solvers again from the pose of this frame.
    pub fn next(&mut self) {
        self.count = self.count.wrapping_add(1);
    }
}

#[cfg(feature = "tinynedo")]
type NoCloth = (Without<crate::HumanCloth>, Without<crate::HumanSoftBody>);
#[cfg(not(feature = "tinynedo"))]
type NoCloth = ();
#[cfg(feature = "hair-motion")]
type NoHair = Without<crate::HumanHairMotion>;
#[cfg(not(feature = "hair-motion"))]
type NoHair = ();

/// The systems in `PostUpdate` that prepare the epochs of this frame.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EpochSystems;

pub(crate) fn install(app: &mut App) {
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

pub(crate) fn watch(mut commands: Commands, mut roots: Query<Root, Watched>) {
    for (entity, transform, epoch, reset) in &mut roots {
        if let Some(mut epoch) = epoch {
            let (at, turn) = (transform.translation(), transform.rotation());
            let jumped = epoch.last.replace((at, turn)).is_some_and(|(place, last)| {
                at.distance(place) > FARTHEST || turn.angle_between(last) > WIDEST
            });
            if reset || jumped {
                epoch.next();
            }
        }
        if reset {
            commands.entity(entity).remove::<HumanSimulationReset>();
        }
    }
}

/// Removing a marker leaves its required components on the entity. Check the final state, so
/// that a remove and an insert in the same frame keep the epoch.
fn retire(mut commands: Commands, idle: Query<Entity, (With<SimulationEpoch>, NoCloth, NoHair)>) {
    for entity in &idle {
        commands.entity(entity).remove::<SimulationEpoch>();
    }
}

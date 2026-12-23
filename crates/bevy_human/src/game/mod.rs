//! The optional game layer. [`HumanGamePlugin`] adds game systems for the roots that carry a
//! [`HumanCharacter`]. A root without it, and an app without the plugin, behave as with
//! [`HumanPlugin`](crate::HumanPlugin) alone.
mod action;
mod action_prepare;
#[cfg(test)]
mod action_tests;
mod actions;
mod character;
mod clock;
mod locomotion;
mod motion;
#[cfg(test)]
mod outfit_tests;
#[cfg(test)]
mod owner_tests;
mod playback;
mod prepare;
mod set;
mod snapshot;
pub(crate) use snapshot::RestoredPlayback;
pub use snapshot::{HumanGameId, HumanRestoreFailed, HumanRestoring, HumanSnapshot};
#[cfg(test)]
mod tests;

pub use action::{
    DEFAULT_FADE_IN, DEFAULT_FADE_OUT, HumanAction, HumanActionMarker, HumanActionMask,
    HumanActionSet,
};
pub use action_prepare::{HumanActionClips, HumanActionProblem, HumanActionProblemKind};
pub use actions::{
    HumanActionCancel, HumanActionPlaying, HumanActions, HumanAnimationEvent,
    HumanAnimationEventKind, HumanFoot, HumanPlayInstance,
};
pub use character::{HumanCharacter, HumanCharacterKind, HumanMotionSettings};
pub use clock::{HumanClock, HumanClockMode};
pub use locomotion::{
    DEFAULT_RUN_SPEED, DEFAULT_SPRINT_SPEED, DEFAULT_WALK_SPEED, Gaits, HumanLocomotion,
    JUMP_MIN_SPEED, LAND_MOVING_MIN, LocomotionInput, LocomotionMachine, OneShots,
};
pub use motion::{COURSE_MIN_SPEED, HumanFacing, HumanMotion, HumanMotionState};
pub use playback::{CROSSFADE_SECONDS, HumanGameDriven, HumanMotionPlayback};
pub use prepare::{HumanMotionClips, HumanMotionProblem, HumanMotionProblemKind};
pub use set::{HumanMotionClip, HumanMotionSet, LocomotionRole, RELAXED_STAND};

use crate::{HumanPlaybackSet, HumanPlugin};
use bevy::prelude::*;

/// The game systems of one frame, in `PostUpdate`.
///
/// The order of a frame is:
/// 1. The host writes its intent in `FixedUpdate` and `Update`: the [`HumanMotion`] and the
///    `Transform` of each root. A host that steps an actor itself gives the time with
///    [`HumanClock::advance`] there too.
/// 2. `PostUpdate`: the game systems run in this set, in the order of its variants. They read
///    the intent after all `Update` systems of the host.
/// 3. `PostUpdate`: the sets of [`HumanPlaybackSet`] run after this set: `Animation`, `Face`,
///    `Corrections`, `Ik` and `Sockets` before the transforms propagate, and `Skinning` after.
///    A correction of the host in `Corrections` or `Ik` applies to the pose that `Pose` wrote.
///
/// The variants run in this order, one after the other: `Clock`, `Motion`, `Prepare`,
/// `Locomotion`, `Actions`, `Pose`. `Clock` starts the tick of each actor. `Motion`, `Locomotion`
/// and `Actions` are the simulation: they change an actor only in a frame in which its
/// [`HumanClock`] advanced, by the step of that clock. `Pose` is the display: it writes the joints
/// from the state of the last tick in every frame and layers the actions over the locomotion. It
/// changes no state of the simulation; it only notes when the host takes the pose or gives it
/// back ([`HumanHostPose`](crate::HumanHostPose)), and keeps the last pose of the host for the
/// fade back.
///
/// A system of the host that must see the derived state of this frame runs after
/// [`HumanGameSet::Motion`]. A system that writes the intent runs in `Update` or earlier. A
/// system that reads the [`HumanAnimationEvent`]s of this frame, with a `MessageReader`, runs
/// after [`HumanGameSet::Actions`]; one in `Update` reads them in the next frame. A system that
/// plays an action runs in `Update` or earlier too: the plugin starts it in `Actions`.
/// Later game systems join this set as new variants and order themselves inside it.
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone, Copy)]
#[non_exhaustive]
pub enum HumanGameSet {
    /// Starts the tick of each opted-in root: a [`HumanClock`] takes the delta of `Time` or the
    /// time that the host gave.
    Clock,
    /// Derives the [`HumanMotionState`] of each opted-in root from its [`HumanMotion`].
    Motion,
    /// Prepares the clips of each [`HumanMotionSet`] on a task, installs the finished
    /// [`HumanMotionClips`] and gives a root with a ready clip to the game layer
    /// ([`HumanGameDriven`]).
    Prepare,
    /// Maps the motion to a [`HumanLocomotion`] role and steps the [`HumanMotionPlayback`] of
    /// the actor: the weights of its clips, the shared phase and the fades.
    Locomotion,
    /// Delivers the foot contacts of the shared phase and runs the [`HumanActions`] of each
    /// actor: the requests of the host, the time of the action that plays, its markers and its
    /// completion or cancellation. It sends the [`HumanAnimationEvent`]s.
    Actions,
    /// Writes the canonical joints of each driven actor from its [`HumanMotionPlayback`] with its
    /// actions layered over it, and an identity [`HumanRootMotion`](crate::HumanRootMotion). An
    /// actor whose pose the host owns ([`HumanHostPose`](crate::HumanHostPose)) gets no joint,
    /// and fades back in when the host gives the pose back.
    Pose,
}

/// Adds the game layer on top of [`HumanPlugin`](crate::HumanPlugin). Add the low-level plugin
/// first: this plugin does not add it.
///
/// Its systems act only on roots with a [`HumanCharacter`]. An actor without one, and an app
/// without this plugin, keep the recipe clips, `HumanAnimation` and the direct clip controls
/// exactly as before. The game owns movement, collision, input and AI.
#[derive(Default)]
pub struct HumanGamePlugin;

impl Plugin for HumanGamePlugin {
    fn build(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<HumanPlugin>(),
            "HUMAN_INFRASTRUCTURE: add HumanPlugin before HumanGamePlugin"
        );
        app.init_resource::<crate::HumanLodSettings>();
        #[cfg(feature = "render")]
        crate::lod::install(app);
        app.configure_sets(
            PostUpdate,
            (
                HumanGameSet::Clock,
                HumanGameSet::Motion,
                HumanGameSet::Prepare,
                HumanGameSet::Locomotion,
                HumanGameSet::Actions,
                HumanGameSet::Pose,
            )
                .chain()
                .before(HumanPlaybackSet::Animation),
        )
        .add_message::<HumanAnimationEvent>()
        .add_systems(Last, snapshot::clear_restored)
        .add_systems(
            PostUpdate,
            (
                clock::advance_clocks.in_set(HumanGameSet::Clock),
                motion::update_motion_state.in_set(HumanGameSet::Motion),
                (
                    prepare::finish_preparation,
                    prepare::start_preparation,
                    prepare::update_ownership,
                    action_prepare::finish_action_preparation,
                    action_prepare::start_action_preparation,
                    action_prepare::release_actions,
                )
                    .chain()
                    .in_set(HumanGameSet::Prepare),
                (locomotion::update_locomotion, playback::step_motion)
                    .chain()
                    .in_set(HumanGameSet::Locomotion),
                (
                    actions::emit_contacts,
                    actions::step_actions,
                    snapshot::finish_restores.run_if(any_with_component::<HumanRestoring>),
                )
                    .chain()
                    .in_set(HumanGameSet::Actions),
                (playback::follow_host, playback::show_motion)
                    .chain()
                    .in_set(HumanGameSet::Pose),
            ),
        );
    }
}

/// Keep the prepared clips and pending sets when their rig and source pins still match.
pub(crate) fn reuse_clips(world: &mut World, root: Entity, before: u64, next: u64) {
    macro_rules! carry {
        ($ty:ty) => {
            if let Some(mut set) = world.get_mut::<$ty>(root)
                && set.generation == before
            {
                set.generation = next;
            }
        };
    }
    carry!(HumanMotionClips);
    carry!(HumanActionClips);
    carry!(prepare::HumanMotionJob);
    carry!(action_prepare::HumanActionJob);
}

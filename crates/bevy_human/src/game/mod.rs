//! The optional game layer. [`HumanGamePlugin`] adds game systems for the roots that carry a
//! [`HumanCharacter`]. A root without it, and an app without the plugin, behave as with
//! [`HumanPlugin`](crate::HumanPlugin) alone.
mod character;
mod clock;
mod locomotion;
mod motion;
mod playback;
mod prepare;
mod set;
#[cfg(test)]
mod tests;

pub use character::{HumanCharacter, HumanCharacterKind, HumanMotionSettings};
pub use clock::{HumanClock, HumanClockMode};
pub use locomotion::{
    DEFAULT_RUN_SPEED, DEFAULT_SPRINT_SPEED, DEFAULT_WALK_SPEED, Gaits, HumanLocomotion,
    JUMP_MIN_SPEED, LAND_MOVING_MIN, LocomotionInput, LocomotionMachine, OneShots,
};
pub use motion::{COURSE_MIN_SPEED, HumanFacing, HumanMotion, HumanMotionState};
pub use playback::{CROSSFADE_SECONDS, HumanGameDriven, HumanMotionPlayback};
pub use prepare::{HumanMotionClips, HumanMotionProblem, HumanMotionProblemKind};
pub use set::{HumanMotionClip, HumanMotionSet, LocomotionRole};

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
/// 3. `PostUpdate`: [`HumanPlaybackSet::Animation`], `Face` and `Sockets` run after this set.
///    Everything runs before the transforms propagate.
///
/// The variants run in this order, one after the other: `Clock`, `Motion`, `Prepare`,
/// `Locomotion`, `Pose`. `Clock` starts the tick of each actor. `Motion` and `Locomotion` are the
/// simulation: they change an actor only in a frame in which its [`HumanClock`] advanced, by the
/// step of that clock. `Pose` is the display: it writes the joints from the state of the last tick
/// in every frame and changes no state.
///
/// A system of the host that must see the derived state of this frame runs after
/// [`HumanGameSet::Motion`]. A system that writes the intent runs in `Update` or earlier.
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
    /// Writes the canonical joints of each driven actor from its [`HumanMotionPlayback`], and an
    /// identity [`HumanRootMotion`](crate::HumanRootMotion).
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
        app.configure_sets(
            PostUpdate,
            (
                HumanGameSet::Clock,
                HumanGameSet::Motion,
                HumanGameSet::Prepare,
                HumanGameSet::Locomotion,
                HumanGameSet::Pose,
            )
                .chain()
                .before(HumanPlaybackSet::Animation),
        )
        .add_systems(
            PostUpdate,
            (
                clock::advance_clocks.in_set(HumanGameSet::Clock),
                motion::update_motion_state.in_set(HumanGameSet::Motion),
                (
                    prepare::finish_preparation,
                    prepare::start_preparation,
                    prepare::update_ownership,
                )
                    .chain()
                    .in_set(HumanGameSet::Prepare),
                (locomotion::update_locomotion, playback::step_motion)
                    .chain()
                    .in_set(HumanGameSet::Locomotion),
                playback::show_motion.in_set(HumanGameSet::Pose),
            ),
        );
    }
}

//! The locomotion roles and the motion set that names a clip for each of them.
use bevy::prelude::*;
use human_core::AssetId;

use super::{actions::HumanActions, locomotion::HumanLocomotion, playback::HumanMotionPlayback};

/// What an actor does with its body while it moves. A role is filled with a clip by a
/// [`HumanMotionSet`]. The roles that a set leaves empty fall back to others, see
/// [`LocomotionRole::fallback`].
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum LocomotionRole {
    /// Standing still.
    Idle,
    /// Moving forward at a walking speed.
    Walk,
    /// Moving forward at a running speed.
    Run,
    /// Moving forward faster than a run.
    Sprint,
    /// Moving to the left of the facing.
    StrafeLeft,
    /// Moving to the right of the facing.
    StrafeRight,
    /// Moving backwards.
    Back,
    /// Leaving the ground upwards. It plays once, then the actor falls.
    Jump,
    /// Being in the air.
    Fall,
    /// Reaching the ground. It plays once, then the ground state follows.
    Land,
}

impl LocomotionRole {
    /// Every role, in the order of the variants.
    pub const ALL: [Self; 10] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::Sprint,
        Self::StrafeLeft,
        Self::StrafeRight,
        Self::Back,
        Self::Jump,
        Self::Fall,
        Self::Land,
    ];

    /// The position of the role in [`Self::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The name of the role, for messages.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Sprint => "sprint",
            Self::StrafeLeft => "strafe left",
            Self::StrafeRight => "strafe right",
            Self::Back => "back",
            Self::Jump => "jump",
            Self::Fall => "fall",
            Self::Land => "land",
        }
    }

    /// Whether the clip of the role repeats. The jump and the land play once and hold their
    /// last pose.
    pub const fn looping(self) -> bool {
        !matches!(self, Self::Jump | Self::Land)
    }

    /// Whether the role moves the actor over the ground, so that its clip has a gait speed.
    pub const fn moving(self) -> bool {
        matches!(
            self,
            Self::Walk
                | Self::Run
                | Self::Sprint
                | Self::StrafeLeft
                | Self::StrafeRight
                | Self::Back
        )
    }

    /// The roles that stand in for this one when the set has no clip for it, in the order of
    /// the try. When none of them has a clip either, the actor plays the first role of
    /// [`Self::ALL`] that has one.
    ///
    /// | Role | Falls back to |
    /// | --- | --- |
    /// | run | walk, idle |
    /// | sprint | run, walk, idle |
    /// | walk | run, idle |
    /// | strafe left, strafe right, back | walk, run, idle |
    /// | jump | fall, idle |
    /// | fall | jump, idle |
    /// | land | idle |
    /// | idle | walk |
    pub const fn fallback(self) -> &'static [Self] {
        match self {
            Self::Idle => &[Self::Walk],
            Self::Walk => &[Self::Run, Self::Idle],
            Self::Run => &[Self::Walk, Self::Idle],
            Self::Sprint => &[Self::Run, Self::Walk, Self::Idle],
            Self::StrafeLeft | Self::StrafeRight | Self::Back => {
                &[Self::Walk, Self::Run, Self::Idle]
            }
            Self::Jump => &[Self::Fall, Self::Idle],
            Self::Fall => &[Self::Jump, Self::Idle],
            Self::Land => &[Self::Idle],
        }
    }
}

/// The clip of one role, and the clip that measures how fast the role moves.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HumanMotionClip {
    /// The clip that the actor shows. Use an `in_place` clip: the game moves the root.
    pub clip: AssetId,
    /// The `root_motion` clip of the same gait. The plugin measures its distance per cycle on
    /// the body of the actor and takes the speed of the gait from it. A role without it has
    /// no measured speed.
    pub speed_clip: Option<AssetId>,
}

impl HumanMotionClip {
    /// A clip that is only shown.
    pub fn new(clip: AssetId) -> Self {
        Self {
            clip,
            speed_clip: None,
        }
    }

    /// A clip with the root-motion clip that gives its speed.
    pub fn measured(clip: AssetId, speed_clip: AssetId) -> Self {
        Self {
            clip,
            speed_clip: Some(speed_clip),
        }
    }
}

/// The clips that an actor uses to move, one for each [`LocomotionRole`]. This is host data on
/// the root: the plugin never writes it and a rebuild keeps it. A role may stay empty.
///
/// The plugin prepares the clips for the body of the actor on a task, and keeps the result in
/// a [`HumanMotionClips`](crate::HumanMotionClips). Change the set to prepare it again.
/// Inserting the set brings a [`HumanLocomotion`], a [`HumanMotionPlayback`] and the
/// [`HumanActions`](crate::HumanActions) that carry the foot contacts and the actions.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[require(HumanLocomotion, HumanMotionPlayback, HumanActions)]
pub struct HumanMotionSet {
    clips: [Option<HumanMotionClip>; LocomotionRole::ALL.len()],
}

impl HumanMotionSet {
    /// A set without clips.
    pub fn new() -> Self {
        Self::default()
    }

    /// The clips of this library. The idle is the relaxed stand of the package `human.motion`.
    /// The other roles have the `in_place` variants of clips of `ual.core`: Walk_Loop,
    /// Jog_Fwd_Loop, Sprint_Loop, Jog_Left_Loop, Jog_Right_Loop, Jog_Bwd_Loop, Jump_Start,
    /// Jump_Loop and Jump_Land. The speeds of the gaits come from the matching `root_motion`
    /// clips. The recipe of the actor pins both packages.
    pub fn people() -> Self {
        let gait = |name: &str| {
            HumanMotionClip::measured(ual_clip("in_place", name), ual_clip("root_motion", name))
        };
        let shown = |name: &str| HumanMotionClip::new(ual_clip("in_place", name));
        let stand = AssetId::new(RELAXED_STAND).expect("a valid clip id");
        Self::new()
            .with(LocomotionRole::Idle, HumanMotionClip::new(stand))
            .with(LocomotionRole::Walk, gait("Walk_Loop"))
            .with(LocomotionRole::Run, gait("Jog_Fwd_Loop"))
            .with(LocomotionRole::Sprint, gait("Sprint_Loop"))
            .with(LocomotionRole::StrafeLeft, gait("Jog_Left_Loop"))
            .with(LocomotionRole::StrafeRight, gait("Jog_Right_Loop"))
            .with(LocomotionRole::Back, gait("Jog_Bwd_Loop"))
            .with(LocomotionRole::Jump, shown("Jump_Start"))
            .with(LocomotionRole::Fall, shown("Jump_Loop"))
            .with(LocomotionRole::Land, shown("Jump_Land"))
    }

    /// The clip of a role, or `None` when the role is empty.
    pub fn get(&self, role: LocomotionRole) -> Option<&HumanMotionClip> {
        self.clips[role.index()].as_ref()
    }

    /// Fills a role.
    pub fn set(&mut self, role: LocomotionRole, clip: HumanMotionClip) {
        self.clips[role.index()] = Some(clip);
    }

    /// Empties a role.
    pub fn clear(&mut self, role: LocomotionRole) {
        self.clips[role.index()] = None;
    }

    /// The set with a role filled.
    pub fn with(mut self, role: LocomotionRole, clip: HumanMotionClip) -> Self {
        self.set(role, clip);
        self
    }

    /// The set with a role emptied.
    pub fn without(mut self, role: LocomotionRole) -> Self {
        self.clear(role);
        self
    }

    /// The filled roles with their clips, in the order of [`LocomotionRole::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = (LocomotionRole, &HumanMotionClip)> {
        LocomotionRole::ALL
            .into_iter()
            .filter_map(|role| self.get(role).map(|clip| (role, clip)))
    }
}

/// A human who stands at ease, for ten seconds without a seam.
pub const RELAXED_STAND: &str = "human.motion/animations/in_place/Stand_Relaxed_Loop";

/// The id of a clip of the UAL package of this library.
fn ual_clip(family: &str, name: &str) -> AssetId {
    AssetId::new(format!("ual.core/animations/{family}/{name}")).expect("a valid clip id")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roles_have_their_index_and_a_fallback_that_ends_without_a_loop() {
        for (index, role) in LocomotionRole::ALL.into_iter().enumerate() {
            assert_eq!(role.index(), index);
            assert!(!role.name().is_empty());
            // A fallback never names the role itself.
            assert!(!role.fallback().contains(&role));
        }
        assert!(!LocomotionRole::Jump.looping() && !LocomotionRole::Land.looping());
        assert!(LocomotionRole::Fall.looping() && LocomotionRole::Idle.looping());
        assert!(LocomotionRole::Back.moving() && !LocomotionRole::Idle.moving());
        assert_eq!(
            LocomotionRole::Run.fallback(),
            &[LocomotionRole::Walk, LocomotionRole::Idle]
        );
        assert_eq!(
            LocomotionRole::StrafeLeft.fallback()[0],
            LocomotionRole::Walk
        );
        assert_eq!(
            LocomotionRole::Jump.fallback(),
            &[LocomotionRole::Fall, LocomotionRole::Idle]
        );
        assert_eq!(LocomotionRole::Land.fallback(), &[LocomotionRole::Idle]);
    }

    #[test]
    fn the_set_of_the_library_names_in_place_clips_and_measures_the_gaits() {
        let set = HumanMotionSet::people();
        assert_eq!(set.iter().count(), 10);
        for (role, clip) in set.iter() {
            let package = match role {
                LocomotionRole::Idle => "human.motion",
                _ => "ual.core",
            };
            let family = format!("{package}/animations/in_place/");
            assert!(clip.clip.as_str().starts_with(&family));
            // The gaits are measured on the root-motion clip of the same name.
            match clip.speed_clip.as_ref() {
                Some(speed) => {
                    assert!(role.moving(), "{}", role.name());
                    assert_eq!(
                        speed.as_str(),
                        clip.clip.as_str().replace("/in_place/", "/root_motion/")
                    );
                }
                None => assert!(!role.moving(), "{}", role.name()),
            }
        }
        assert_eq!(
            set.get(LocomotionRole::Fall).unwrap().clip.as_str(),
            "ual.core/animations/in_place/Jump_Loop"
        );
    }

    #[test]
    fn a_role_can_stay_empty() {
        let set = HumanMotionSet::people().without(LocomotionRole::Run);
        assert!(set.get(LocomotionRole::Run).is_none());
        assert_eq!(set.iter().count(), 9);
        assert_eq!(HumanMotionSet::new().iter().count(), 0);
        assert_ne!(set, HumanMotionSet::people());
    }
}

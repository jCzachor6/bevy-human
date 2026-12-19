//! The opt-in marker of a game actor and its settings.
use super::{
    clock::HumanClock,
    motion::{HumanMotion, HumanMotionState},
};
use bevy::prelude::*;

/// What the host calls the actor. It is a label that the host can read. The library never
/// branches on it: every difference between a player and an NPC is a value of
/// [`HumanCharacter`] that the preset fills in and the host can override.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum HumanCharacterKind {
    Player,
    #[default]
    Npc,
}

/// How the derived motion of an actor follows the intent of the game. The presets fill the
/// values; set a field to override one.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanMotionSettings {
    /// The time constant in seconds with which the derived velocity follows the intent. After
    /// this time it covers about 63 percent of a step of the intent. A value of zero or less
    /// follows the intent at once.
    pub response: f32,
    /// How long the intent must stay off the ground, in seconds, before the actor counts as
    /// airborne. A shorter hop leaves the actor grounded.
    pub airborne_after: f32,
}

impl HumanMotionSettings {
    /// A player answers fast, so the body does not lag behind the input.
    pub const PLAYER: Self = Self {
        response: 0.08,
        airborne_after: 0.1,
    };
    /// An NPC changes its motion more slowly.
    pub const NPC: Self = Self {
        response: 0.25,
        airborne_after: 0.1,
    };
}

/// Opts a human root in to the game layer of [`HumanGamePlugin`](crate::HumanGamePlugin).
/// Only roots with this component get game systems.
///
/// Spawn it with a preset on the root that has the [`HumanRequest`](crate::HumanRequest).
/// It brings a [`HumanMotion`], a [`HumanMotionState`] and a [`HumanClock`] with their defaults.
/// Write your own `HumanMotion` every frame. Spawn [`HumanClock::manual`] with it to step the actor
/// yourself. The character keeps playing the clip of its recipe
/// through [`HumanAnimation`](crate::HumanAnimation) until the clips of its
/// [`HumanMotionSet`](crate::HumanMotionSet) are ready; the game layer then drives it.
///
/// The component belongs to the game: a rebuild of the human never touches it.
#[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(HumanMotion, HumanMotionState, HumanClock)]
pub struct HumanCharacter {
    /// A label for the host. The library reads no behaviour from it.
    pub kind: HumanCharacterKind,
    /// How the derived motion follows the intent.
    pub motion: HumanMotionSettings,
}

impl HumanCharacter {
    /// The preset of a character that a person controls.
    pub fn player() -> Self {
        Self {
            kind: HumanCharacterKind::Player,
            motion: HumanMotionSettings::PLAYER,
        }
    }

    /// The preset of a character that the game controls.
    pub fn npc() -> Self {
        Self {
            kind: HumanCharacterKind::Npc,
            motion: HumanMotionSettings::NPC,
        }
    }

    /// Replaces the motion settings of the preset.
    pub fn with_motion(mut self, motion: HumanMotionSettings) -> Self {
        self.motion = motion;
        self
    }
}

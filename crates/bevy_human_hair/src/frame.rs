//! The input of the motion of one actor. The adapter of the host fills it each frame; the
//! state of the motion stays with the actor.
use human_core::{Mat4, Vec3};

/// The pose, the clock and the wind of one actor for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct HairFrame {
    /// The skin matrix of each joint of the fitted rig, in skin order: it takes a point of
    /// the rest body to its place in the pose, in the space of the root.
    pub joints: Vec<Mat4>,
    /// The world transform of the root. It has one scale for all axes.
    pub root: Mat4,
    /// The seconds since the previous frame. Zero in a pause.
    pub delta: f32,
    /// The velocity of the air in meters per second, in world space.
    pub wind: Vec3,
    /// Another value than in the previous frame starts the hair again from the skinned
    /// pose: after a seek, a teleport or a change of the clip.
    pub start: u64,
}

impl Default for HairFrame {
    fn default() -> Self {
        Self {
            joints: Vec::new(),
            root: Mat4::IDENTITY,
            delta: 0.0,
            wind: Vec3::ZERO,
            start: 0,
        }
    }
}

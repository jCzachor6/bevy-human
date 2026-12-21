//! The input of one step of the motion of one actor. The adapter of the host fills it
//! each frame; the motion state stays with the actor.
use human_core::{Mat4, Vec3};

/// A shape of the body or of a garment that the hair cannot enter, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HairContact {
    Sphere { center: Vec3, radius: f32 },
    Capsule { start: Vec3, end: Vec3, radius: f32 },
}

/// The pose, clock, wind and contacts of one actor for one step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HairFrame {
    /// The world transform of each joint of the fitted rig, in skin order.
    pub joints: Vec<Mat4>,
    /// Seconds since the previous step. Zero for a pause.
    pub delta: f32,
    /// The velocity of the air in meters per second, in world space.
    pub wind: Vec3,
    pub contacts: Vec<HairContact>,
}

//! The movement intent of the game and the state that the plugin derives from it.
use super::{
    character::{HumanCharacter, HumanMotionSettings},
    clock::HumanClock,
};
use bevy::prelude::*;

/// The planar speed in m/s below which the course of a motion is not defined. The derived
/// state keeps its last course under this speed.
pub const COURSE_MIN_SPEED: f32 = 0.2;

/// Where the actor faces.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HumanFacing {
    /// The facing of the root: its `Transform` rotation turns +Z, the forward of the human.
    #[default]
    Root,
    /// A direction in world space. Only its planar part counts. A direction without one
    /// faces like [`HumanFacing::Root`].
    Direction(Vec3),
}

/// The movement intent of the game, on the root of the actor. The game writes it every frame,
/// in `Update` or earlier, with the movement that its own controller made.
///
/// The plugin only reads it. For a root with a [`HumanCharacter`] it derives the
/// [`HumanMotionState`]. The game still moves the root and owns collision.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanMotion {
    /// The velocity of the actor in world space, in m/s, with +Y up. The motion over the ground
    /// is `x` and `z`; `y` is the vertical speed.
    pub velocity: Vec3,
    /// Whether the actor stands on the ground.
    pub grounded: bool,
    /// Where the actor faces.
    pub facing: HumanFacing,
}

impl Default for HumanMotion {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            grounded: true,
            facing: HumanFacing::Root,
        }
    }
}

impl HumanMotion {
    /// The planar forward of the actor, as a unit vector in world space.
    pub fn forward(&self, rotation: Quat) -> Vec3 {
        if let HumanFacing::Direction(direction) = self.facing {
            let planar = Vec3::new(direction.x, 0.0, direction.z);
            if planar.length_squared() > 1e-8 {
                return planar.normalize();
            }
        }
        let forward = rotation * Vec3::Z;
        let planar = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
        if planar == Vec3::ZERO {
            Vec3::Z
        } else {
            planar
        }
    }
}

/// The motion that the plugin derives from [`HumanMotion`] and the root transform, in the
/// frame of the actor. Only the plugin writes it, for a root with a [`HumanCharacter`], once per
/// tick of its [`HumanClock`].
/// A [`HumanMotionSet`](crate::HumanMotionSet) maps it to the clips, see
/// [`HumanLocomotion`](crate::HumanLocomotion).
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanMotionState {
    /// The planar velocity in world space in m/s, smoothed by
    /// [`HumanMotionSettings::response`]. Its `y` is zero.
    pub velocity: Vec3,
    /// The planar speed in m/s: the length of the smoothed velocity.
    pub speed: f32,
    /// The way the feet carry the body, in degrees to the left of the facing, in `-180..=180`.
    /// Zero walks forward, 90 goes to the left, -90 to the right and 180 backwards. It keeps
    /// its last value while the speed is below [`COURSE_MIN_SPEED`].
    pub course: f32,
    /// The vertical speed of the intent in m/s. It is not smoothed.
    pub vertical_speed: f32,
    /// False once the intent has been off the ground for
    /// [`HumanMotionSettings::airborne_after`] seconds.
    pub grounded: bool,
    /// How long the intent has been off the ground without a break, in seconds.
    pub airtime: f32,
    /// True for the tick in which `grounded` turned false. It keeps its value in a frame without
    /// a tick, see [`HumanClock::advanced`].
    pub just_left_ground: bool,
    /// True for the tick in which `grounded` turned true.
    pub just_landed: bool,
}

impl Default for HumanMotionState {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            speed: 0.0,
            course: 0.0,
            vertical_speed: 0.0,
            grounded: true,
            airtime: 0.0,
            just_left_ground: false,
            just_landed: false,
        }
    }
}

impl HumanMotionState {
    /// Moves the state by `dt` seconds towards `motion`. `forward` is the planar forward of
    /// the actor, see [`HumanMotion::forward`].
    pub fn advance(
        &mut self,
        motion: &HumanMotion,
        forward: Vec3,
        settings: &HumanMotionSettings,
        dt: f32,
    ) {
        let target = Vec3::new(motion.velocity.x, 0.0, motion.velocity.z);
        self.velocity = follow(self.velocity, target, settings.response, dt);
        self.speed = self.velocity.length();
        if let Some(course) = course_of(self.velocity, forward) {
            self.course = course;
        }
        self.vertical_speed = motion.velocity.y;

        self.airtime = if motion.grounded {
            0.0
        } else {
            self.airtime + dt.max(0.0)
        };
        let grounded = self.airtime < settings.airborne_after;
        self.just_left_ground = self.grounded && !grounded;
        self.just_landed = !self.grounded && grounded;
        self.grounded = grounded;
    }
}

/// Moves `current` towards `target` with a time constant of `response` seconds. A time
/// constant of zero or less returns `target`; a step of zero returns `current`.
pub(crate) fn follow(current: Vec3, target: Vec3, response: f32, dt: f32) -> Vec3 {
    if response <= 0.0 {
        return target;
    }
    let share = 1.0 - (-dt.max(0.0) / response).exp();
    current + (target - current) * share
}

/// The course of `velocity` in degrees to the left of `forward`, or `None` while the planar
/// speed is below [`COURSE_MIN_SPEED`] or `forward` has no planar part. A human faces +Z, so
/// its left is +X.
pub(crate) fn course_of(velocity: Vec3, forward: Vec3) -> Option<f32> {
    let planar = Vec3::new(velocity.x, 0.0, velocity.z);
    let ahead = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
    if planar.length() < COURSE_MIN_SPEED || ahead == Vec3::ZERO {
        return None;
    }
    let left = Vec3::Y.cross(ahead);
    Some(planar.dot(left).atan2(planar.dot(ahead)).to_degrees())
}

/// Moves the derived state of each actor whose clock advanced, by the step of its clock.
pub(super) fn update_motion_state(
    mut actors: Query<(
        &HumanCharacter,
        &HumanMotion,
        &Transform,
        &HumanClock,
        &mut HumanMotionState,
    )>,
) {
    for (character, motion, transform, clock, mut state) in &mut actors {
        if !clock.advanced() {
            continue;
        }
        let forward = motion.forward(transform.rotation);
        state.advance(motion, forward, &character.motion, clock.delta_secs());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    const INSTANT: HumanMotionSettings = HumanMotionSettings {
        response: 0.0,
        airborne_after: 0.0,
    };

    fn moving(velocity: Vec3) -> HumanMotion {
        HumanMotion {
            velocity,
            ..HumanMotion::default()
        }
    }

    fn settled(velocity: Vec3, forward: Vec3) -> HumanMotionState {
        let mut state = HumanMotionState::default();
        state.advance(&moving(velocity), forward, &INSTANT, DT);
        state
    }

    #[test]
    fn speed_is_the_planar_length() {
        let state = settled(Vec3::new(3.0, 5.0, 4.0), Vec3::Z);
        assert!((state.speed - 5.0).abs() < 1e-5);
        assert_eq!(state.velocity.y, 0.0);
        assert_eq!(state.vertical_speed, 5.0);
    }

    #[test]
    fn course_is_degrees_to_the_left() {
        let course = |velocity| settled(velocity, Vec3::Z).course;
        assert!(course(Vec3::new(0.0, 0.0, 2.0)).abs() < 1e-4);
        assert!((course(Vec3::new(2.0, 0.0, 0.0)) - 90.0).abs() < 1e-4);
        assert!((course(Vec3::new(-2.0, 0.0, 0.0)) + 90.0).abs() < 1e-4);
        assert!((course(Vec3::new(0.0, 0.0, -2.0)).abs() - 180.0).abs() < 1e-4);
        assert!((course(Vec3::new(2.0, 0.0, 2.0)) - 45.0).abs() < 1e-4);
    }

    #[test]
    fn course_follows_the_facing() {
        // Facing +X, the left is -Z.
        let state = settled(Vec3::new(0.0, 0.0, -2.0), Vec3::X);
        assert!((state.course - 90.0).abs() < 1e-4);
        let state = settled(Vec3::new(2.0, 0.0, 0.0), Vec3::X);
        assert!(state.course.abs() < 1e-4);
    }

    #[test]
    fn course_stays_while_the_actor_hardly_moves() {
        let mut state = settled(Vec3::new(2.0, 0.0, 0.0), Vec3::Z);
        state.advance(&moving(Vec3::ZERO), Vec3::Z, &INSTANT, DT);
        assert_eq!(state.speed, 0.0);
        assert!((state.course - 90.0).abs() < 1e-4);
        assert!(course_of(Vec3::new(0.1, 0.0, 0.0), Vec3::Z).is_none());
        assert!(course_of(Vec3::X, Vec3::Y).is_none());
    }

    #[test]
    fn velocity_follows_with_the_time_constant() {
        let settings = HumanMotionSettings {
            response: 0.5,
            airborne_after: 0.0,
        };
        let mut state = HumanMotionState::default();
        let intent = moving(Vec3::new(0.0, 0.0, 4.0));
        // After one time constant the state has covered 1 - 1/e of the step.
        state.advance(&intent, Vec3::Z, &settings, 0.5);
        let expected = 4.0 * (1.0 - (-1.0f32).exp());
        assert!((state.speed - expected).abs() < 1e-4);
        // Two steps of half the time give the same result as one whole step.
        let mut split = HumanMotionState::default();
        split.advance(&intent, Vec3::Z, &settings, 0.25);
        split.advance(&intent, Vec3::Z, &settings, 0.25);
        assert!((split.speed - state.speed).abs() < 1e-4);
        // It never passes the target.
        for _ in 0..600 {
            state.advance(&intent, Vec3::Z, &settings, DT);
            assert!(state.speed <= 4.0 + 1e-5);
        }
        assert!((state.speed - 4.0).abs() < 1e-3);
    }

    #[test]
    fn a_zero_time_constant_follows_at_once_and_a_zero_step_does_not_move() {
        let target = Vec3::new(1.0, 0.0, 2.0);
        assert_eq!(follow(Vec3::ZERO, target, 0.0, 0.0), target);
        assert_eq!(follow(Vec3::ZERO, target, -1.0, DT), target);
        assert_eq!(follow(Vec3::ONE, target, 0.3, 0.0), Vec3::ONE);
    }

    #[test]
    fn a_shorter_time_constant_responds_faster() {
        let intent = moving(Vec3::new(0.0, 0.0, 4.0));
        let mut fast = HumanMotionState::default();
        let mut slow = HumanMotionState::default();
        for _ in 0..10 {
            fast.advance(&intent, Vec3::Z, &HumanMotionSettings::PLAYER, DT);
            slow.advance(&intent, Vec3::Z, &HumanMotionSettings::NPC, DT);
        }
        assert!(fast.speed > slow.speed && slow.speed > 0.0);
    }

    #[test]
    fn leaving_and_reaching_the_ground_are_one_update_events() {
        let settings = HumanMotionSettings {
            response: 0.0,
            airborne_after: 0.1,
        };
        let mut state = HumanMotionState::default();
        let air = HumanMotion {
            grounded: false,
            velocity: Vec3::new(0.0, 4.0, 0.0),
            ..HumanMotion::default()
        };
        let ground = HumanMotion::default();
        let mut left = 0;
        let mut landed = 0;
        // A hop of 0.05 s stays grounded.
        for _ in 0..3 {
            state.advance(&air, Vec3::Z, &settings, DT);
            assert!(state.grounded && !state.just_left_ground);
        }
        state.advance(&ground, Vec3::Z, &settings, DT);
        assert!(state.grounded && !state.just_landed && state.airtime == 0.0);
        // A jump of 0.5 s.
        for _ in 0..30 {
            state.advance(&air, Vec3::Z, &settings, DT);
            left += usize::from(state.just_left_ground);
            landed += usize::from(state.just_landed);
        }
        assert_eq!((left, landed), (1, 0));
        assert!(!state.grounded);
        assert!((state.airtime - 0.5).abs() < 1e-4);
        assert_eq!(state.vertical_speed, 4.0);
        state.advance(&ground, Vec3::Z, &settings, DT);
        assert!(state.grounded && state.just_landed && !state.just_left_ground);
        state.advance(&ground, Vec3::Z, &settings, DT);
        assert!(!state.just_landed);
        assert_eq!(state.airtime, 0.0);
    }

    #[test]
    fn forward_comes_from_the_root_or_from_the_direction() {
        let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let mut motion = HumanMotion::default();
        assert!((motion.forward(Quat::IDENTITY) - Vec3::Z).length() < 1e-5);
        assert!((motion.forward(turned) - Vec3::X).length() < 1e-5);
        motion.facing = HumanFacing::Direction(Vec3::new(0.0, 3.0, -2.0));
        assert!((motion.forward(turned) + Vec3::Z).length() < 1e-5);
        motion.facing = HumanFacing::Direction(Vec3::Y);
        assert!((motion.forward(turned) - Vec3::X).length() < 1e-5);
    }

    #[test]
    fn presets_differ_only_in_their_settings() {
        let player = HumanCharacter::player();
        let npc = HumanCharacter::npc();
        assert!(player.motion.response < npc.motion.response);
        assert_ne!(player.kind, npc.kind);
        let overridden = HumanCharacter::npc().with_motion(HumanMotionSettings::PLAYER);
        assert_eq!(overridden.motion, player.motion);
    }
}

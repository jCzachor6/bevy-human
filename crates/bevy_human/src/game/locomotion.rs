//! The mapping from the derived motion to a locomotion role. The mapping is a pure state
//! machine: it knows the speeds of the gaits and the length of the jump and the land, and
//! nothing about clips, entities or the world.
use super::{
    clock::HumanClock,
    motion::{COURSE_MIN_SPEED, HumanMotionState},
    prepare::HumanMotionClips,
    set::LocomotionRole,
};
use bevy::prelude::*;

/// The speed in m/s of a walk, when the walk clip has no measured speed.
pub const DEFAULT_WALK_SPEED: f32 = 1.4;
/// The speed in m/s of a run, when the run clip has no measured speed.
pub const DEFAULT_RUN_SPEED: f32 = 3.6;
/// The speed in m/s of a sprint, when the sprint clip has no measured speed.
pub const DEFAULT_SPRINT_SPEED: f32 = 5.6;

/// The leaving speed in m/s above which leaving the ground is a jump. A slower or downward
/// leave, a step off a ledge, is a fall.
pub const JUMP_MIN_SPEED: f32 = 0.5;
/// The time in seconds after a landing that a land clip is kept at least, even if the actor
/// moves on at once.
pub const LAND_MOVING_MIN: f32 = 0.12;

/// The share of the walk speed under which the actor stands: it starts to walk above
/// `STOP_RATIO + STOP_BAND` and stops below `STOP_RATIO - STOP_BAND`.
const STOP_RATIO: f32 = 0.25;
const STOP_BAND: f32 = 0.1;
/// The share of the distance between two gaits that the speed must go over the middle to
/// change from one gait to the other.
const GAIT_BAND: f32 = 0.1;
/// The course in degrees that ends the forward sector and the sector of the sides. The back
/// begins at `180 - FRONT_ANGLE`.
const FRONT_ANGLE: f32 = 60.0;
/// How far the course goes over a limit before the sector changes, in degrees.
const SECTOR_BAND: f32 = 15.0;

/// The speeds of the gaits in m/s that decide when the actor walks, runs and sprints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gaits {
    pub walk: f32,
    pub run: f32,
    /// `None` when the actor has no sprint, so a run is the fastest gait.
    pub sprint: Option<f32>,
}

impl Default for Gaits {
    fn default() -> Self {
        Self::new(None, None, None)
    }
}

impl Gaits {
    /// The gaits from measured speeds. A missing speed takes its default. The speeds are made
    /// to grow from the walk to the run to the sprint, so the thresholds stay in order even
    /// when a clip is measured badly. A sprint speed of `None` means there is no sprint.
    pub fn new(walk: Option<f32>, run: Option<f32>, sprint: Option<f32>) -> Self {
        let valid = |speed: Option<f32>| speed.filter(|speed| speed.is_finite() && *speed > 0.05);
        let walk = valid(walk).unwrap_or(DEFAULT_WALK_SPEED);
        let run = valid(run).unwrap_or(DEFAULT_RUN_SPEED).max(walk * 1.25);
        let sprint = sprint.map(|sprint| valid(Some(sprint)).unwrap_or(DEFAULT_SPRINT_SPEED));
        let sprint = sprint.map(|sprint| sprint.max(run * 1.15));
        Self { walk, run, sprint }
    }

    /// The speeds at which the gait changes, from idle to walk, to run and to sprint. Each is
    /// the middle of the gaits that it separates, with the band around it.
    fn limits(&self) -> [(f32, f32); 3] {
        let stop = (self.walk * STOP_RATIO, self.walk * STOP_BAND);
        let walk_run = (
            (self.walk + self.run) * 0.5,
            (self.run - self.walk) * GAIT_BAND,
        );
        let run_sprint = match self.sprint {
            Some(sprint) => ((self.run + sprint) * 0.5, (sprint - self.run) * GAIT_BAND),
            None => (f32::INFINITY, 0.0),
        };
        [stop, walk_run, run_sprint]
    }
}

/// How long the one-shot roles play, in seconds. A role without a clip has the duration 0, so
/// the machine skips it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OneShots {
    pub jump: f32,
    pub land: f32,
}

/// The inputs of one step of the machine. [`HumanMotionState`] gives all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocomotionInput {
    /// The planar speed in m/s.
    pub speed: f32,
    /// The course in degrees to the left of the facing.
    pub course: f32,
    /// Whether the actor counts as on the ground.
    pub grounded: bool,
    /// The vertical speed of the intent in m/s.
    pub vertical_speed: f32,
}

impl From<&HumanMotionState> for LocomotionInput {
    /// The machine follows the level of `grounded`, not the one-frame flags, so a state that the
    /// system does not see for a frame changes nothing: leaving the ground gives a jump when
    /// the vertical speed is up and a fall otherwise, and reaching it gives the land.
    fn from(state: &HumanMotionState) -> Self {
        Self {
            speed: state.speed,
            course: state.course,
            grounded: state.grounded,
            vertical_speed: state.vertical_speed,
        }
    }
}

/// Where the course points, with the band that keeps it from changing at the limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Sector {
    Front,
    Side,
    Back,
}

impl Sector {
    /// The sector of a course in degrees, from the previous one. It changes only when the
    /// course is over the limit and the band.
    fn of(self, course: f32) -> Self {
        let angle = course.abs();
        let side_back = 180.0 - FRONT_ANGLE;
        let mut sector = self;
        loop {
            let next = match sector {
                Self::Front if angle > FRONT_ANGLE + SECTOR_BAND => Self::Side,
                Self::Side if angle > side_back + SECTOR_BAND => Self::Back,
                Self::Side if angle < FRONT_ANGLE - SECTOR_BAND => Self::Front,
                Self::Back if angle < side_back - SECTOR_BAND => Self::Side,
                _ => return sector,
            };
            sector = next;
        }
    }
}

/// The state machine from movement to [`LocomotionRole`]. It remembers the gait, the sector
/// and the time in the role, which gives the hysteresis. It is plain data.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LocomotionMachine {
    role: LocomotionRole,
    /// 0 stands, 1 walks, 2 runs, 3 sprints.
    level: u8,
    sector: Sector,
    /// Whether the last course was to the left of the facing.
    left: bool,
    elapsed: f32,
}

impl Default for LocomotionMachine {
    fn default() -> Self {
        Self {
            role: LocomotionRole::Idle,
            level: 0,
            sector: Sector::Front,
            left: true,
            elapsed: 0.0,
        }
    }
}

impl LocomotionMachine {
    pub(super) fn valid(&self) -> bool {
        self.level <= 3 && self.elapsed >= 0.
    }

    /// The role that the last step chose.
    pub fn role(&self) -> LocomotionRole {
        self.role
    }

    /// The time in seconds that the machine has been in the role.
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    /// Moves the machine by `dt` seconds and returns the role.
    ///
    /// On the ground it picks idle, walk, run or sprint from the speed, and strafe or back
    /// from the course. Each change needs the speed or the course to pass the limit and a
    /// band, so a value on the limit does not flicker. In the air it jumps when the actor left
    /// upwards (the jump plays for `shots.jump`, then the actor falls) and falls otherwise.
    /// Reaching the ground gives the land for `shots.land`. The land ends early when the
    /// actor has moved on for [`LAND_MOVING_MIN`].
    pub fn step(
        &mut self,
        input: LocomotionInput,
        gaits: &Gaits,
        shots: &OneShots,
        dt: f32,
    ) -> LocomotionRole {
        let previous = self.role;
        self.track_ground(&input, gaits);
        let role = if input.grounded {
            self.on_ground(previous, shots)
        } else {
            self.in_air(previous, &input, shots)
        };
        self.elapsed = if role == previous {
            self.elapsed + dt.max(0.0)
        } else {
            0.0
        };
        self.role = role;
        // A one-shot of no length is over as it starts.
        if role == LocomotionRole::Jump && shots.jump <= 0.0 {
            self.role = LocomotionRole::Fall;
        }
        self.role
    }

    /// Follows the speed and the course. It runs in the air as well, where the values keep
    /// the machine ready for the landing.
    fn track_ground(&mut self, input: &LocomotionInput, gaits: &Gaits) {
        let limits = gaits.limits();
        let speed = input.speed.max(0.0);
        let mut level = usize::from(self.level);
        while level < limits.len() && speed > limits[level].0 + limits[level].1 {
            level += 1;
        }
        while level > 0 && speed < limits[level - 1].0 - limits[level - 1].1 {
            level -= 1;
        }
        self.level = level as u8;
        if speed >= COURSE_MIN_SPEED && input.course.is_finite() {
            self.sector = self.sector.of(input.course);
            self.left = input.course >= 0.0;
        }
    }

    fn on_ground(&self, previous: LocomotionRole, shots: &OneShots) -> LocomotionRole {
        match previous {
            LocomotionRole::Jump | LocomotionRole::Fall if shots.land > 0.0 => {
                return LocomotionRole::Land;
            }
            LocomotionRole::Land => {
                let moving = self.level > 0 && self.elapsed >= LAND_MOVING_MIN;
                if self.elapsed < shots.land && !moving {
                    return LocomotionRole::Land;
                }
            }
            _ => {}
        }
        self.ground_role()
    }

    fn in_air(
        &self,
        previous: LocomotionRole,
        input: &LocomotionInput,
        shots: &OneShots,
    ) -> LocomotionRole {
        match previous {
            LocomotionRole::Jump if self.elapsed < shots.jump => LocomotionRole::Jump,
            LocomotionRole::Jump | LocomotionRole::Fall => LocomotionRole::Fall,
            _ if input.vertical_speed > JUMP_MIN_SPEED => LocomotionRole::Jump,
            _ => LocomotionRole::Fall,
        }
    }

    /// The role of the actor on the ground from the gait and the sector.
    fn ground_role(&self) -> LocomotionRole {
        if self.level == 0 {
            return LocomotionRole::Idle;
        }
        match self.sector {
            Sector::Front => match self.level {
                1 => LocomotionRole::Walk,
                2 => LocomotionRole::Run,
                _ => LocomotionRole::Sprint,
            },
            Sector::Back => LocomotionRole::Back,
            Sector::Side => {
                if self.left {
                    LocomotionRole::StrafeLeft
                } else {
                    LocomotionRole::StrafeRight
                }
            }
        }
    }
}

/// The locomotion of an actor with a [`HumanMotionSet`](crate::HumanMotionSet): what the movement
/// asks for and what plays. The plugin writes it and the host reads it. It runs once the
/// clips of the set are ready, once per tick of the [`HumanClock`] of the actor.
#[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanLocomotion {
    /// The role that the movement asks for.
    pub wanted: LocomotionRole,
    /// The role whose clip leads the pose. It is the wanted role when the set has its clip, and
    /// a role of its fallback chain otherwise. It is `None` while no clip of the set is ready.
    /// On the ground the pose blends the gaits around the speed and the ways around the course,
    /// see [`HumanMotionPlayback`](crate::HumanMotionPlayback); in the air and on landing it is
    /// the clip of this role.
    pub playing: Option<LocomotionRole>,
    /// The time in seconds of the clock of the actor that it has wanted the role.
    pub elapsed: f32,
    pub(crate) machine: LocomotionMachine,
}

impl Default for HumanLocomotion {
    fn default() -> Self {
        Self {
            wanted: LocomotionRole::Idle,
            playing: None,
            elapsed: 0.0,
            machine: LocomotionMachine::default(),
        }
    }
}

/// Maps the state of each actor with ready clips to a role and to the role that plays, once per
/// tick of its clock.
pub(super) fn update_locomotion(
    mut actors: Query<(
        &HumanMotionState,
        &HumanMotionClips,
        &HumanClock,
        &mut HumanLocomotion,
    )>,
) {
    for (state, clips, clock, mut locomotion) in &mut actors {
        if !clock.advanced() {
            continue;
        }
        let wanted = locomotion.machine.step(
            LocomotionInput::from(state),
            &clips.gaits(),
            &clips.shots(),
            clock.delta_secs(),
        );
        locomotion.wanted = wanted;
        locomotion.elapsed = locomotion.machine.elapsed();
        // An actor that has no clip for the role plays one of its fallback; one without any
        // ready clip keeps what it had.
        locomotion.playing = clips.resolve(wanted).or(locomotion.playing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LocomotionRole::*;

    const DT: f32 = 1.0 / 60.0;

    fn gaits() -> Gaits {
        // The boundaries are 0.35 (stop), 2.0 (walk to run) and 4.0 (run to sprint).
        Gaits::new(Some(1.4), Some(2.6), Some(5.4))
    }

    const SHOTS: OneShots = OneShots {
        jump: 0.3,
        land: 0.4,
    };

    fn ground(speed: f32, course: f32) -> LocomotionInput {
        LocomotionInput {
            speed,
            course,
            grounded: true,
            vertical_speed: 0.0,
        }
    }

    fn air(vertical_speed: f32) -> LocomotionInput {
        LocomotionInput {
            speed: 0.0,
            course: 0.0,
            grounded: false,
            vertical_speed,
        }
    }

    /// Steps `count` frames with one input and returns the roles that appeared, in order.
    fn run(
        machine: &mut LocomotionMachine,
        input: LocomotionInput,
        count: usize,
    ) -> Vec<LocomotionRole> {
        let mut roles: Vec<LocomotionRole> = Vec::new();
        for _ in 0..count {
            let role = machine.step(input, &gaits(), &SHOTS, DT);
            if roles.last() != Some(&role) {
                roles.push(role);
            }
        }
        roles
    }

    fn settled(speed: f32, course: f32) -> LocomotionRole {
        let mut machine = LocomotionMachine::default();
        machine.step(ground(speed, course), &gaits(), &SHOTS, DT)
    }

    #[test]
    fn the_gaits_use_their_measured_speeds_or_defaults_in_order() {
        let measured = Gaits::new(Some(1.2), Some(3.0), Some(5.0));
        assert_eq!(
            (measured.walk, measured.run, measured.sprint),
            (1.2, 3.0, Some(5.0))
        );
        let defaults = Gaits::default();
        assert_eq!(defaults.walk, DEFAULT_WALK_SPEED);
        assert_eq!(defaults.run, DEFAULT_RUN_SPEED);
        assert_eq!(defaults.sprint, None);
        // A run that is measured slower than the walk is lifted over it, and so is a sprint.
        let bad = Gaits::new(Some(2.0), Some(1.0), Some(f32::NAN));
        assert!(bad.run > bad.walk && bad.sprint.unwrap() > bad.run);
        assert_eq!(Gaits::new(Some(-1.0), None, None).walk, DEFAULT_WALK_SPEED);
    }

    #[test]
    fn the_speed_chooses_idle_walk_run_and_sprint() {
        assert_eq!(settled(0.0, 0.0), Idle);
        assert_eq!(settled(0.3, 0.0), Idle);
        assert_eq!(settled(1.4, 0.0), Walk);
        assert_eq!(settled(1.9, 0.0), Walk);
        assert_eq!(settled(2.6, 0.0), Run);
        assert_eq!(settled(3.9, 0.0), Run);
        assert_eq!(settled(5.4, 0.0), Sprint);
        // With no sprint clip a run is the fastest gait.
        let mut machine = LocomotionMachine::default();
        let no_sprint = Gaits::new(Some(1.4), Some(2.6), None);
        assert_eq!(machine.step(ground(9.0, 0.0), &no_sprint, &SHOTS, DT), Run);
    }

    #[test]
    fn a_speed_on_a_limit_does_not_flicker() {
        // The walk to run limit is 2.0 with a band of 0.12 around it.
        let mut machine = LocomotionMachine::default();
        run(&mut machine, ground(1.5, 0.0), 1);
        let mut roles = Vec::new();
        for frame in 0..200 {
            // Noise of 0.1 around the limit.
            let speed = 2.0 + if frame % 2 == 0 { 0.1 } else { -0.1 };
            roles.extend(run(&mut machine, ground(speed, 0.0), 1));
        }
        roles.dedup();
        assert_eq!(roles, vec![Walk], "{roles:?}");
        // Over the band it changes once, and it comes back only under the band.
        assert_eq!(run(&mut machine, ground(2.2, 0.0), 3), vec![Run]);
        assert_eq!(run(&mut machine, ground(1.9, 0.0), 3), vec![Run]);
        assert_eq!(run(&mut machine, ground(1.8, 0.0), 3), vec![Walk]);
        // The stop limit, 0.35 with a band of 0.14, has its own band.
        assert_eq!(run(&mut machine, ground(0.4, 0.0), 3), vec![Walk]);
        assert_eq!(run(&mut machine, ground(0.1, 0.0), 3), vec![Idle]);
        assert_eq!(run(&mut machine, ground(0.4, 0.0), 3), vec![Idle]);
        assert_eq!(run(&mut machine, ground(0.6, 0.0), 3), vec![Walk]);
    }

    #[test]
    fn a_fast_change_passes_through_the_gaits_at_once() {
        let mut machine = LocomotionMachine::default();
        assert_eq!(run(&mut machine, ground(6.0, 0.0), 2), vec![Sprint]);
        assert_eq!(run(&mut machine, ground(0.0, 0.0), 2), vec![Idle]);
    }

    #[test]
    fn the_course_chooses_strafe_and_back() {
        assert_eq!(settled(2.0, 0.0), Walk);
        assert_eq!(settled(2.0, 90.0), StrafeLeft);
        assert_eq!(settled(2.0, -90.0), StrafeRight);
        assert_eq!(settled(2.0, 180.0), Back);
        assert_eq!(settled(2.0, -170.0), Back);
        assert_eq!(settled(3.0, 45.0), Run);
        assert_eq!(settled(3.0, -45.0), Run);
        // A strafe needs motion: a standing actor idles whatever its last course was.
        assert_eq!(settled(0.0, 90.0), Idle);
    }

    #[test]
    fn the_course_has_a_band_at_each_limit() {
        // The forward sector ends at 60 degrees plus a band of 15.
        let mut machine = LocomotionMachine::default();
        assert_eq!(run(&mut machine, ground(2.0, 70.0), 2), vec![Walk]);
        assert_eq!(run(&mut machine, ground(2.0, 80.0), 2), vec![StrafeLeft]);
        assert_eq!(run(&mut machine, ground(2.0, 50.0), 2), vec![StrafeLeft]);
        assert_eq!(run(&mut machine, ground(2.0, 40.0), 2), vec![Walk]);
        // The sides end at 120 degrees plus a band.
        assert_eq!(run(&mut machine, ground(2.0, 130.0), 2), vec![StrafeLeft]);
        assert_eq!(run(&mut machine, ground(2.0, 140.0), 2), vec![Back]);
        let mut machine = LocomotionMachine::default();
        run(&mut machine, ground(2.0, -90.0), 2);
        assert_eq!(run(&mut machine, ground(2.0, -130.0), 2), vec![StrafeRight]);
        assert_eq!(run(&mut machine, ground(2.0, -140.0), 2), vec![Back]);
        assert_eq!(run(&mut machine, ground(2.0, -110.0), 2), vec![Back]);
        assert_eq!(run(&mut machine, ground(2.0, -100.0), 2), vec![StrafeRight]);
    }

    #[test]
    fn the_course_is_held_while_the_actor_hardly_moves() {
        // A strafe that slows down keeps its side; a speed under the course limit is ignored.
        let mut machine = LocomotionMachine::default();
        run(&mut machine, ground(2.0, 90.0), 2);
        let slow = LocomotionInput {
            speed: 0.1,
            course: 0.0,
            ..ground(0.0, 0.0)
        };
        assert_eq!(run(&mut machine, slow, 2), vec![Idle]);
        assert_eq!(run(&mut machine, ground(2.0, 90.0), 2), vec![StrafeLeft]);
    }

    #[test]
    fn a_jump_plays_once_then_the_actor_falls_and_lands() {
        let mut machine = LocomotionMachine::default();
        run(&mut machine, ground(3.0, 0.0), 3);
        assert_eq!(machine.role(), Run);
        // The actor leaves upwards: the jump plays for 0.3 s, then the fall.
        let roles = run(&mut machine, air(4.0), 5);
        assert_eq!(roles, vec![Jump]);
        let roles = run(&mut machine, air(2.0), 20);
        assert_eq!(
            roles,
            vec![Jump, Fall],
            "the jump ends after its clip: {roles:?}"
        );
        // Still in the air: it stays a fall for as long as it lasts.
        assert_eq!(run(&mut machine, air(-6.0), 60), vec![Fall]);
        // The landing plays once, 0.4 s, and the ground state follows.
        let still = ground(0.0, 0.0);
        let roles = run(&mut machine, still, 40);
        assert_eq!(roles, vec![Land, Idle], "{roles:?}");
    }

    #[test]
    fn the_whole_sequence_is_jump_fall_land_idle() {
        let mut machine = LocomotionMachine::default();
        let mut roles = run(&mut machine, ground(0.0, 0.0), 2);
        roles.extend(run(&mut machine, air(5.0), 30));
        roles.extend(run(&mut machine, air(-5.0), 30));
        roles.extend(run(&mut machine, ground(0.0, 0.0), 40));
        roles.dedup();
        assert_eq!(roles, vec![Idle, Jump, Fall, Land, Idle]);
    }

    #[test]
    fn leaving_the_ground_without_a_rise_is_a_fall() {
        let mut machine = LocomotionMachine::default();
        run(&mut machine, ground(1.5, 0.0), 2);
        assert_eq!(run(&mut machine, air(0.0), 5), vec![Fall]);
        let mut machine = LocomotionMachine::default();
        assert_eq!(run(&mut machine, air(-3.0), 5), vec![Fall]);
        // A small rise is no jump either.
        let mut machine = LocomotionMachine::default();
        assert_eq!(run(&mut machine, air(JUMP_MIN_SPEED), 5), vec![Fall]);
    }

    #[test]
    fn a_short_jump_lands_at_once() {
        let mut machine = LocomotionMachine::default();
        let mut roles = run(&mut machine, air(4.0), 3);
        roles.extend(run(&mut machine, ground(0.0, 0.0), 40));
        assert_eq!(roles, vec![Jump, Land, Idle]);
    }

    #[test]
    fn a_missing_jump_or_land_is_skipped() {
        let no_jump = OneShots {
            jump: 0.0,
            land: 0.4,
        };
        let mut machine = LocomotionMachine::default();
        let step =
            |machine: &mut LocomotionMachine, input| machine.step(input, &gaits(), &no_jump, DT);
        assert_eq!(step(&mut machine, air(5.0)), Fall);
        assert_eq!(step(&mut machine, ground(0.0, 0.0)), Land);
        let no_land = OneShots {
            jump: 0.3,
            land: 0.0,
        };
        let mut machine = LocomotionMachine::default();
        for _ in 0..3 {
            machine.step(air(5.0), &gaits(), &no_land, DT);
        }
        assert_eq!(machine.role(), Jump);
        assert_eq!(machine.step(ground(0.0, 0.0), &gaits(), &no_land, DT), Idle);
    }

    #[test]
    fn a_land_ends_early_for_an_actor_that_moves_on() {
        let mut machine = LocomotionMachine::default();
        run(&mut machine, air(0.0), 3);
        // A run on landing: the land is kept for the minimum time and then the run follows.
        let roles = run(&mut machine, ground(3.5, 0.0), 40);
        assert_eq!(roles, vec![Land, Run], "{roles:?}");
        let mut machine = LocomotionMachine::default();
        run(&mut machine, air(0.0), 3);
        let mut landed = 0;
        for frame in 0..40 {
            if machine.step(ground(3.5, 0.0), &gaits(), &SHOTS, DT) == Land {
                landed = frame + 1;
            }
        }
        assert!(
            landed as f32 * DT >= LAND_MOVING_MIN && (landed as f32 * DT) < SHOTS.land,
            "{landed}"
        );
    }

    #[test]
    fn a_new_jump_can_start_during_the_land() {
        let mut machine = LocomotionMachine::default();
        run(&mut machine, air(0.0), 3);
        run(&mut machine, ground(0.0, 0.0), 3);
        assert_eq!(machine.role(), Land);
        assert_eq!(run(&mut machine, air(4.0), 2), vec![Jump]);
    }

    #[test]
    fn the_time_in_a_role_counts_from_its_start() {
        let mut machine = LocomotionMachine::default();
        run(&mut machine, ground(3.0, 0.0), 30);
        assert!((machine.elapsed() - 29.0 * DT).abs() < 1e-4);
        run(&mut machine, ground(0.0, 0.0), 1);
        assert_eq!(machine.role(), Idle);
        assert_eq!(machine.elapsed(), 0.0);
    }

    #[test]
    fn the_input_comes_from_the_derived_state() {
        let state = HumanMotionState {
            speed: 2.0,
            course: -40.0,
            vertical_speed: 1.0,
            grounded: false,
            ..HumanMotionState::default()
        };
        let input = LocomotionInput::from(&state);
        assert_eq!(
            input,
            LocomotionInput {
                speed: 2.0,
                course: -40.0,
                grounded: false,
                vertical_speed: 1.0,
            }
        );
    }
}

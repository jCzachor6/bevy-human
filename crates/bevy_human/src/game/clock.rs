//! The simulation clock of an actor. Each game system of a tick reads its step from the clock,
//! not from `Time`, so a host can step its actors at its own rate.
use super::character::HumanCharacter;
use bevy::prelude::*;

/// Who advances a [`HumanClock`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum HumanClockMode {
    /// The plugin adds the delta of `Time` once per frame, in [`HumanGameSet::Clock`](crate::HumanGameSet).
    #[default]
    Frame,
    /// Only the host advances the clock, with [`HumanClock::advance`]. A frame in which the
    /// host gave no time is no tick: the actor keeps its state and its pose.
    Manual,
}

/// The simulation clock of one actor, on its root. Every opted-in root has one: a
/// [`HumanCharacter`] brings a default clock in the [`HumanClockMode::Frame`] mode. Spawn
/// [`HumanClock::manual`] instead to step the actor yourself, for example from `FixedUpdate`.
///
/// A tick is one step of the simulation of the actor: the derived motion, the locomotion role,
/// the shared phase of the gaits and the fades. Each game system of the tick uses
/// [`Self::delta_secs`], never `Time`. In a frame without a tick the simulation of the actor does
/// not change, whatever its intent says; the plugin still shows the pose of the last tick.
///
/// The plugin runs one tick per frame at most. The time that the host gave since the previous
/// frame forms that tick: two calls of [`Self::advance`] in one frame make one tick of their
/// summed length, and [`Self::tick`] counts both. A host that needs each of its steps to be a
/// tick of its own advances the clock once per frame.
///
/// The clock is game state: a rebuild of the human never touches it.
#[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanClock {
    /// Who advances the clock. Change it at any time; time that is already given stays.
    pub mode: HumanClockMode,
    tick: u64,
    time: f64,
    phase: f32,
    #[serde(skip)]
    delta: f32,
    #[serde(skip)]
    advanced: bool,
    #[serde(skip)]
    pending: f64,
    #[serde(skip)]
    pending_steps: u64,
}

impl Default for HumanClock {
    fn default() -> Self {
        Self::new(HumanClockMode::Frame)
    }
}

impl HumanClock {
    /// A clock that starts at zero.
    pub fn new(mode: HumanClockMode) -> Self {
        Self {
            mode,
            tick: 0,
            time: 0.0,
            phase: 0.0,
            delta: 0.0,
            advanced: false,
            pending: 0.0,
            pending_steps: 0,
        }
    }

    /// A clock that only the host advances.
    pub fn manual() -> Self {
        Self::new(HumanClockMode::Manual)
    }

    /// Gives `seconds` of time to the next tick. In the [`HumanClockMode::Frame`] mode the
    /// plugin adds the delta of `Time` as well. Call it before [`HumanGameSet::Clock`](crate::HumanGameSet)
    /// of the frame, for example in `FixedUpdate` or `Update`. A step that is not a positive
    /// number is ignored.
    pub fn advance(&mut self, seconds: f32) {
        if seconds.is_finite() && seconds > 0.0 {
            self.pending += f64::from(seconds);
            self.pending_steps += 1;
        }
    }

    /// The number of steps that the clock has taken: one per frame with time in the
    /// [`HumanClockMode::Frame`] mode, one per [`Self::advance`] in the
    /// [`HumanClockMode::Manual`] mode.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The simulation time of the actor in seconds: the sum of its steps.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// The shared phase of the moving gaits, in `0..1`: the place in the step cycle. The left
    /// foot of each moving clip is down at the phase 0. It runs at the distance that the actor
    /// travels over the blended stride, and it stands while the actor stands.
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// The length of the tick of this frame in seconds, or 0 when the clock did not advance in
    /// this frame.
    pub fn delta_secs(&self) -> f32 {
        self.delta
    }

    /// Whether the clock advanced in this frame. A system of the host that reacts once per tick,
    /// for example to `HumanMotionState::just_landed`, checks it.
    pub fn advanced(&self) -> bool {
        self.advanced
    }

    /// The time given with [`Self::advance`] that the next tick will use, in seconds.
    pub fn pending_secs(&self) -> f64 {
        self.pending
    }

    pub(super) fn settled(&self) -> Self {
        Self {
            tick: self.tick,
            time: self.time,
            phase: self.phase,
            ..Self::new(self.mode)
        }
    }

    /// Starts the tick of this frame: takes the given time, and the delta of `Time` in the
    /// [`HumanClockMode::Frame`] mode. A frame without time is no tick.
    pub(crate) fn begin(&mut self, frame: f32) {
        if self.mode == HumanClockMode::Frame {
            self.advance(frame);
        }
        self.advanced = self.pending > 0.0;
        self.delta = if self.advanced {
            self.pending as f32
        } else {
            0.0
        };
        if self.advanced {
            self.time += self.pending;
            self.tick += self.pending_steps;
        }
        self.pending = 0.0;
        self.pending_steps = 0;
    }

    pub(crate) fn set_phase(&mut self, phase: f32) {
        self.phase = phase;
    }
}

/// Starts the tick of each opted-in actor.
pub(super) fn advance_clocks(
    time: Res<Time>,
    mut clocks: Query<(&mut HumanClock, Has<super::HumanRestoring>), With<HumanCharacter>>,
) {
    let frame = time.delta_secs();
    for (mut clock, loading) in &mut clocks {
        if loading {
            clock.advanced = false;
            clock.delta = 0.;
        } else {
            clock.begin(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_clock_takes_the_delta_of_each_frame() {
        let mut clock = HumanClock::default();
        clock.begin(0.0);
        assert!(!clock.advanced());
        assert_eq!(
            (clock.tick(), clock.time(), clock.delta_secs()),
            (0, 0.0, 0.0)
        );
        clock.begin(0.25);
        clock.begin(0.5);
        assert!(clock.advanced());
        assert_eq!(
            (clock.tick(), clock.time(), clock.delta_secs()),
            (2, 0.75, 0.5)
        );
    }

    #[test]
    fn a_manual_clock_takes_only_the_time_of_the_host() {
        let mut clock = HumanClock::manual();
        clock.begin(1.0);
        assert!(!clock.advanced());
        assert_eq!(clock.time(), 0.0);
        // Two steps in one frame make one tick of their sum; the tick counts both.
        clock.advance(0.25);
        clock.advance(0.125);
        clock.advance(-1.0);
        clock.advance(f32::NAN);
        assert_eq!(clock.pending_secs(), 0.375);
        clock.begin(1.0);
        assert!(clock.advanced());
        assert_eq!(
            (clock.tick(), clock.time(), clock.delta_secs()),
            (2, 0.375, 0.375)
        );
        clock.begin(1.0);
        assert!(!clock.advanced());
        assert_eq!((clock.tick(), clock.delta_secs()), (2, 0.0));
    }
}

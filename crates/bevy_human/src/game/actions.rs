//! The state of the actions of an actor and the events of its animation.
//!
//! [`HumanActions`] is plain game state: the instance that plays, how far it has played, the
//! instance that fades out, the counter of the instances and the cursor of the foot contacts. It
//! holds no clip, so a rebuild of the human never touches it, and the running action takes the
//! clips of the new body by its name once they are ready. The pure step, [`HumanActions::tick`],
//! runs once per tick of the [`HumanClock`] of the actor and returns the events of the tick; the
//! display, [`HumanActions::layer`], reads the state and changes nothing.
use super::{
    action::HumanActionSet,
    action_prepare::{HumanActionClips, ReadyAction},
    character::HumanCharacter,
    clock::HumanClock,
    playback::{HumanGameDriven, HumanMotionPlayback, PhaseMove, in_place, smooth},
};
use bevy::prelude::*;
use human_core::{
    animation::{clip_time, layer_masked},
    locomotion::{CONTACT_MIN_WEIGHT, LEFT_FOOT_PHASE, RIGHT_FOOT_PHASE},
    markers::MarkerCursor,
    rig::LocalTransform,
};
use std::sync::Arc;

/// The cursor of the foot contacts may differ from the phase of the clock by this much, in
/// cycles, before the plugin takes it to be a different clock and follows the phase.
const PHASE_SYNC: f64 = 1e-3;

/// One play of an animation on an actor: the number that [`HumanActions::play`] gives, and that
/// every event of the play carries. The numbers of an actor are unique, start at 1 and grow with
/// each play. The locomotion of the actor, the base layer under the actions, is the instance
/// [`Self::LOCOMOTION`].
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct HumanPlayInstance(pub u64);

impl HumanPlayInstance {
    /// The locomotion of the actor. Its foot contacts carry this instance.
    pub const LOCOMOTION: Self = Self(0);

    /// Whether this is the locomotion and not an action.
    pub const fn is_locomotion(self) -> bool {
        self.0 == 0
    }
}

/// A foot of the actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HumanFoot {
    Left,
    Right,
}

/// Why an action ended without completing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HumanActionCancel {
    /// [`HumanActions::interrupt`] or [`HumanActions::cancel`] ended it.
    Interrupted,
    /// A play of another action ended it.
    Replaced,
    /// The play was refused: the actor has no action of this name, neither in its set nor in its
    /// prepared clips. The action that played before goes on.
    Unknown,
    /// The play was refused: the action is in the set, but it cannot play now. Its clips are not
    /// ready yet, they failed to prepare (see [`HumanActionClips::problems`]) or the actor is not
    /// driven by the game layer. The action that played before goes on.
    NotReady,
    /// The action played, and then it or the pose that it layers on went away: the set no longer
    /// has it, or the actor lost its motion set.
    Removed,
}

/// What happened in the animation of an actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HumanAnimationEventKind {
    /// A foot of the actor came down, with the instance [`HumanPlayInstance::LOCOMOTION`]. The
    /// left foot is down at the phase 0 of the [`HumanClock`] and the right foot at 0.5.
    Contact(HumanFoot),
    /// The action played over a marker of its clip.
    Marker {
        action: Arc<str>,
        /// The name of the marker.
        marker: Arc<str>,
    },
    /// The action played to its end. A looping action never does.
    Completed { action: Arc<str> },
    /// The action ended without completing. The instance sends no event after this one.
    Cancelled {
        action: Arc<str>,
        reason: HumanActionCancel,
    },
}

/// An event of the animation of an actor, delivered once. Read it with a `MessageReader` in a
/// system that runs after [`HumanGameSet::Actions`](crate::HumanGameSet), or in the next frame.
///
/// Every play of an action has exactly one of [`HumanAnimationEventKind::Completed`] and
/// [`HumanAnimationEventKind::Cancelled`], and no marker after it. A tick that merges several
/// host steps gives all of its events the final [`HumanClock::tick`].
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct HumanAnimationEvent {
    /// The root of the actor.
    pub actor: Entity,
    /// The play that the event belongs to.
    pub instance: HumanPlayInstance,
    /// The tick of the clock of the actor in which the event happened.
    pub tick: u64,
    pub kind: HumanAnimationEventKind,
}

/// What the host asked for, in the order in which it asked.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Command {
    Play {
        instance: HumanPlayInstance,
        action: Arc<str>,
    },
    Interrupt,
    Cancel(HumanPlayInstance),
}

/// The action that plays on the actor: its name and how far it has played.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Running {
    instance: HumanPlayInstance,
    action: Arc<str>,
    /// The seconds of the clip that the action has played, before wrapping. It is the cursor of
    /// the markers: every marker before it is delivered and none after.
    time: MarkerCursor,
}

/// An action that was interrupted and goes out. It plays on to show the fade, delivers no
/// marker and ends without an event.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Leaving {
    action: Arc<str>,
    time: f64,
    /// The weight of the layer when it was interrupted.
    from: f32,
    /// The seconds since the interrupt.
    age: f64,
}

/// What [`HumanActions::current`] tells of the action that plays.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanActionPlaying {
    pub instance: HumanPlayInstance,
    pub action: Arc<str>,
    /// The seconds of the clip that it has played. A looping action counts on beyond its
    /// duration.
    pub time: f64,
}

/// The actions of an actor and the state of their events, on the root. A
/// [`HumanActionSet`] or a [`HumanMotionSet`](crate::HumanMotionSet) brings it. The game plays
/// and ends the actions here; the plugin runs them once per tick of the
/// [`HumanClock`] and layers them over the locomotion.
///
/// - [`Self::play`] returns the instance of the play and queues it. The tick that follows starts
///   the action, interrupting the one that plays. A play whose action cannot start is refused
///   in that tick: the instance gets [`HumanAnimationEventKind::Cancelled`] with the reason, and
///   the action that played before goes on. There is no waiting for a clip that is not ready.
/// - [`Self::interrupt`] and [`Self::cancel`] end the action at the start of the next tick, so
///   it delivers no marker from that tick on.
/// - Everything is done in the order in which you asked, and only in a tick: a clock that does
///   not advance leaves the requests queued.
///
/// The state holds the names and the numbers of the plays and no clip. The install never touches
/// it, so a rebuild keeps the running action, its time and its instance.
#[derive(Component, Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanActions {
    /// The instance that the last play got.
    last: u64,
    queue: Vec<Command>,
    current: Option<Running>,
    leaving: Option<Leaving>,
    /// The cycles of the phase that the foot contacts have passed, never wrapped.
    contacts: MarkerCursor,
}

impl HumanActions {
    pub(super) fn valid_for_restore(&self) -> bool {
        let valid_time = |time: f64| time.is_finite() && time >= 0.;
        let valid_instance = |play: HumanPlayInstance| (1..=self.last).contains(&play.0);
        self.last < u64::MAX
            && valid_time(self.contacts.position())
            && self
                .current
                .as_ref()
                .is_none_or(|a| valid_instance(a.instance) && valid_time(a.time.position()))
            && self.leaving.as_ref().is_none_or(|a| {
                valid_time(a.time) && valid_time(a.age) && (0.0..=1.0).contains(&a.from)
            })
            && self.queue.iter().all(|command| match command {
                Command::Play { instance, .. } => valid_instance(*instance),
                _ => true,
            })
    }

    /// Plays the action of this name on the next tick and returns the instance of the play. The
    /// action that plays is interrupted when the new one starts. Use the instance to tell the
    /// events of this play from the others.
    pub fn play(&mut self, action: impl Into<Arc<str>>) -> HumanPlayInstance {
        self.last += 1;
        let instance = HumanPlayInstance(self.last);
        self.queue.push(Command::Play {
            instance,
            action: action.into(),
        });
        instance
    }

    /// Ends the action that plays, at the start of the next tick. Nothing happens when none
    /// plays then.
    pub fn interrupt(&mut self) {
        self.queue.push(Command::Interrupt);
    }

    /// Ends the play with this instance at the start of the next tick, when it is the one that
    /// plays. The plays that are queued before this request count: a play that you queued and
    /// cancel in the same frame starts and ends in the next tick, without a marker.
    pub fn cancel(&mut self, instance: HumanPlayInstance) {
        self.queue.push(Command::Cancel(instance));
    }

    /// The action that plays, as of the last tick.
    pub fn current(&self) -> Option<HumanActionPlaying> {
        self.current.as_ref().map(|running| HumanActionPlaying {
            instance: running.instance,
            action: running.action.clone(),
            time: running.time.position(),
        })
    }

    /// Whether the play with this instance is the one that plays, as of the last tick.
    pub fn is_playing(&self, instance: HumanPlayInstance) -> bool {
        self.current
            .as_ref()
            .is_some_and(|running| running.instance == instance)
    }

    /// The instance of the last play that was asked for, if any.
    pub fn last_instance(&self) -> Option<HumanPlayInstance> {
        (self.last > 0).then_some(HumanPlayInstance(self.last))
    }

    /// The number of requests that wait for the next tick.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// One tick of `dt` seconds: the requests, then the time. It returns the events in the order in
    /// which they happened. `driven` tells whether the game layer writes the pose of the actor,
    /// and `live` is the set of the actor now.
    pub(crate) fn tick(
        &mut self,
        clips: Option<&HumanActionClips>,
        live: Option<&HumanActionSet>,
        driven: bool,
        dt: f64,
    ) -> Vec<(HumanPlayInstance, HumanAnimationEventKind)> {
        let mut events = Vec::new();
        self.run_queue(clips, live, driven, &mut events);
        let ready = |name: &str| clips.filter(|_| driven).and_then(|clips| clips.get(name));
        // The action that plays needs its clip and the pose under it.
        if let Some(running) = self
            .current
            .take_if(|running| ready(&running.action).is_none())
        {
            events.push((
                running.instance,
                HumanAnimationEventKind::Cancelled {
                    action: running.action,
                    reason: HumanActionCancel::Removed,
                },
            ));
        }
        self.advance_leaving(&ready, dt);
        self.advance_current(&ready, dt, &mut events);
        events
    }

    /// Does the requests of the host, in the order in which it asked.
    fn run_queue(
        &mut self,
        clips: Option<&HumanActionClips>,
        live: Option<&HumanActionSet>,
        driven: bool,
        events: &mut Vec<(HumanPlayInstance, HumanAnimationEventKind)>,
    ) {
        let ready = |name: &str| clips.filter(|_| driven).and_then(|clips| clips.get(name));
        for command in std::mem::take(&mut self.queue) {
            match command {
                Command::Play { instance, action } => {
                    if ready(&action).is_none() {
                        let known = live.is_some_and(|set| set.get(&action).is_some())
                            || clips.is_some_and(|clips| clips.set().get(&action).is_some());
                        let reason = if known {
                            HumanActionCancel::NotReady
                        } else {
                            HumanActionCancel::Unknown
                        };
                        events.push((
                            instance,
                            HumanAnimationEventKind::Cancelled { action, reason },
                        ));
                        continue;
                    }
                    self.end_current(HumanActionCancel::Replaced, &ready, events);
                    self.current = Some(Running {
                        instance,
                        action,
                        time: MarkerCursor::at(0.0),
                    });
                }
                Command::Interrupt => {
                    self.end_current(HumanActionCancel::Interrupted, &ready, events);
                }
                Command::Cancel(instance) => {
                    if self.is_playing(instance) {
                        self.end_current(HumanActionCancel::Interrupted, &ready, events);
                    }
                }
            }
        }
    }

    /// Ends the action that plays with a reason. It goes out over its fade, when it has one.
    fn end_current<'a>(
        &mut self,
        reason: HumanActionCancel,
        ready: &impl Fn(&str) -> Option<ReadyAction<'a>>,
        events: &mut Vec<(HumanPlayInstance, HumanAnimationEventKind)>,
    ) {
        let Some(running) = self.current.take() else {
            return;
        };
        self.leaving = ready(&running.action)
            .filter(|ready| ready.action.fade_out_secs() > 0.0)
            .map(|ready| Leaving {
                action: running.action.clone(),
                time: running.time.position(),
                from: weight(&ready, running.time.position()),
                age: 0.0,
            });
        events.push((
            running.instance,
            HumanAnimationEventKind::Cancelled {
                action: running.action,
                reason,
            },
        ));
    }

    /// Plays the action that goes out on, and drops it when it is out.
    fn advance_leaving<'a>(&mut self, ready: &impl Fn(&str) -> Option<ReadyAction<'a>>, dt: f64) {
        let Some(leaving) = &mut self.leaving else {
            return;
        };
        let Some(ready) = ready(&leaving.action) else {
            self.leaving = None;
            return;
        };
        leaving.time += dt * f64::from(ready.action.rate);
        leaving.age += dt;
        if leaving.age >= ready.action.fade_out_secs() {
            self.leaving = None;
        }
    }

    /// Plays the action that plays on by `dt` seconds of the clock, and delivers the markers that
    /// it passes and its completion.
    fn advance_current<'a>(
        &mut self,
        ready: &impl Fn(&str) -> Option<ReadyAction<'a>>,
        dt: f64,
        events: &mut Vec<(HumanPlayInstance, HumanAnimationEventKind)>,
    ) {
        let Some(running) = &mut self.current else {
            return;
        };
        let Some(ready) = ready(&running.action) else {
            return;
        };
        let end = f64::from(ready.clip.duration);
        let target = running.time.position() + dt * f64::from(ready.action.rate);
        // A clip that plays once ends in a closed move, so a marker at its end is delivered
        // before its completion and no later move can deliver it again.
        let (to, period, completes) = match (ready.action.looping, target >= end) {
            (true, _) => (target, Some(end), false),
            (false, true) => (end, None, true),
            (false, false) => (target, None, false),
        };
        let crossed = running
            .time
            .advance_to(to, ready.marker_times, period, completes);
        for crossing in crossed {
            events.push((
                running.instance,
                HumanAnimationEventKind::Marker {
                    action: running.action.clone(),
                    marker: ready.action.markers[crossing.marker].name.clone(),
                },
            ));
        }
        if completes {
            events.push((
                running.instance,
                HumanAnimationEventKind::Completed {
                    action: running.action.clone(),
                },
            ));
            self.current = None;
        }
    }

    /// The feet that come down in a tick in which the phase moved as `moved` says. `moving` is the
    /// weight of the moving clips in the pose, and `phase` is the phase of the clock.
    ///
    /// The cursor passes every crossing, whether the actor moves enough for it to count or not,
    /// so a contact that the weight suppresses is gone and not delivered later. A phase that is
    /// restarted is no crossing, and neither is a cursor that follows a clock that is another
    /// one than before.
    pub(crate) fn contacts(
        &mut self,
        moved: Option<PhaseMove>,
        moving: f32,
        phase: f32,
    ) -> Vec<HumanFoot> {
        let Some(moved) = moved else {
            return Vec::new();
        };
        if moved.reset {
            self.contacts.restart(1.0);
        }
        let feet = [f64::from(LEFT_FOOT_PHASE), f64::from(RIGHT_FOOT_PHASE)];
        let crossed = self.contacts.advance(moved.cycles, &feet, Some(1.0), false);
        let position = self.contacts.position();
        let apart = (position - f64::from(phase)).rem_euclid(1.0);
        if apart.min(1.0 - apart) > PHASE_SYNC {
            let mut target = position.floor() + f64::from(phase);
            if target < position {
                target += 1.0;
            }
            self.contacts.jump_to(target);
            return Vec::new();
        }
        if moving < CONTACT_MIN_WEIGHT {
            return Vec::new();
        }
        crossed
            .into_iter()
            .map(|crossing| {
                if crossing.marker == 0 {
                    HumanFoot::Left
                } else {
                    HumanFoot::Right
                }
            })
            .collect()
    }

    /// Layers the actions over the pose of the locomotion: the one that goes out, then the one
    /// that plays. It changes no state. A pose without an action is left as it is.
    pub(crate) fn layer(&self, pose: &mut [LocalTransform], clips: &HumanActionClips) {
        if let Some(leaving) = &self.leaving
            && let Some(ready) = clips.get(&leaving.action)
        {
            let fade_out = ready.action.fade_out_secs();
            let share = if fade_out > 0.0 {
                (leaving.age / fade_out).clamp(0.0, 1.0) as f32
            } else {
                1.0
            };
            let weight = leaving.from * (1.0 - smooth(share));
            layer_action(pose, &ready, leaving.time, weight);
        }
        if let Some(running) = &self.current
            && let Some(ready) = clips.get(&running.action)
        {
            let time = running.time.position();
            layer_action(pose, &ready, time, weight(&ready, time));
        }
    }
}

/// The weight of the layer of an action `time` seconds of its clip in: it rises over the fade in
/// and, for a clip that plays once, falls over the fade out before its end.
fn weight(ready: &ReadyAction, time: f64) -> f32 {
    let rate = f64::from(ready.action.rate);
    let (fade_in, fade_out) = (ready.action.fade_in_secs(), ready.action.fade_out_secs());
    let rise = if fade_in > 0.0 {
        time / rate / fade_in
    } else {
        1.0
    };
    let fall = if ready.action.looping || fade_out <= 0.0 {
        1.0
    } else {
        (f64::from(ready.clip.duration) - time) / rate / fade_out
    };
    smooth(rise.min(fall).clamp(0.0, 1.0) as f32)
}

/// Layers the pose of an action at a time, with a weight, over a pose.
fn layer_action(pose: &mut [LocalTransform], ready: &ReadyAction, time: f64, weight: f32) {
    if weight <= 0.0 {
        return;
    }
    let time = clip_time(time, ready.clip.duration, ready.action.looping);
    layer_masked(pose, &in_place(ready.clip, time), ready.mask, weight);
}

/// The data of an actor for the events of its actions.
type Acting = (
    Entity,
    &'static HumanClock,
    &'static mut HumanActions,
    Option<&'static HumanActionClips>,
    Option<&'static HumanActionSet>,
    Has<HumanGameDriven>,
);

/// Runs the requests and the time of the actions of each actor whose clock advanced, and sends
/// the events.
pub(super) fn step_actions(
    mut events: MessageWriter<HumanAnimationEvent>,
    mut actors: Query<Acting, With<HumanCharacter>>,
) {
    for (actor, clock, mut actions, clips, set, driven) in &mut actors {
        if !clock.advanced() {
            continue;
        }
        let busy =
            !actions.queue.is_empty() || actions.current.is_some() || actions.leaving.is_some();
        if !busy {
            continue;
        }
        let dt = f64::from(clock.delta_secs());
        for (instance, kind) in actions.tick(clips, set, driven, dt) {
            events.write(HumanAnimationEvent {
                actor,
                instance,
                tick: clock.tick(),
                kind,
            });
        }
    }
}

/// Sends the foot contacts of each driven actor whose clock advanced.
pub(super) fn emit_contacts(
    mut events: MessageWriter<HumanAnimationEvent>,
    mut actors: Query<
        (
            Entity,
            &HumanClock,
            &mut HumanMotionPlayback,
            &mut HumanActions,
        ),
        With<HumanGameDriven>,
    >,
) {
    for (actor, clock, mut playback, mut actions) in &mut actors {
        if !clock.advanced() {
            continue;
        }
        let moved = playback.take_move();
        let feet = actions.contacts(moved, playback.moving_weight(), clock.phase());
        for foot in feet {
            events.write(HumanAnimationEvent {
                actor,
                instance: HumanPlayInstance::LOCOMOTION,
                tick: clock.tick(),
                kind: HumanAnimationEventKind::Contact(foot),
            });
        }
    }
}

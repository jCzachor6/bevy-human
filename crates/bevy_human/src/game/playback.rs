//! The playback of the prepared clips of an actor, in two parts.
//!
//! The simulation step, [`HumanMotionPlayback::step`], runs once per tick of the
//! [`HumanClock`] of the actor. It moves the weights of the gaits and the ways, the shared phase
//! of the moving clips, the times of the other clips and the fades. The display,
//! [`HumanMotionPlayback::pose`], samples the clips at the state of the last step and writes the
//! canonical joints. It never changes the state, so showing a pose twice, or not at all, changes
//! no result of the simulation.
use super::{
    action_prepare::HumanActionClips,
    actions::HumanActions,
    clock::HumanClock,
    locomotion::{DEFAULT_SPRINT_SPEED, HumanLocomotion},
    motion::HumanMotionState,
    prepare::HumanMotionClips,
    set::LocomotionRole,
};
use crate::{HumanHostPose, HumanRootMotion, HumanSkeleton, playback::ArmRoom};
use bevy::prelude::*;
#[cfg(test)]
use human_core::rig::UAL1_JOINT_COUNT;
use human_core::{
    animation::{AdaptedClip, blend_poses, blend_weighted, clip_time},
    locomotion::{
        CourseShares, MIN_WEIGHT, MovingGait, advance_phase, approach_weights, phase_rate,
        phase_time, speed_weights,
    },
    rig::LocalTransform,
};
use std::sync::Arc;

const ROLES: usize = LocomotionRole::ALL.len();

/// The time in seconds of a change of the pose. On the ground the weights of the clips move by
/// at most one whole weight in this time, so a sudden change of the speed or of the course
/// still blends. A change to a jump, a fall or a land, back to the ground, the takeover from the
/// recipe clip and a set with other clips fade from the pose that was shown, in this time.
pub const CROSSFADE_SECONDS: f32 = 0.15;

/// Marks a root whose canonical joints the game layer writes. The low-level
/// `HumanPlaybackSet::Animation` system skips such a root: its `HumanAnimation` does not
/// advance and does not write the joints, so that each joint has one writer.
///
/// The plugin inserts it when the root has a [`HumanCharacter`](crate::HumanCharacter), a
/// [`HumanMotionSet`](crate::HumanMotionSet) and at least one ready clip in its
/// [`HumanMotionClips`], and removes it when one of them goes away or no clip is ready. The root keeps
/// playing its recipe clip until then. The face layer is not affected: it writes the
/// supplementary joints only.
///
/// The host can take the pose over without removing this marker: with
/// [`HumanHostPose`](crate::HumanHostPose) on the root, the game layer runs on and writes no
/// joint, and it fades back in when the host gives the pose back.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HumanGameDriven;

/// What the pose of an actor shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Source {
    /// The blend of the gaits around the speed and the ways around the course.
    Ground,
    /// The clip of a role in the air or on landing: jump, fall or land.
    Clip(LocomotionRole),
}

impl Source {
    fn of(role: LocomotionRole) -> Self {
        if on_ground(role) {
            Self::Ground
        } else {
            Self::Clip(role)
        }
    }
}

/// Whether the role is part of the ground blend.
fn on_ground(role: LocomotionRole) -> bool {
    role == LocomotionRole::Idle || role.moving()
}

/// The motion of the actor over the ground in one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GroundMotion {
    /// The planar speed in m/s.
    pub speed: f32,
    /// The course in degrees to the left of the facing.
    pub course: f32,
}

/// How the phase of the moving clips moved in the last tick. The plugin reads it for the foot
/// contacts: the crossing of a contact is a move of the phase and not a change of its value, since
/// a phase that wraps once and one that wraps twice end at the same value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PhaseMove {
    /// The cycles that the phase ran in the tick, not wrapped.
    pub cycles: f64,
    /// Whether the phase started again before it ran: it was put back to 0, which crosses nothing.
    pub reset: bool,
}

/// A pose that the pose leaves over [`CROSSFADE_SECONDS`].
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Fade {
    pose: Arc<[LocalTransform]>,
    elapsed: f32,
}

/// The locomotion playback of an actor: the state of its clips at the last tick. It is on the
/// root, comes with a [`HumanMotionSet`](crate::HumanMotionSet), and survives a rebuild: the
/// clips of a new generation take over the times. Each actor has its own, so two actors never
/// share a time.
///
/// On the ground the pose blends the clips of idle, walk, run and sprint by the speed, and the
/// clips of the forward gaits, strafe left, strafe right and back by the course. All moving clips
/// play at one phase, the phase of the [`HumanClock`], each moved by its lead
/// ([`HumanMotionClips::lead`]), so their feet are in step at every speed. The phase runs at the
/// distance travelled over the blended stride. The idle has a time of its own that runs while the
/// idle shows. The clips of jump, fall and land play from their start; jump and land hold their
/// last pose.
///
/// The plugin writes it once per tick; the host reads it.
#[derive(Component, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HumanMotionPlayback {
    /// The clip that each role was last bound to.
    #[serde(skip)]
    bound: [Option<Arc<AdaptedClip>>; ROLES],
    current: Option<LocomotionRole>,
    previous: Option<LocomotionRole>,
    source: Option<Source>,
    /// The weight of each role in the ground blend.
    weights: [f32; ROLES],
    /// Whether the weights still move towards those of the speed and the course.
    blending: bool,
    /// The time of the clip of each role at the last tick.
    times: [f32; ROLES],
    /// The phase of the last tick.
    phase: f32,
    /// How the phase moved in the last tick, or `None` when it did not run: in the air, on a land
    /// and in a tick that did not play a clip.
    #[serde(skip)]
    moved: Option<PhaseMove>,
    fade: Option<Fade>,
    /// The pose that the host showed last, which the whole pose, with the actions, leaves after
    /// the host gave the pose back.
    #[serde(skip)]
    returning: Option<Fade>,
    /// Whether the host owned the pose at the last display.
    #[serde(skip)]
    hosted: bool,
}

impl Default for HumanMotionPlayback {
    fn default() -> Self {
        Self {
            bound: std::array::from_fn(|_| None),
            current: None,
            previous: None,
            source: None,
            weights: [0.0; ROLES],
            blending: false,
            times: [0.0; ROLES],
            phase: 0.0,
            moved: None,
            fade: None,
            returning: None,
            hosted: false,
        }
    }
}

impl HumanMotionPlayback {
    /// The role that leads the pose, the one of [`HumanLocomotion::playing`], or `None` before the
    /// first tick.
    pub fn current(&self) -> Option<LocomotionRole> {
        self.current
    }

    /// The role that led the pose before [`Self::current`], while the pose still changes from it:
    /// during a fade, or while the weights of the ground blend still move.
    pub fn leaving(&self) -> Option<LocomotionRole> {
        self.previous
            .filter(|_| self.fade.is_some() || self.blending)
    }

    /// The time in seconds of the clip of a role at the last tick. A moving role has the time of
    /// the shared phase and its lead, idle its own time, and jump, fall and land the time since
    /// they started.
    pub fn time(&self, role: LocomotionRole) -> f32 {
        self.times[role.index()]
    }

    /// The weight of a role in the pose of the last tick, before a fade. On the ground the
    /// weights of idle, the gaits and the ways sum to 1; in the air or on landing the role that
    /// plays has all of it.
    pub fn weight(&self, role: LocomotionRole) -> f32 {
        match self.source {
            Some(Source::Ground) => self.weights[role.index()],
            Some(Source::Clip(playing)) => f32::from(u8::from(playing == role)),
            None => 0.0,
        }
    }

    /// The phase of the moving clips at the last tick, as on the [`HumanClock`].
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Whether the pose fades from an earlier pose: after a change of the clips, or after the
    /// host gave the pose back.
    pub fn fading(&self) -> bool {
        self.fade.is_some() || self.returning.is_some()
    }

    /// Whether the pose fades from the pose of the host, after the host gave it back.
    pub fn returning(&self) -> bool {
        self.returning.is_some()
    }

    /// The weight of the moving clips together in the pose of the last tick, before a fade: 1
    /// while the actor walks or runs, 0 while it stands or is in the air. The foot contacts count
    /// from [`CONTACT_MIN_WEIGHT`](human_core::locomotion::CONTACT_MIN_WEIGHT).
    pub fn moving_weight(&self) -> f32 {
        LocomotionRole::ALL
            .into_iter()
            .filter(|role| role.moving())
            .map(|role| self.weight(role))
            .sum()
    }

    /// Takes how the phase moved in the last tick, so that each move is read once: the foot
    /// contacts of a move are delivered once, and a tick that plays no clip leaves no move behind.
    pub(crate) fn take_move(&mut self) -> Option<PhaseMove> {
        self.moved.take()
    }

    /// Starts a fade from `pose`, the pose that the joints show, and forgets the earlier state.
    /// The next tick starts the clips; until then the pose stays.
    pub(crate) fn take_over(&mut self, pose: Vec<LocalTransform>) {
        *self = Self {
            fade: (!pose.is_empty()).then(|| Fade {
                pose: pose.into(),
                elapsed: 0.0,
            }),
            ..Self::default()
        };
    }

    /// One tick of the simulation: `role` leads the pose, the actor moves over the ground as
    /// `motion` says, and `dt` seconds pass. `phase` is the shared phase of the clock; the step
    /// moves it. The clip of `role` must be ready; otherwise nothing changes.
    ///
    /// This is the one place that changes the clips of the pose. A change between the ground and
    /// a jump, a fall or a land, and a set that replaces a clip that the pose shows, fade from the
    /// pose that was shown at the last tick: during a fade that is the blended pose, so a new
    /// change never starts from an old target. A set that replaces a moving clip that the pose
    /// shows starts the phase again. Between the ground roles the weights move with the speed and
    /// the course, with no fade.
    pub(crate) fn step(
        &mut self,
        phase: &mut f32,
        role: LocomotionRole,
        motion: GroundMotion,
        clips: &HumanMotionClips,
        dt: f32,
    ) {
        if clips.clip(role).is_none() {
            return;
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let source = Source::of(role);
        // A replaced clip matters to the pose only when the pose showed it.
        let replaced = self.replaced(clips);
        let shown = LocomotionRole::ALL.map(|role| replaced[role.index()] && self.shows(role));
        let entering = self.source != Some(source);
        let discrete = entering || shown.iter().any(|shown| *shown);
        if discrete {
            // The pose of the last tick, from the clips that it showed, is where the change starts.
            let shown = self.compose(|role| self.bound[role.index()].as_deref());
            self.fade = shown.map(|pose| Fade {
                pose: pose.into(),
                elapsed: 0.0,
            });
        }
        self.bind(clips);
        let mut reset = false;
        for role in LocomotionRole::ALL {
            if role.moving() && shown[role.index()] {
                *phase = 0.0;
                reset = true;
            } else if !role.moving() && replaced[role.index()] {
                self.times[role.index()] = 0.0;
            }
        }
        if self.current != Some(role) {
            self.previous = self.current;
            self.current = Some(role);
        }
        self.moved = None;
        match source {
            Source::Ground => self.step_ground(phase, motion, clips, dt, discrete, reset),
            Source::Clip(playing) => {
                self.blending = false;
                let index = playing.index();
                let start = if entering { 0.0 } else { self.times[index] };
                if let Some(clip) = clips.clip(playing) {
                    self.times[index] = clip_time(
                        f64::from(start) + f64::from(dt),
                        clip.duration,
                        playing.looping(),
                    );
                }
            }
        }
        self.source = Some(source);
        for fade in [&mut self.fade, &mut self.returning] {
            if let Some(going) = fade {
                going.elapsed += dt;
                if going.elapsed >= CROSSFADE_SECONDS {
                    *fade = None;
                }
            }
        }
        self.phase = *phase;
    }

    /// Follows the ownership of the pose at a display. While the host owns it, nothing fades
    /// from it. When the host gives it back, the whole pose fades from `shown`, the pose that the
    /// joints show then, over [`CROSSFADE_SECONDS`] of the ticks that follow. Nothing else of the
    /// state changes: the phase, the weights, the times and the fades of the clips go on.
    pub(crate) fn follow_host(
        &mut self,
        hosted: bool,
        shown: impl FnOnce() -> Vec<LocalTransform>,
    ) {
        if hosted {
            self.hosted = true;
            self.returning = None;
        } else if self.hosted {
            self.hosted = false;
            let pose = shown();
            self.returning = (!pose.is_empty()).then(|| Fade {
                pose: pose.into(),
                elapsed: 0.0,
            });
        }
    }

    /// Fades the whole pose, with the actions layered over it, from the pose of the host when the
    /// host gave the pose back. It changes nothing.
    pub(crate) fn finish(&self, pose: Vec<LocalTransform>) -> Vec<LocalTransform> {
        match &self.returning {
            Some(fade) if fade.pose.len() == pose.len() => {
                blend_poses(&fade.pose, &pose, smooth(fade.elapsed / CROSSFADE_SECONDS))
            }
            _ => pose,
        }
    }

    /// The ground part of a tick: the weights, the phase and the times.
    fn step_ground(
        &mut self,
        phase: &mut f32,
        motion: GroundMotion,
        clips: &HumanMotionClips,
        dt: f32,
        snap: bool,
        reset: bool,
    ) {
        let target = ground_weights(clips, motion);
        if snap || self.weights.iter().all(|weight| *weight == 0.0) {
            self.weights = target;
        } else {
            approach_weights(&mut self.weights, &target, dt / CROSSFADE_SECONDS);
        }
        self.blending = self.weights != target;
        let gaits = LocomotionRole::ALL
            .into_iter()
            .filter(|role| role.moving() && self.weights[role.index()] > 0.0)
            .filter_map(|role| {
                clips.clip(role).map(|clip| MovingGait {
                    weight: self.weights[role.index()],
                    speed: gait_speed(clips, role),
                    duration: clip.duration,
                })
            })
            .collect::<Vec<_>>();
        let rate = phase_rate(motion.speed, &gaits);
        *phase = advance_phase(*phase, rate, dt);
        self.moved = Some(PhaseMove {
            cycles: if rate > 0.0 && dt > 0.0 {
                f64::from(rate) * f64::from(dt)
            } else {
                0.0
            },
            reset,
        });
        let idle = LocomotionRole::Idle.index();
        if self.weights[idle] >= MIN_WEIGHT
            && let Some(clip) = clips.clip(LocomotionRole::Idle)
        {
            self.times[idle] = clip_time(
                f64::from(self.times[idle]) + f64::from(dt),
                clip.duration,
                true,
            );
        }
        for role in LocomotionRole::ALL.into_iter().filter(|role| role.moving()) {
            if let Some(clip) = clips.clip(role) {
                self.times[role.index()] = phase_time(*phase, clips.lead(role), clip.duration);
            }
        }
    }

    /// Whether the pose of the last tick showed the clip of a role.
    fn shows(&self, role: LocomotionRole) -> bool {
        match self.source {
            Some(Source::Ground) => self.weights[role.index()] >= MIN_WEIGHT,
            Some(Source::Clip(playing)) => playing == role,
            None => false,
        }
    }

    /// The roles whose clip the prepared clips replace with another clip, or add or remove. A
    /// clip of the same id, adapted again for a new body, is no replacement. Nothing counts before
    /// the first tick.
    fn replaced(&self, clips: &HumanMotionClips) -> [bool; ROLES] {
        if self.current.is_none() {
            return [false; ROLES];
        }
        LocomotionRole::ALL.map(|role| {
            match (self.bound[role.index()].as_ref(), clips.clip(role)) {
                (Some(bound), Some(clip)) => bound.id != clip.id,
                (None, None) => false,
                _ => true,
            }
        })
    }

    pub(super) fn valid_for_restore(&self) -> bool {
        (0.0..1.0).contains(&self.phase)
            && self.times.iter().all(|t| t.is_finite() && *t >= 0.)
            && self.weights.iter().all(|w| w.is_finite())
            && self.fade.as_ref().is_none_or(|fade| {
                fade.elapsed.is_finite()
                    && fade.elapsed >= 0.
                    && fade.pose.iter().all(|joint| joint.is_valid())
            })
    }

    pub(super) fn portable(&self) -> Self {
        Self {
            bound: Default::default(),
            moved: None,
            returning: None,
            hosted: false,
            ..self.clone()
        }
    }

    /// Binds each role to the clip that it has now.
    pub(super) fn bind(&mut self, clips: &HumanMotionClips) {
        for role in LocomotionRole::ALL {
            let index = role.index();
            match (self.bound[index].as_ref(), clips.clip(role)) {
                (Some(bound), Some(clip)) if Arc::ptr_eq(bound, clip) => {}
                (_, clip) => self.bound[index] = clip.cloned(),
            }
        }
    }

    /// The pose of the last tick, for the canonical joints: the display step. It samples the
    /// clips that the prepared clips have now when they are those of the last tick, adapted for
    /// the current body, and the clips of the last tick otherwise. It changes nothing. It is
    /// `None` before the first tick and the first takeover.
    pub(crate) fn pose(&self, clips: &HumanMotionClips) -> Option<Vec<LocalTransform>> {
        self.compose(|role| {
            let bound = self.bound[role.index()].as_deref()?;
            match clips.clip(role) {
                Some(clip) if clip.id == bound.id => Some(clip.as_ref()),
                _ => Some(bound),
            }
        })
    }

    /// The pose of the state with the clips that `clip_of` gives.
    fn compose<'c>(
        &self,
        clip_of: impl Fn(LocomotionRole) -> Option<&'c AdaptedClip>,
    ) -> Option<Vec<LocalTransform>> {
        let live = match self.source {
            None => None,
            Some(Source::Clip(role)) => {
                clip_of(role).map(|clip| in_place(clip, self.times[role.index()]))
            }
            Some(Source::Ground) => {
                let parts = LocomotionRole::ALL
                    .into_iter()
                    .filter(|role| self.weights[role.index()] >= MIN_WEIGHT)
                    .filter_map(|role| {
                        let clip = clip_of(role)?;
                        Some((
                            in_place(clip, self.times[role.index()]),
                            self.weights[role.index()],
                        ))
                    })
                    .collect::<Vec<_>>();
                let parts = parts
                    .iter()
                    .map(|(pose, weight)| (pose.as_slice(), *weight))
                    .collect::<Vec<_>>();
                Some(blend_weighted(&parts)).filter(|pose| !pose.is_empty())
            }
        };
        match (&self.fade, live) {
            (Some(fade), Some(live)) => Some(blend_poses(
                &fade.pose,
                &live,
                smooth(fade.elapsed / CROSSFADE_SECONDS),
            )),
            (Some(fade), None) => Some(fade.pose.to_vec()),
            (None, live) => live,
        }
    }

    /// Plays `role` for `dt` seconds as if the actor moved at the speed and on the course of that
    /// role, and returns the pose: one tick and its display.
    #[cfg(test)]
    pub(crate) fn play(
        &mut self,
        role: LocomotionRole,
        clips: &HumanMotionClips,
        dt: f32,
    ) -> Option<Vec<LocalTransform>> {
        clips.clip(role)?;
        let course = match role {
            LocomotionRole::StrafeLeft => 90.0,
            LocomotionRole::StrafeRight => -90.0,
            LocomotionRole::Back => 180.0,
            _ => 0.0,
        };
        let speed = if role.moving() {
            gait_speed(clips, role)
        } else {
            0.0
        };
        let mut phase = self.phase;
        self.step(&mut phase, role, GroundMotion { speed, course }, clips, dt);
        self.pose(clips)
    }
}

/// The speed in m/s at which the clip of a moving role carries the actor: the measured speed of
/// the gait, or its default. A way without a measured speed has the speed of the run.
fn gait_speed(clips: &HumanMotionClips, role: LocomotionRole) -> f32 {
    let gaits = clips.gaits();
    match role {
        LocomotionRole::Walk => gaits.walk,
        LocomotionRole::Run => gaits.run,
        LocomotionRole::Sprint => gaits
            .sprint
            .or(clips.speed(role))
            .unwrap_or(DEFAULT_SPRINT_SPEED),
        _ => clips
            .speed(role)
            .filter(|speed| speed.is_finite() && *speed > 0.05)
            .unwrap_or(gaits.run),
    }
}

/// The weight of each role in the ground blend at a speed and a course.
///
/// The speed shares idle and the forward gaits that have a clip (walk, run, sprint). The course
/// shares the part that moves among the forward gaits, strafe left, back and strafe right. A way
/// without a clip goes forward; without a forward gait, the ways that have a clip share it.
fn ground_weights(clips: &HumanMotionClips, motion: GroundMotion) -> [f32; ROLES] {
    use LocomotionRole::{Back, Idle, Run, Sprint, StrafeLeft, StrafeRight, Walk};
    let mut weights = [0.0; ROLES];
    let forward = [Walk, Run, Sprint]
        .into_iter()
        .filter(|role| clips.is_ready(*role))
        .collect::<Vec<_>>();
    let ways = [StrafeLeft, Back, StrafeRight]
        .into_iter()
        .filter(|role| clips.is_ready(*role))
        .collect::<Vec<_>>();
    let idle = clips.is_ready(Idle);
    // The speed at which the actor moves with a whole stride when it has no forward gait.
    let slowest_way = ways
        .iter()
        .map(|role| gait_speed(clips, *role))
        .reduce(f32::min);
    let mut speeds = Vec::with_capacity(4);
    if idle {
        speeds.push(0.0);
    }
    match slowest_way {
        Some(speed) if forward.is_empty() => speeds.push(speed),
        None if forward.is_empty() => {
            weights[Idle.index()] = f32::from(u8::from(idle));
            return weights;
        }
        _ => speeds.extend(forward.iter().map(|role| gait_speed(clips, *role))),
    }
    let by_speed = speed_weights(&speeds, motion.speed);
    let (standing, gaits) = if idle {
        (by_speed[0], &by_speed[1..])
    } else {
        (0.0, &by_speed[..])
    };
    weights[Idle.index()] = standing;
    let moving = 1.0 - standing;

    let course = CourseShares::of(motion.course);
    let mut ahead = course.forward;
    let mut shares = [
        (StrafeLeft, course.left),
        (Back, course.back),
        (StrafeRight, course.right),
    ];
    for (role, share) in &mut shares {
        if !clips.is_ready(*role) {
            ahead += *share;
            *share = 0.0;
        }
    }
    if forward.is_empty() {
        let total: f32 = shares.iter().map(|(_, share)| *share).sum();
        for (role, share) in &mut shares {
            if !clips.is_ready(*role) {
                continue;
            }
            *share += if total > 0.0 {
                ahead * *share / total
            } else {
                ahead / ways.len() as f32
            };
        }
        ahead = 0.0;
    }
    for (role, weight) in forward.iter().zip(gaits) {
        weights[role.index()] = ahead * weight;
    }
    for (role, share) in shares {
        weights[role.index()] += share * moving;
    }
    weights
}

/// The pose of a clip at a time, with the root kept over its place at the start of the clip:
/// the game moves the actor, so a display clip never does.
pub(super) fn in_place(clip: &AdaptedClip, time: f32) -> Vec<LocalTransform> {
    let mut local = clip.sample(time).local;
    let start = clip.root_at(0.0).translation;
    if let Some(root) = local.first_mut() {
        root.translation.x = start.x;
        root.translation.z = start.z;
    }
    local
}

/// A smooth step from 0 to 1, flat at both ends.
pub(super) fn smooth(share: f32) -> f32 {
    let share = if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        1.0
    };
    share * share * (3.0 - 2.0 * share)
}

/// The data of a driven actor for its simulation step.
type Stepping = (
    &'static HumanLocomotion,
    &'static HumanMotionState,
    &'static HumanMotionClips,
    &'static HumanSkeleton,
    &'static mut HumanClock,
    &'static mut HumanMotionPlayback,
    Ref<'static, HumanGameDriven>,
    Option<&'static mut ArmRoom>,
);

/// The simulation step of each driven actor whose clock advanced. An actor that the game layer
/// has just taken over fades from the pose that its joints show, the pose of its recipe clip.
pub(super) fn step_motion(mut actors: Query<Stepping>, transforms: Query<&Transform>) {
    for (locomotion, state, clips, skeleton, mut clock, mut playback, driven, room) in &mut actors {
        if driven.is_added() {
            playback.take_over(shown_pose(skeleton, &transforms));
            if let Some(mut room) = room {
                room.start_again();
            }
        }
        if !clock.advanced() {
            continue;
        }
        let Some(role) = locomotion.playing else {
            continue;
        };
        let mut phase = clock.phase();
        let motion = GroundMotion {
            speed: state.speed,
            course: state.course,
        };
        playback.step(&mut phase, role, motion, clips, clock.delta_secs());
        if phase != clock.phase() {
            clock.set_phase(phase);
        }
    }
}

/// The local transforms that the canonical joints show, or nothing when one is missing.
fn shown_pose(skeleton: &HumanSkeleton, transforms: &Query<&Transform>) -> Vec<LocalTransform> {
    if skeleton.joints.len() < skeleton.canonical_joints {
        return Vec::new();
    }
    skeleton.joints[..skeleton.canonical_joints]
        .iter()
        .map(|joint| {
            transforms.get(*joint).ok().map(|transform| LocalTransform {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
            })
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Follows the ownership of the pose of each driven actor before its display: an actor that the
/// host gives back fades from the pose that its joints show, the last pose of the host. It runs
/// in every frame, whether the clock advanced or not.
pub(super) fn follow_host(
    mut actors: Query<
        (&HumanSkeleton, &mut HumanMotionPlayback, Has<HumanHostPose>),
        With<HumanGameDriven>,
    >,
    transforms: Query<&Transform>,
) {
    for (skeleton, mut playback, hosted) in &mut actors {
        if playback.hosted != hosted {
            playback.follow_host(hosted, || shown_pose(skeleton, &transforms));
        }
    }
}

/// The data that the display needs of a driven actor.
type Shown = (
    Entity,
    &'static HumanMotionClips,
    &'static HumanSkeleton,
    &'static HumanMotionPlayback,
    Option<&'static mut HumanRootMotion>,
    Option<&'static HumanActions>,
    Option<&'static HumanActionClips>,
    Has<HumanHostPose>,
);

/// The display step: writes the canonical joints of each driven actor from the state of its last
/// tick, in every frame, and an identity [`HumanRootMotion`]. The joints are the only ones that
/// `update_animations` would write; it skips these actors. The actions of the actor are layered
/// over the pose of its locomotion, with their masks, before the joints are written.
///
/// The display clips are in place and the game moves the actor, so the root motion has no offset
/// and no step: the plugin adds no movement of its own.
///
/// An actor whose pose the host owns ([`HumanHostPose`]) gets the root motion and no joint. After
/// the host gave the pose back, the whole pose fades from the last pose of the host.
///
/// Every joint is written in every frame in which it differs, so a correction that the host
/// applies in a later set starts from the pose of the game layer again in each frame.
pub(super) fn show_motion(
    mut actors: Query<Shown, With<HumanGameDriven>>,
    #[cfg(feature = "render")] mut displays: Query<&mut crate::lod::pose::Display>,
    mut transforms: Query<&mut Transform>,
) {
    for (_entity, clips, skeleton, playback, root_motion, actions, action_clips, hosted) in
        &mut actors
    {
        if let Some(mut root_motion) = root_motion
            && (!root_motion.delta.is_identity() || !root_motion.step.is_identity())
        {
            *root_motion = HumanRootMotion::default();
        }
        if hosted {
            continue;
        }
        let sample = || {
            let mut pose = playback.pose(clips)?;
            if let (Some(actions), Some(action_clips)) = (actions, action_clips) {
                actions.layer(&mut pose, action_clips);
            }
            Some(playback.finish(pose))
        };
        #[cfg(feature = "render")]
        let pose = if let Ok(mut display) = displays.get_mut(_entity) {
            let next = if display.sample {
                sample().unwrap_or_default()
            } else {
                Vec::new()
            };
            Some(display.pose(next))
        } else {
            sample()
        };
        #[cfg(not(feature = "render"))]
        let pose = sample();
        let Some(pose) = pose else {
            continue;
        };
        let count = pose
            .len()
            .min(skeleton.joints.len())
            .min(skeleton.canonical_joints);
        for index in 0..count {
            if let Ok(mut transform) = transforms.get_mut(skeleton.joints[index]) {
                transform.set_if_neq(Transform::from_matrix(pose[index].matrix()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::set::HumanMotionSet;
    use human_core::{AssetId, ContentDigest, Vec3, animation::ClipVariant};

    /// A clip of `duration` seconds in which the joint 1 is at `x` at the start and at
    /// `x + duration` at the end, so the pose shows the time of the cursor.
    fn clip(name: &str, duration: f32, x: f32) -> Arc<AdaptedClip> {
        let samples = [0.0, duration]
            .map(|time| {
                let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
                local[1].translation = Vec3::new(x + time, 0.0, 0.0);
                local
            })
            .to_vec();
        Arc::new(AdaptedClip {
            id: AssetId::new(format!("test.core/animations/in_place/{name}")).unwrap(),
            source_name: name.into(),
            variant: ClipVariant::InPlace,
            source_digest: ContentDigest::of(name.as_bytes()),
            rig_signature: ContentDigest::of(b"rig"),
            adapter_version: 1,
            duration,
            times: vec![0.0, duration],
            samples,
            rest_root: LocalTransform::default(),
            holds: Vec::new(),
        })
    }

    fn clips(entries: &[(LocomotionRole, Arc<AdaptedClip>)]) -> HumanMotionClips {
        let mut ready: [Option<Arc<AdaptedClip>>; ROLES] = std::array::from_fn(|_| None);
        for (role, clip) in entries {
            ready[role.index()] = Some(Arc::clone(clip));
        }
        HumanMotionClips::from_parts(1, HumanMotionSet::new(), ready, [None; ROLES], Vec::new())
    }

    fn x(pose: &[LocalTransform]) -> f32 {
        pose[1].translation.x
    }

    #[test]
    fn two_playbacks_keep_their_own_times() {
        let set = clips(&[
            (LocomotionRole::Idle, clip("Idle", 2.0, 0.0)),
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
        ]);
        let mut a = HumanMotionPlayback::default();
        let mut b = HumanMotionPlayback::default();
        a.play(LocomotionRole::Walk, &set, 0.25).unwrap();
        b.play(LocomotionRole::Idle, &set, 0.5).unwrap();
        a.play(LocomotionRole::Walk, &set, 0.25).unwrap();
        assert!((a.time(LocomotionRole::Walk) - 0.5).abs() < 1e-5);
        assert!((b.time(LocomotionRole::Idle) - 0.5).abs() < 1e-5);
        assert_eq!(a.time(LocomotionRole::Idle), 0.0);
        assert_eq!(b.time(LocomotionRole::Walk), 0.0);
        assert_eq!(a.current(), Some(LocomotionRole::Walk));
        assert_eq!(b.current(), Some(LocomotionRole::Idle));
    }

    #[test]
    fn a_switch_keeps_the_phase_of_a_loop_and_crossfades() {
        let set = clips(&[
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::Run, clip("Run", 0.5, 200.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        playback.play(LocomotionRole::Walk, &set, 0.5).unwrap();
        assert!(playback.leaving().is_none());
        // Half way through the walk, the run starts half way through its own clip.
        let first = playback.play(LocomotionRole::Run, &set, 0.0).unwrap();
        assert_eq!(playback.leaving(), Some(LocomotionRole::Walk));
        assert!((playback.time(LocomotionRole::Run) - 0.25).abs() < 1e-5);
        // The first pose of the crossfade is the old pose.
        assert!((x(&first) - 100.5).abs() < 1e-4, "{}", x(&first));
        // A part of the way through, the pose is between the two clips; at the end of it
        // only the new clip is left.
        let middle = playback
            .play(LocomotionRole::Run, &set, CROSSFADE_SECONDS * 0.5)
            .unwrap();
        assert!(x(&middle) > 100.0 && x(&middle) < 201.0);
        assert!(playback.leaving().is_some());
        let end = playback
            .play(LocomotionRole::Run, &set, CROSSFADE_SECONDS)
            .unwrap();
        assert!(playback.leaving().is_none());
        assert!((x(&end) - (200.0 + playback.time(LocomotionRole::Run))).abs() < 1e-4);
    }

    #[test]
    fn a_one_shot_starts_at_its_beginning_and_holds_its_last_pose() {
        let set = clips(&[
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::Jump, clip("Jump", 0.4, 300.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        playback.play(LocomotionRole::Walk, &set, 0.7).unwrap();
        playback.play(LocomotionRole::Jump, &set, 0.0).unwrap();
        assert_eq!(playback.time(LocomotionRole::Jump), 0.0);
        for _ in 0..10 {
            playback.play(LocomotionRole::Jump, &set, 0.1).unwrap();
        }
        // It stays at its end instead of wrapping.
        assert!((playback.time(LocomotionRole::Jump) - 0.4).abs() < 1e-5);
        // A second jump starts again.
        playback.play(LocomotionRole::Walk, &set, 0.1).unwrap();
        playback.play(LocomotionRole::Jump, &set, 0.0).unwrap();
        assert_eq!(playback.time(LocomotionRole::Jump), 0.0);
    }

    #[test]
    fn a_role_without_a_clip_plays_nothing_and_changes_nothing() {
        let set = clips(&[(LocomotionRole::Walk, clip("Walk", 1.0, 100.0))]);
        let mut playback = HumanMotionPlayback::default();
        assert!(playback.play(LocomotionRole::Run, &set, 0.1).is_none());
        assert_eq!(playback.current(), None);
    }

    #[test]
    fn clips_for_a_new_generation_keep_the_time() {
        let walk = clip("Walk", 1.0, 100.0);
        let mut playback = HumanMotionPlayback::default();
        let first = clips(&[(LocomotionRole::Walk, Arc::clone(&walk))]);
        playback.play(LocomotionRole::Walk, &first, 0.3).unwrap();
        // The same clip adapted again for a new body: a new `Arc`, the same id.
        let again = Arc::new(AdaptedClip {
            rig_signature: ContentDigest::of(b"other rig"),
            ..(*walk).clone()
        });
        let second = clips(&[(LocomotionRole::Walk, again)]);
        playback.play(LocomotionRole::Walk, &second, 0.1).unwrap();
        assert!((playback.time(LocomotionRole::Walk) - 0.4).abs() < 1e-5);
        // Another clip in the role starts at its beginning.
        let other = clips(&[(LocomotionRole::Walk, clip("Other", 1.0, 0.0))]);
        playback.play(LocomotionRole::Walk, &other, 0.1).unwrap();
        assert!((playback.time(LocomotionRole::Walk) - 0.1).abs() < 1e-5);
    }

    #[test]
    fn the_prepared_clips_resolve_absent_roles_along_the_chains() {
        let idle = clip("Idle", 1.0, 0.0);
        let walk = clip("Walk", 1.0, 0.0);
        let jump = clip("Jump", 1.0, 0.0);
        let set = clips(&[
            (LocomotionRole::Idle, idle),
            (LocomotionRole::Walk, walk),
            (LocomotionRole::Jump, jump),
        ]);
        use LocomotionRole::*;
        assert_eq!(set.resolve(Run), Some(Walk));
        assert_eq!(set.resolve(Sprint), Some(Walk));
        assert_eq!(set.resolve(StrafeLeft), Some(Walk));
        assert_eq!(set.resolve(Back), Some(Walk));
        assert_eq!(set.resolve(Fall), Some(Jump));
        assert_eq!(set.resolve(Land), Some(Idle));
        assert_eq!(set.resolve(Idle), Some(Idle));
        assert_eq!(set.missing().count(), 7);
        // Without an idle, a standing actor takes the walk; without a walk too, the first
        // ready role in order.
        let no_idle = clips(&[(Walk, clip("Walk", 1.0, 0.0))]);
        assert_eq!(no_idle.resolve(Idle), Some(Walk));
        let only_land = clips(&[(Land, clip("Land", 1.0, 0.0))]);
        assert_eq!(only_land.resolve(Run), Some(Land));
        let none = clips(&[]);
        assert_eq!(none.resolve(Idle), None);
        assert!(!none.any_ready());
    }

    /// A looping clip of `duration` seconds that steps: the left foot comes down at `contact` of
    /// the cycle and stands for 40 percent of it, and the right foot does the same half a cycle
    /// later. The joint 1 shows the time, like `clip`.
    fn stepping(name: &str, duration: f32, x: f32, contact: f32) -> Arc<AdaptedClip> {
        let index = |name: &str| {
            human_core::rig::UAL1_JOINT_NAMES
                .iter()
                .position(|candidate| *candidate == name)
                .unwrap()
        };
        let (left, right) = (index("foot_l"), index("foot_r"));
        let count = 120;
        let times: Vec<f32> = (0..=count)
            .map(|step| duration * step as f32 / count as f32)
            .collect();
        let height = |phase: f32| {
            let into = phase.rem_euclid(1.0);
            let swing = ((into - 0.4) / 0.6).max(0.0);
            0.05 + 0.1 * (swing / 0.2).min((1.0 - swing) / 0.1).min(1.0)
        };
        let samples = times
            .iter()
            .map(|time| {
                let phase = time / duration;
                let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
                local[1].translation = Vec3::new(x + time, 0.0, 0.0);
                local[left].translation.y = height(phase - contact);
                local[right].translation.y = height(phase - contact - 0.5);
                local
            })
            .collect();
        Arc::new(AdaptedClip {
            times,
            samples,
            ..(*clip(name, duration, x)).clone()
        })
    }

    /// The clips with measured speeds for the walk, the run and the strafes.
    fn measured(entries: &[(LocomotionRole, Arc<AdaptedClip>)]) -> HumanMotionClips {
        let mut ready: [Option<Arc<AdaptedClip>>; ROLES] = std::array::from_fn(|_| None);
        for (role, clip) in entries {
            ready[role.index()] = Some(Arc::clone(clip));
        }
        let mut speeds = [None; ROLES];
        speeds[LocomotionRole::Walk.index()] = Some(1.0);
        speeds[LocomotionRole::Run.index()] = Some(3.0);
        speeds[LocomotionRole::StrafeLeft.index()] = Some(3.0);
        HumanMotionClips::from_parts(1, HumanMotionSet::new(), ready, speeds, Vec::new())
    }

    fn ground(speed: f32, course: f32) -> GroundMotion {
        GroundMotion { speed, course }
    }

    fn same(a: &[LocalTransform], b: &[LocalTransform]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                (a.translation - b.translation).length() < 1e-5
                    && a.rotation.dot(b.rotation).abs() > 1.0 - 1e-6
            })
    }

    #[test]
    fn the_speed_blends_the_gaits_around_it_on_one_phase() {
        let set = measured(&[
            (LocomotionRole::Idle, clip("Idle", 2.0, 0.0)),
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::Run, clip("Run", 0.5, 200.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        let mut phase = 0.0;
        // Half way between the walk at 1 m/s and the run at 3 m/s.
        playback.step(
            &mut phase,
            LocomotionRole::Walk,
            ground(2.0, 0.0),
            &set,
            0.1,
        );
        assert!((playback.weight(LocomotionRole::Walk) - 0.5).abs() < 1e-6);
        assert!((playback.weight(LocomotionRole::Run) - 0.5).abs() < 1e-6);
        assert_eq!(playback.weight(LocomotionRole::Idle), 0.0);
        // The stride is 0.5 * 1 m + 0.5 * 1.5 m, so the phase runs at 1.6 cycles per second,
        // and both clips show it.
        assert!((phase - 0.16).abs() < 1e-5, "{phase}");
        assert_eq!(playback.phase(), phase);
        assert!((playback.time(LocomotionRole::Walk) - 0.16).abs() < 1e-5);
        assert!((playback.time(LocomotionRole::Run) - 0.08).abs() < 1e-5);
        let pose = playback.pose(&set).unwrap();
        assert!(
            (x(&pose) - (100.16 + 200.08) / 2.0).abs() < 1e-3,
            "{}",
            x(&pose)
        );
        // A sudden stop: the weights move towards the idle by at most one whole weight in the
        // crossfade time, and the idle starts its own time.
        playback.step(
            &mut phase,
            LocomotionRole::Idle,
            ground(0.0, 0.0),
            &set,
            CROSSFADE_SECONDS * 0.5,
        );
        assert_eq!(playback.leaving(), Some(LocomotionRole::Walk));
        assert!((playback.weight(LocomotionRole::Idle) - 0.5).abs() < 1e-5);
        assert!(playback.time(LocomotionRole::Idle) > 0.0);
        playback.step(
            &mut phase,
            LocomotionRole::Idle,
            ground(0.0, 0.0),
            &set,
            CROSSFADE_SECONDS,
        );
        assert_eq!(playback.weight(LocomotionRole::Idle), 1.0);
        assert!(playback.leaving().is_none());
        // Between the two gaits a slower speed moves the weights at once when the change is small.
        playback.step(
            &mut phase,
            LocomotionRole::Walk,
            ground(0.9, 0.0),
            &set,
            CROSSFADE_SECONDS,
        );
        assert!((playback.weight(LocomotionRole::Walk) - 0.9).abs() < 1e-5);
    }

    #[test]
    fn a_strafe_plays_slower_at_a_walking_speed() {
        let set = measured(&[
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::StrafeLeft, clip("Left", 0.8, 300.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        let mut phase = 0.0;
        // At 1 m/s to the left the strafe, measured at 3 m/s, has all the weight and plays at a
        // third of its pace.
        playback.step(
            &mut phase,
            LocomotionRole::StrafeLeft,
            ground(1.0, 90.0),
            &set,
            0.6,
        );
        assert_eq!(playback.weight(LocomotionRole::StrafeLeft), 1.0);
        assert!((playback.time(LocomotionRole::StrafeLeft) - 0.2).abs() < 1e-5);
        // At its own speed it plays at its own pace.
        playback.step(
            &mut phase,
            LocomotionRole::StrafeLeft,
            ground(3.0, 90.0),
            &set,
            0.2,
        );
        assert!((playback.time(LocomotionRole::StrafeLeft) - 0.4).abs() < 1e-5);
        // Half way to the left, the walk and the strafe share the pose and the phase.
        playback.step(
            &mut phase,
            LocomotionRole::Walk,
            ground(1.0, 45.0),
            &set,
            1.0,
        );
        assert!((playback.weight(LocomotionRole::Walk) - 0.5).abs() < 1e-6);
        assert!((playback.weight(LocomotionRole::StrafeLeft) - 0.5).abs() < 1e-6);
        // A way without a clip goes forward.
        playback.step(
            &mut phase,
            LocomotionRole::Walk,
            ground(1.0, -90.0),
            &set,
            1.0,
        );
        assert_eq!(playback.weight(LocomotionRole::Walk), 1.0);
    }

    #[test]
    fn the_feet_of_all_moving_clips_stay_in_step() {
        let set = measured(&[
            (LocomotionRole::Walk, stepping("Walk", 1.1, 100.0, 0.3)),
            (LocomotionRole::Run, stepping("Run", 0.7, 200.0, 0.75)),
        ]);
        assert!((set.lead(LocomotionRole::Walk) - 0.3).abs() < 0.02);
        assert!((set.lead(LocomotionRole::Run) - 0.75).abs() < 0.02);
        let mut playback = HumanMotionPlayback::default();
        let mut phase = 0.0;
        let mut last = phase;
        for frame in 0..240 {
            // From a walk to a run and back.
            let speed = 1.0 + 2.0 * (1.0 - (frame as f32 / 120.0 - 1.0).abs());
            playback.step(
                &mut phase,
                LocomotionRole::Walk,
                ground(speed, 0.0),
                &set,
                1.0 / 60.0,
            );
            // Each clip is at the phase plus its lead.
            for (role, duration) in [(LocomotionRole::Walk, 1.1), (LocomotionRole::Run, 0.7)] {
                let shown = playback.time(role) / duration - set.lead(role);
                let off = (shown - phase).rem_euclid(1.0);
                assert!(off.min(1.0 - off) < 1e-4, "{frame}: {off}");
            }
            // The phase moves forward a little in each frame.
            let moved = (phase - last).rem_euclid(1.0);
            assert!(moved > 0.0 && moved < 0.05, "{frame}: {moved}");
            last = phase;
        }
    }

    #[test]
    fn a_stop_holds_the_phase_and_plays_the_idle() {
        let set = measured(&[
            (LocomotionRole::Idle, clip("Idle", 2.0, 0.0)),
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        let mut phase = 0.0;
        playback.step(
            &mut phase,
            LocomotionRole::Walk,
            ground(1.0, 0.0),
            &set,
            0.3,
        );
        for _ in 0..10 {
            playback.step(
                &mut phase,
                LocomotionRole::Idle,
                ground(1e-6, 0.0),
                &set,
                0.1,
            );
        }
        let (held, idle) = (phase, playback.time(LocomotionRole::Idle));
        playback.step(
            &mut phase,
            LocomotionRole::Idle,
            ground(1e-6, 0.0),
            &set,
            0.1,
        );
        assert_eq!(phase, held);
        assert_eq!(playback.time(LocomotionRole::Walk), held);
        assert!((playback.time(LocomotionRole::Idle) - idle - 0.1).abs() < 1e-5);
    }

    #[test]
    fn a_change_during_a_fade_starts_from_the_blended_pose() {
        let set = clips(&[
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::Jump, clip("Jump", 0.4, 300.0)),
            (LocomotionRole::Land, clip("Land", 0.5, 500.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        playback.play(LocomotionRole::Walk, &set, 0.5).unwrap();
        let walking = playback.pose(&set).unwrap();
        // The jump fades from the walk: its first pose is the walk.
        let first = playback.play(LocomotionRole::Jump, &set, 0.0).unwrap();
        assert!(same(&first, &walking));
        assert!(playback.fading());
        let blended = playback
            .play(LocomotionRole::Jump, &set, CROSSFADE_SECONDS * 0.4)
            .unwrap();
        assert!(
            x(&blended) > 100.6 && x(&blended) < 300.0,
            "{}",
            x(&blended)
        );
        // The land starts during the fade, from the blended pose and not from the jump alone.
        let landing = playback.play(LocomotionRole::Land, &set, 0.0).unwrap();
        assert!(same(&landing, &blended), "{} {}", x(&landing), x(&blended));
        assert_eq!(playback.leaving(), Some(LocomotionRole::Jump));
        assert_eq!(playback.time(LocomotionRole::Land), 0.0);
        let later = playback
            .play(LocomotionRole::Land, &set, CROSSFADE_SECONDS * 0.5)
            .unwrap();
        assert!(x(&later) > x(&landing) && x(&later) < 500.1);
        let done = playback
            .play(LocomotionRole::Land, &set, CROSSFADE_SECONDS)
            .unwrap();
        assert!(!playback.fading());
        assert!((x(&done) - (500.0 + playback.time(LocomotionRole::Land))).abs() < 1e-4);
    }

    #[test]
    fn the_takeover_fades_from_the_pose_of_the_joints() {
        let set = clips(&[(LocomotionRole::Idle, clip("Idle", 2.0, 0.0))]);
        let mut shown = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
        shown[1].translation.x = 50.0;
        let mut playback = HumanMotionPlayback::default();
        assert!(playback.pose(&set).is_none());
        playback.take_over(shown.clone());
        // Until a tick, and at the start of the first, the pose is the one that the joints show.
        assert!(same(&playback.pose(&set).unwrap(), &shown));
        let first = playback.play(LocomotionRole::Idle, &set, 0.0).unwrap();
        assert!(same(&first, &shown));
        let middle = playback
            .play(LocomotionRole::Idle, &set, CROSSFADE_SECONDS * 0.5)
            .unwrap();
        assert!(x(&middle) > 0.0 && x(&middle) < 50.0);
        let end = playback
            .play(LocomotionRole::Idle, &set, CROSSFADE_SECONDS)
            .unwrap();
        assert!((x(&end) - playback.time(LocomotionRole::Idle)).abs() < 1e-4);
        // A second takeover forgets the old state.
        playback.take_over(shown.clone());
        assert_eq!(playback.current(), None);
        assert!(same(&playback.pose(&set).unwrap(), &shown));
    }

    #[test]
    fn showing_the_pose_changes_nothing() {
        let set = measured(&[
            (LocomotionRole::Idle, clip("Idle", 2.0, 0.0)),
            (LocomotionRole::Walk, stepping("Walk", 1.0, 100.0, 0.2)),
            (LocomotionRole::Run, stepping("Run", 0.6, 200.0, 0.6)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        let mut phase = 0.0;
        for frame in 0..20 {
            playback.step(
                &mut phase,
                LocomotionRole::Walk,
                ground(frame as f32 * 0.1, 0.0),
                &set,
                1.0 / 60.0,
            );
        }
        let state = format!("{playback:?}");
        let first = playback.pose(&set).unwrap();
        let second = playback.pose(&set).unwrap();
        assert_eq!(first, second);
        assert_eq!(format!("{playback:?}"), state);
        assert_eq!(playback.phase(), phase);
    }

    #[test]
    fn a_new_clip_that_the_pose_does_not_show_keeps_the_phase() {
        let walk = clip("Walk", 1.0, 100.0);
        let first = clips(&[
            (LocomotionRole::Walk, Arc::clone(&walk)),
            (LocomotionRole::Run, clip("Run", 0.5, 200.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        playback.play(LocomotionRole::Walk, &first, 0.3).unwrap();
        // Another run clip: the walk alone shows, so nothing restarts and nothing fades.
        let second = clips(&[
            (LocomotionRole::Walk, walk),
            (LocomotionRole::Run, clip("Other_Run", 0.5, 400.0)),
        ]);
        playback.play(LocomotionRole::Walk, &second, 0.1).unwrap();
        assert!((playback.time(LocomotionRole::Walk) - 0.4).abs() < 1e-5);
        assert!(!playback.fading());
    }
}

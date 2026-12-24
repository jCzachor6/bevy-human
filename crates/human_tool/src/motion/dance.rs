//! People who dance: a body that follows a path on the beat.
//!
//! A dancer is a frame that moves along a path, and a body in that frame. The feet land where the
//! body will be a moment later and stay there, the weight goes from foot to foot, and the pelvis
//! follows it. So a choreography only says where the dancer is, when a foot lands and what the arms do.
use super::{
    body::{Arm, Foot, Hand, Mix, Pose, Turn},
    clips::{at_chest, at_hips, ease, hand, hanging, shoulder},
};
use human_core::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// Beats in a minute.
pub const TEMPO: f32 = 110.0;
/// From the ankle to the ball of the foot, from the hips back to the ankles of a human who stands,
/// and from the middle to each foot.
const BALL: f32 = 0.149;
const BACK: f32 = 0.036;
const HALF_TRACK: f32 = 0.085;
/// A leg that carries weight is never longer than this. Its two bones have 0.83 m.
const LEG: f32 = 0.815;

/// The hips lead. The chest, the head, a free arm and its hand follow them by these parts of a beat, from
/// one frame to three at 30 frames per second.
const CHEST: f32 = 0.06;
const HEAD: f32 = 0.12;
const ARM: f32 = 0.12;
const HAND: f32 = 0.18;

/// One dancer in a loop of some beats.
pub(super) struct Dancer {
    pub beats: f32,
    /// How far the hips go over the standing foot, in meters, and how far they tilt there, in degrees.
    pub sway: f32,
    pub tilt: f32,
    /// How long after the beat the body is lowest.
    pub late: f32,
    /// From beat 0 to the last beat, where the loop starts again.
    pub way: Vec<Stop>,
    pub falls: Vec<Fall>,
    /// The keys of the left arm and of the right arm.
    pub arms: [Vec<Key>; 2],
}

/// Where a dancer is at a beat: the place on the floor, and where the body faces.
#[derive(Clone, Copy)]
pub(super) struct Stop {
    pub beat: f32,
    pub values: [f32; 3],
}

/// A foot that lands.
#[derive(Clone, Copy)]
pub(super) struct Fall {
    pub beat: f32,
    pub left: bool,
    /// The foot takes no weight. Its heel is up by some degrees, or its toes when the value is negative.
    pub touch: Option<f32>,
    /// Further out and to the front than under the body.
    pub more: Vec2,
    /// The foot lands under the place where the body is after this many beats, in the middle of the step.
    ahead: f32,
}

/// A foot that takes the weight.
pub(super) fn step(beat: f32, left: bool, out: f32, front: f32) -> Fall {
    Fall {
        beat,
        left,
        touch: None,
        more: Vec2::new(out, front),
        ahead: 0.0,
    }
}

/// A foot that only touches the floor.
pub(super) fn touch(beat: f32, left: bool, out: f32, front: f32, heel: f32) -> Fall {
    Fall {
        touch: Some(heel),
        ..step(beat, left, out, front)
    }
}

/// The landings of a dance in their order.
pub(super) fn landings(beats: f32, mut falls: Vec<Fall>) -> Vec<Fall> {
    falls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    for k in 0..falls.len() {
        let next = falls
            .get(k + 1)
            .map_or(beats + falls[0].beat, |fall| fall.beat);
        let step = (next - falls[k].beat).min(1.0);
        falls[k].ahead = if falls[k].touch.is_some() {
            0.0
        } else {
            0.45 * step
        };
    }
    falls
}

/// What the body of a dancer does at a beat, beside its steps.
#[derive(Clone, Copy, Default)]
pub(super) struct Style {
    /// Half of the height of the bounce, and how much deeper the knees bend.
    pub hop: f32,
    pub sink: f32,
    /// How far the pelvis goes back.
    pub back: f32,
    /// How much of a spin on one place it is, from 0 to 1.
    pub spin: f32,
    /// How upright the trunk stays over the steps, from 0 to 1. A raised arm needs a calm chest.
    pub calm: f32,
    /// How much the body leans into a circle, from 0 to 1.
    pub around: f32,
    /// The point on the floor under what the dancer looks at, and the share of the way of the head to it.
    pub look: Vec2,
    pub share: f32,
    /// Turns on top of those of the steps.
    pub hips: Turn,
    pub spine: Turn,
    pub head: Turn,
}

/// A foot on the floor or on its way: the ball of it, its direction, its height, and how far the heel
/// is up.
#[derive(Clone, Copy)]
struct Placed {
    ball: Vec2,
    face: f32,
    up: f32,
    heel: f32,
}

/// A point that a hand reaches, over the beats of the dance.
pub(super) type Point = fn(f32) -> Vec3;

/// One place of a hand, from a beat to a beat.
pub(super) struct Key {
    from: f32,
    to: f32,
    at: At,
    /// The direction of the elbow.
    elbow: f32,
    hand: Hand,
}

pub(super) enum At {
    Body(Arm),
    Floor(Point),
    /// A point and the direction of the elbow, for a hand on a long way.
    Path(fn(f32) -> (Vec3, f32)),
}

pub(super) const fn key(from: f32, to: f32, at: At, elbow: f32, hand: Hand) -> Key {
    Key {
        from,
        to,
        at,
        elbow,
        hand,
    }
}

/// The fist on the hip, the hand at the skirt, the hand on the heart, and an open arm.
pub(super) const AKIMBO: At = At::Body(at_hips(0.262, 0.165, 0.030, 78.0));
pub(super) const SKIRT: At = At::Body(hanging(0.170, 0.060, 0.050, 20.0));
pub(super) const WIDE_SKIRT: At = At::Body(hanging(0.265, 0.090, 0.085, 30.0));
pub(super) const SIDE: At = At::Body(hanging(0.150, 0.040, 0.030, 14.0));
pub(super) const HEART: At = At::Body(at_chest(0.030, -0.215, 0.150, 60.0));
pub(super) const OPEN: At = At::Body(hanging(0.385, -0.090, 0.185, 40.0));
pub(super) const FIST: Hand = hand(-20.0, 26.0, -8.0, 0.62);
pub(super) const PINCH: Hand = hand(58.0, 8.0, 4.0, 0.55);
pub(super) const PALM: Hand = hand(8.0, -14.0, 4.0, 0.06);
pub(super) const RAISED: Hand = hand(28.0, 10.0, 0.0, 0.36);

/// Up in the middle of a time and flat outside.
pub(super) fn hump(beat: f32, from: f32, to: f32, soft: f32) -> f32 {
    ease((beat - from) / soft) * (1.0 - ease((beat - to + soft) / soft))
}

fn turned(point: Vec2, face: f32) -> Vec2 {
    let point = Quat::from_rotation_y(face.to_radians()) * Vec3::new(point.x, 0.0, point.y);
    Vec2::new(point.x, point.z)
}

impl Dancer {
    /// The place and the direction on the path at a beat. The curve goes through all stops and never
    /// past them.
    pub fn along(&self, beat: f32) -> [f32; 3] {
        let way = &self.way;
        let beat = beat.rem_euclid(self.beats);
        let last = way.len() - 1;
        let k = way[1..last]
            .iter()
            .position(|stop| stop.beat > beat)
            .unwrap_or(last - 1);
        let [a, b] = [way[k], way[k + 1]];
        let length = b.beat - a.beat;
        let t = ((beat - a.beat) / length).clamp(0.0, 1.0);
        std::array::from_fn(|i| {
            let slope = |k: isize| {
                // The path closes: before the first stop lies the last part of it.
                let k = k.rem_euclid(last as isize) as usize;
                (way[k + 1].values[i] - way[k].values[i]) / (way[k + 1].beat - way[k].beat)
            };
            let tangent = |k: isize| {
                let [before, after] = [slope(k - 1), slope(k)];
                if before * after <= 0.0 {
                    0.0
                } else {
                    2.0 * before * after / (before + after)
                }
            };
            let k = k as isize;
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * a.values[i]
                + (t3 - 2.0 * t2 + t) * length * tangent(k)
                + (3.0 * t2 - 2.0 * t3) * b.values[i]
                + (t3 - t2) * length * tangent(k + 1)
        })
    }

    /// What the direction gains in some rounds of the dance.
    fn gained(&self, rounds: f32) -> f32 {
        rounds * (self.way[self.way.len() - 1].values[2] - self.way[0].values[2])
    }

    /// Where a foot lands and how it points.
    fn landing(&self, fall: &Fall) -> (Vec2, f32) {
        let beat = fall.beat + fall.ahead;
        let [x, z, face] = self.along(beat);
        let side = if fall.left { 1.0 } else { -1.0 };
        let out = side * (HALF_TRACK + fall.more.x);
        let toes = face + side * 9.0;
        let ankle = Vec2::new(x, z) + turned(Vec2::new(out, fall.more.y - BACK), face);
        let ball = ankle + turned(Vec2::new(0.0, BALL), toes);
        (ball, toes + self.gained(beat.div_euclid(self.beats)))
    }

    fn foot(&self, left: bool, beat: f32) -> Placed {
        let own: Vec<&Fall> = self.falls.iter().filter(|fall| fall.left == left).collect();
        let count = own.len();
        // The last landing and the next one, around the loop.
        let next = own.iter().position(|fall| fall.beat > beat);
        let (from, before) = match next {
            Some(0) => (own[count - 1], own[count - 1].beat - self.beats),
            Some(k) => (own[k - 1], own[k - 1].beat),
            None => (own[count - 1], own[count - 1].beat),
        };
        let (to, after) = match next {
            Some(k) => (own[k], own[k].beat),
            None => (own[0], own[0].beat + self.beats),
        };
        let gap = after - before;
        let quick = gap < 1.5;
        let swing = if quick {
            0.42
        } else {
            (gap * 0.42).clamp(0.5, 0.8)
        };
        let lift = after - swing;
        let (start, start_face) = self.landing(from);
        let start_face = start_face + self.gained((before - from.beat) / self.beats);
        let body = |beat: f32| self.along(beat)[2] + self.gained(beat.div_euclid(self.beats));
        let side = if left { 1.0 } else { -1.0 };
        // A foot lands ahead of a body that turns. It turns on its ball when the body has gone past it,
        // further than the hip lets it.
        let planted = |beat: f32| {
            let way = (body(beat + 0.05) - body(beat - 0.05)).signum();
            let past = (body(beat) + side * 9.0 - start_face) * way;
            start_face + (past - 28.0).max(0.0) * way
        };
        // Raised toes: such a foot stands on its heel until it leaves.
        let [on_heel, to_heel] = [from, to].map(|fall| fall.touch.filter(|heel| *heel < 0.0));
        if beat < lift {
            let turning = ((planted(beat) - start_face).abs() / 25.0).min(1.0);
            let landed = 1.0 - ease((beat - before) / 0.30);
            let leaves = ease((beat - lift + 0.34) / 0.34);
            let heel = (11.0 * landed + 30.0 * leaves)
                .max(from.touch.unwrap_or_default())
                .max(13.0 * turning);
            return Placed {
                ball: start,
                face: planted(beat),
                up: 0.0,
                heel: on_heel.map_or(heel, |toes| toes * (1.0 - leaves)),
            };
        }
        let part = (beat - lift) / swing;
        let (end, end_face) = self.landing(to);
        let end_face = end_face + self.gained((after - to.beat) / self.beats);
        let high = if quick { 0.035 } else { 0.060 } + 0.05 * start.distance(end);
        let wave = (PI * part).sin();
        let leaves = if on_heel.is_some() { 0.0 } else { 30.0 };
        let lands = to_heel.unwrap_or(to.touch.unwrap_or_default().max(11.0));
        Placed {
            ball: start.lerp(end, ease(part)),
            face: planted(lift).mix(end_face, ease(part)),
            up: high * wave.powf(1.2),
            heel: leaves.mix(lands, ease(part)) + 14.0 * wave,
        }
    }

    /// A moment before a beat, around the loop.
    fn before(&self, beat: f32, late: f32) -> f32 {
        (beat - late).rem_euclid(self.beats)
    }

    /// The foot that the body leans on: 1 for the left one and -1 for the right one. The weight goes over
    /// around a landing, also where the loop starts again, so the round before and the one after it count too.
    fn leaning(&self, beat: f32) -> f32 {
        let steps = self.falls.iter().filter(|fall| fall.touch.is_none());
        let rounds = [-1.0, 0.0, 1.0].into_iter().flat_map(|round| {
            steps.clone().map(move |fall| {
                let side = if fall.left { 1.0 } else { -1.0 };
                (fall.beat + round * self.beats, side)
            })
        });
        let over = |(before, lean): (f32, f32), (at, side): (f32, f32)| {
            let wide = (at - before).min(0.8);
            let share = ease((beat - at + 0.5 * wide) / wide);
            (at, lean.mix(side, share))
        };
        rounds.reduce(over).map_or(0.0, |(_, lean)| lean)
    }

    fn arm(&self, left: bool, beat: f32, frame: [f32; 3]) -> (Arm, Hand) {
        let keys = &self.arms[usize::from(!left)];
        let place = |key: &Key| {
            let beat = beat.clamp(key.from, key.to);
            let (point, elbow) = match key.at {
                At::Body(arm) => return Arm { soft: 1.0, ..arm },
                At::Floor(point) => (point(beat), key.elbow),
                At::Path(path) => path(beat),
            };
            let point = point - Vec3::new(frame[0], 0.0, frame[1]);
            Arm {
                grasp: 1.0,
                point: Quat::from_rotation_y(-frame[2].to_radians()) * point,
                elbow,
                soft: 1.0,
                ..Arm::default()
            }
        };
        let k = keys
            .iter()
            .rposition(|key| key.from <= beat)
            .unwrap_or_default();
        let now = &keys[k];
        match keys.get(k + 1) {
            Some(next) if beat > now.to => {
                let share = ease((beat - now.to) / (next.from - now.to));
                (
                    place(now).mix(place(next), share),
                    now.hand.mix(next.hand, share),
                )
            }
            _ => (place(now), now.hand),
        }
    }

    /// The pose at a beat from 0 to the end of the loop.
    pub fn pose(&self, beat: f32, style: &Style) -> Pose {
        let frame = self.along(beat);
        let [x, z, face] = frame;
        let feet = [true, false].map(|left| self.foot(left, beat));
        let mut pose = Pose {
            place: Vec3::new(x, 0.0, z),
            face,
            ..Pose::default()
        };
        // The feet, as seen from the dancer.
        let mut ankles = [Vec2::ZERO; 2];
        for ((side, foot), (sign, ankle)) in [&mut pose.left, &mut pose.right]
            .into_iter()
            .zip(&feet)
            .zip([1.0, -1.0].into_iter().zip(&mut ankles))
        {
            let toes = foot.face - face;
            let ball = turned(foot.ball - Vec2::new(x, z), -face);
            *ankle = ball - turned(Vec2::new(0.0, BALL), toes);
            // The pose counts from a point 45 mm before the heel, in the direction of the body.
            let heel = *ankle + Vec2::new(0.0, 0.045) - turned(Vec2::new(0.0, 0.045), toes);
            side.foot = Foot {
                out: sign * heel.x,
                front: heel.y,
                yaw: sign * toes,
                up: foot.up,
                heel: foot.heel,
                knee: 4.0,
            };
        }
        // The hips travel evenly along the path. They sway to the standing foot, and lean toward the
        // next one before it lands. A dancer is lowest just after the beat and nearly straight between
        // two of them.
        let [lean, chest, head] =
            [0.0, CHEST, HEAD].map(|late| self.leaning(self.before(beat, late)));
        let bounce = style.hop * ((beat - self.late) * TAU).cos();
        let mut down = 0.003 + style.hop + bounce + style.sink;
        pose.shift = Vec3::new(self.sway * lean, 0.0, 0.0);
        // No leg is longer than it is: the pelvis goes down for a wide step.
        for (foot, (sign, ankle)) in feet.iter().zip([1.0, -1.0].into_iter().zip(ankles)) {
            let hip = Vec2::new(pose.shift.x + sign * 0.089, pose.shift.z);
            let wide = ankle.distance_squared(hip);
            let lifted = foot.up + BALL * foot.heel.max(0.0).to_radians().sin();
            let needs = 0.828 - (LEG * LEG - wide).max(0.1).sqrt() - lifted;
            let soft = 0.01;
            let over = needs - down;
            down += if over > soft {
                over
            } else if over > -soft {
                (over + soft) * (over + soft) / (4.0 * soft)
            } else {
                0.0
            };
        }
        pose.shift.y = -down;
        pose.shift.z -= style.back;

        let step = ((beat - CHEST) * PI).sin();
        let walk = (ankles[0].y - ankles[1].y) / 0.4;
        let dip = style.hop * ((beat - self.late - CHEST) * TAU).cos() / 0.014;
        let (around, spin) = (style.around, style.spin);
        let tilt = self.tilt * (1.0 - style.calm);
        let hips = Turn::new(-9.0 * walk, 2.0 + 1.2 * dip, tilt * lean - 4.0 * around);
        let spine = Turn::new(
            14.0 * walk + 3.0 * step * (1.0 - spin),
            -2.5 - 1.5 * dip - 3.0 * spin,
            -1.55 * tilt * chest - 2.0 * around,
        );
        // The eyes stay with their goal. In a spin the head comes last and goes round first.
        let [dx, dz] = [style.look.x - x, style.look.y - z];
        let toward = (dx.atan2(dz).to_degrees() - face + 180.0).rem_euclid(360.0) - 180.0;
        let (far, most) = (toward.abs(), 66.0);
        let look = if far < most {
            far
        } else {
            most * (1.0 - ease((far - most) / (180.0 - most)))
        };
        let head = Turn::new(
            look * toward.signum() * style.share,
            -3.0 - 5.0 * spin,
            0.55 * tilt * head,
        );
        pose.hips = hips.and(style.hips);
        pose.spine = spine.and(style.spine);
        pose.head = head.and(style.head);
        for (side, left) in [(&mut pose.left, true), (&mut pose.right, false)] {
            // A hand that holds or claps is on time. A free arm follows the body.
            let free = 1.0 - self.arm(left, beat, frame).0.grasp;
            side.arm = self.arm(left, self.before(beat, ARM * free), frame).0;
            side.hand = self.arm(left, self.before(beat, HAND * free), frame).1;
            // The collar bone goes up with a hand that is raised over the shoulder.
            let share = |over: f32| (over / 0.35).clamp(0.0, 1.0);
            let raised = side.arm.grasp * share(side.arm.point.y - 1.45)
                + side.arm.hang * share(side.arm.from_shoulder.y);
            side.shoulder = shoulder(
                1.0 + 3.0 * side.arm.grasp + 15.0 * raised,
                2.0 * side.arm.grasp + 10.0 * raised,
            );
        }
        pose
    }
}

//! A folk dance for a couple: six figures of eight beats that close to a loop.
//!
//! Both dancers share one place on the floor. The man starts at its side of negative X, the woman at
//! the other one, and they face each other. Their clips move them from there. Both reach for the
//! same points, so their hands meet. No two couples have the same arms, so a game brings the
//! hands together exactly with IK.
//!
//! A dancer is a frame that moves along a path, and a body in that frame. The feet land where the
//! body will be a moment later and stay there, the weight goes from foot to foot, and the pelvis
//! follows it.
use super::{
    body::{Arm, Foot, Hand, Mix, Pose, Turn},
    clips::{at_chest, at_hips, ease, hand, hanging, shoulder},
};
use human_core::{
    Quat, Vec2, Vec3,
    reach::{Grip, Hold, Side},
};
use std::f32::consts::{PI, TAU};

/// Beats in a minute.
pub const TEMPO: f32 = 110.0;
const BEATS: f32 = 48.0;
/// The length of the dance.
pub const SECONDS: f32 = BEATS * 60.0 / TEMPO;
/// Half of the way between the partners when they hold both hands.
const APART: f32 = 0.42;
/// From the ankle to the ball of the foot, from the hips back to the ankles of a human who stands,
/// and from the middle to each foot.
const BALL: f32 = 0.149;
const BACK: f32 = 0.036;
/// A leg that carries weight is never longer than this. Its two bones have 0.83 m.
const LEG: f32 = 0.815;
const HALF_TRACK: f32 = 0.085;

/// The hands that hold each other, as the man sees it: his hand and hers, in beats. A clap is a short one.
const HOLDS: &[Hold] = &[
    hold(Side::Left, Side::Right, Grip::Palms, 0.0, 7.7, 0.8),
    hold(Side::Right, Side::Left, Grip::Palms, 0.0, 7.7, 0.8),
    hold(Side::Left, Side::Right, Grip::Palms, 9.97, 10.05, 0.4),
    hold(Side::Right, Side::Left, Grip::Palms, 9.97, 10.05, 0.4),
    hold(Side::Right, Side::Right, Grip::Palms, 11.97, 12.05, 0.4),
    hold(Side::Left, Side::Left, Grip::Palms, 13.97, 14.05, 0.4),
    hold(Side::Right, Side::Right, Grip::Palms, 16.8, 23.2, 0.8),
    hold(Side::Left, Side::Right, Grip::Palms, 25.2, 27.6, 0.8),
    hold(Side::Right, Side::Left, Grip::Fingers, 29.4, 39.0, 0.8),
    hold(Side::Left, Side::Right, Grip::Palms, 47.5, 48.0, 0.8),
    hold(Side::Right, Side::Left, Grip::Palms, 47.5, 48.0, 0.8),
];

const fn hold(own: Side, other: Side, grip: Grip, from: f32, to: f32, fade: f32) -> Hold {
    Hold {
        own,
        other,
        grip,
        from,
        to,
        fade,
    }
}

/// The holds of a clip in seconds.
fn holds(turned: bool) -> Vec<Hold> {
    let second = 60.0 / TEMPO;
    HOLDS
        .iter()
        .map(|hold| Hold {
            own: if turned { hold.other } else { hold.own },
            other: if turned { hold.own } else { hold.other },
            from: hold.from * second,
            to: hold.to * second,
            fade: hold.fade * second,
            ..*hold
        })
        .collect()
}

pub fn man_holds() -> Vec<Hold> {
    holds(false)
}

pub fn woman_holds() -> Vec<Hold> {
    holds(true)
}

/// Where a dancer is at a beat: the place on the floor, and where the body faces.
#[derive(Clone, Copy)]
struct Stop {
    beat: f32,
    values: [f32; 3],
}

/// A foot that lands.
#[derive(Clone, Copy)]
struct Fall {
    beat: f32,
    left: bool,
    /// The foot takes no weight.
    touch: bool,
    /// Further out and to the front than under the body.
    more: Vec2,
    /// The foot lands under the place where the body is after this many beats, in the middle of the step.
    ahead: f32,
}

fn beat(at: f32) -> f32 {
    at * BEATS
}

pub fn man(at: f32) -> Pose {
    pose(false, beat(at))
}

pub fn woman(at: f32) -> Pose {
    pose(true, beat(at))
}

/// The path of a dancer.
fn way(woman: bool) -> Vec<Stop> {
    let side = if woman { 1.0 } else { -1.0 };
    let mut way = Vec::new();
    let mut stop = |beat: f32, x: f32, z: f32, face: f32| {
        way.push(Stop {
            beat,
            values: [x, z, face],
        });
    };
    let facing = -90.0 * side;
    let home = APART * side;
    // Balance: to one side and back.
    for (beat, z) in [
        (0.0, 0.0),
        (1.0, -0.12),
        (2.0, -0.24),
        (3.0, -0.36),
        (4.0, -0.38),
        (5.0, -0.24),
        (6.0, -0.12),
        (7.0, 0.0),
        (8.0, 0.0),
    ] {
        stop(beat, home, z, facing);
    }
    // Claps: a little apart.
    stop(9.0, home * 1.12, 0.0, facing);
    stop(15.4, home * 1.12, 0.0, facing);
    // The star: once around the joined right hands, clockwise.
    let start = 90.0 * side;
    let tangent = if woman { -90.0 } else { 270.0 };
    for step in 0..=15 {
        let part = step as f32 / 15.0;
        let angle = start - 360.0 * part;
        let (x, z) = angle.to_radians().sin_cos();
        stop(16.8 + 7.2 * part, 0.52 * x, 0.52 * z, angle + tangent);
    }
    // The promenade to the front. The man turns past his partner to get there.
    let inner = 0.33 * side;
    stop(25.2, inner, 0.28, -360.0);
    stop(26.0, inner, 0.58, -360.0);
    stop(27.0, inner, 0.96, -360.0);
    stop(28.0, inner, 1.30, -360.0);
    // Both turn to each other and go back.
    let back = if woman { -540.0 } else { -180.0 };
    stop(28.9, inner, 1.34, (back - 360.0) * 0.5);
    stop(29.7, inner, 1.12, back);
    stop(31.0, inner, 0.62, back);
    stop(32.0, inner, 0.26, back);
    if woman {
        // Under the arm: two turns and three quarters.
        stop(33.0, 0.43, 0.06, -560.0);
        stop(33.8, 0.48, 0.02, -590.0);
        for (beat, face) in [
            (34.5, -680.0),
            (35.3, -840.0),
            (36.2, -1030.0),
            (37.1, -1220.0),
            (38.0, -1400.0),
            (38.8, -1500.0),
        ] {
            stop(beat, 0.50, 0.0, face);
        }
        stop(39.6, 0.50, 0.0, -1530.0);
    } else {
        stop(33.2, -0.26, 0.10, -250.0);
        stop(34.0, -0.15, 0.04, -270.0);
        stop(38.4, -0.15, 0.0, -270.0);
        stop(40.0, -0.36, 0.0, -270.0);
    }
    // Bow and curtsy, and back to the hands.
    let end = if woman { -1530.0 } else { -270.0 };
    stop(42.0, home * 1.5, 0.0, end);
    stop(45.6, home * 1.5, 0.0, end);
    stop(48.0, home, 0.0, end);
    way
}

/// The landings of the feet, from beat 0 to beat 48.
fn falls(woman: bool) -> Vec<Fall> {
    let mut falls = Vec::new();
    let mut fall = |beat: f32, left: bool, touch: bool, out: f32, front: f32| {
        falls.push(Fall {
            beat,
            left,
            touch,
            more: Vec2::new(out, front),
            ahead: 0.0,
        });
    };
    // Balance: step, close, step, touch, and back. The partners mirror each other.
    for (k, touch) in [(1, false), (2, false), (3, false), (4, true)] {
        let left = (k % 2 == 1) != woman;
        fall(k as f32, left, touch, 0.0, if touch { 0.05 } else { 0.0 });
        fall(
            k as f32 + 4.0,
            !left,
            touch,
            0.0,
            if touch { 0.05 } else { 0.0 },
        );
    }
    // Steps on each beat through claps, star and promenade.
    for k in 9..=33 {
        fall(k as f32, (k % 2 == 1) != woman, false, 0.0, 0.0);
    }
    if woman {
        // Small quick steps in the turn.
        fall(34.0, true, false, 0.0, 0.0);
        for k in 0..7 {
            fall(34.5 + 0.5 * k as f32, k % 2 == 1, false, -0.03, 0.0);
        }
        fall(38.0, true, false, -0.02, 0.0);
        fall(39.0, false, false, 0.0, 0.0);
        fall(40.0, true, false, 0.0, 0.0);
        fall(41.0, false, false, 0.0, 0.0);
        // One foot goes behind the other one for the curtsy.
        fall(42.2, true, true, -0.13, -0.22);
        fall(46.0, true, false, 0.0, 0.0);
        fall(47.0, false, false, 0.0, 0.0);
        fall(48.0, true, false, 0.0, 0.0);
    } else {
        for k in 34..=40 {
            fall(k as f32, k % 2 == 1, false, 0.0, 0.0);
        }
        fall(41.0, true, false, 0.0, 0.0);
        fall(42.0, false, false, 0.0, 0.0);
        fall(46.2, true, false, 0.0, 0.0);
        fall(47.6, false, false, 0.0, 0.0);
    }
    falls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    for k in 0..falls.len() {
        let next = falls
            .get(k + 1)
            .map_or(BEATS + falls[0].beat, |fall| fall.beat);
        let step = (next - falls[k].beat).min(1.0);
        falls[k].ahead = if falls[k].touch { 0.0 } else { 0.45 * step };
    }
    falls
}

/// The place and the direction on a path at a beat. The curve goes through all stops and never
/// past them.
fn along(way: &[Stop], beat: f32) -> [f32; 3] {
    let beat = beat.rem_euclid(BEATS);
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

fn turned(point: Vec2, face: f32) -> Vec2 {
    let point = Quat::from_rotation_y(face.to_radians()) * Vec3::new(point.x, 0.0, point.y);
    Vec2::new(point.x, point.z)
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

/// Where a foot lands and how it points.
fn landing(way: &[Stop], fall: &Fall) -> (Vec2, f32) {
    let beat = fall.beat + fall.ahead;
    let [x, z, face] = along(way, beat);
    let turns = beat.div_euclid(BEATS) * whole(way);
    let side = if fall.left { 1.0 } else { -1.0 };
    let out = side * (HALF_TRACK + fall.more.x);
    let toes = face + side * 9.0;
    let ankle = Vec2::new(x, z) + turned(Vec2::new(out, fall.more.y - BACK), face);
    (ankle + turned(Vec2::new(0.0, BALL), toes), toes + turns)
}

/// What the direction gains in one round of the dance.
fn whole(way: &[Stop]) -> f32 {
    way[way.len() - 1].values[2] - way[0].values[2]
}

fn foot(way: &[Stop], falls: &[Fall], left: bool, beat: f32) -> Placed {
    let own: Vec<&Fall> = falls.iter().filter(|fall| fall.left == left).collect();
    let count = own.len();
    // The last landing and the next one, around the loop.
    let next = own.iter().position(|fall| fall.beat > beat);
    let (from, before) = match next {
        Some(0) => (own[count - 1], own[count - 1].beat - BEATS),
        Some(k) => (own[k - 1], own[k - 1].beat),
        None => (own[count - 1], own[count - 1].beat),
    };
    let (to, after) = match next {
        Some(k) => (own[k], own[k].beat),
        None => (own[0], own[0].beat + BEATS),
    };
    let gap = after - before;
    let quick = gap < 1.5;
    let swing = if quick {
        0.42
    } else {
        (gap * 0.42).clamp(0.5, 0.8)
    };
    let lift = after - swing;
    let turns = whole(way);
    let (start, start_face) = landing(way, from);
    let start_face = start_face + ((before - from.beat) / BEATS) * turns;
    let body = |beat: f32| along(way, beat)[2] + beat.div_euclid(BEATS) * turns;
    let side = if left { 1.0 } else { -1.0 };
    // A foot lands ahead of a body that turns. It turns on its ball when the body has gone past it,
    // further than the hip lets it.
    let planted = |beat: f32| {
        let way = (body(beat + 0.05) - body(beat - 0.05)).signum();
        let past = (body(beat) + side * 9.0 - start_face) * way;
        start_face + (past - 28.0).max(0.0) * way
    };
    if beat < lift {
        let turning = ((planted(beat) - start_face).abs() / 25.0).min(1.0);
        let landed = 1.0 - ease((beat - before) / 0.30);
        let leaves = ease((beat - lift + 0.34) / 0.34);
        let resting = if from.touch { 16.0 } else { 0.0 };
        let heel = (11.0 * landed + 30.0 * leaves)
            .max(resting)
            .max(13.0 * turning);

        return Placed {
            ball: start,
            face: planted(beat),
            up: 0.0,
            heel,
        };
    }
    let part = (beat - lift) / swing;
    let (end, end_face) = landing(way, to);
    let end_face = end_face + ((after - to.beat) / BEATS) * turns;
    let face = planted(lift).mix(end_face, ease(part));
    let high = if quick { 0.035 } else { 0.060 };
    let (long, high) = (start.distance(end), high);
    Placed {
        ball: start.lerp(end, ease(part)),
        face,
        up: (high + 0.05 * long) * (PI * part).sin().powf(1.2),
        heel: 30.0.mix(11.0, ease(part)) + 14.0 * (PI * part).sin(),
    }
}

/// The foot that the body leans on: 1 for the left one and -1 for the right one.
fn leaning(falls: &[Fall], beat: f32) -> f32 {
    let steps: Vec<&Fall> = falls.iter().filter(|fall| !fall.touch).collect();
    let side = |fall: &Fall| if fall.left { 1.0 } else { -1.0 };
    let last = steps[steps.len() - 1];
    let mut lean = side(last);
    let mut before = last.beat - BEATS;
    let first = Fall {
        beat: steps[0].beat + BEATS,
        ..*steps[0]
    };
    for step in steps.into_iter().chain([&first]) {
        let wide = (step.beat - before).min(0.8);
        lean = lean.mix(side(step), ease((beat - step.beat + 0.5 * wide) / wide));
        before = step.beat;
    }
    lean
}

/// A point that a hand reaches, over the beats of the dance.
type Point = fn(f32) -> Vec3;

/// The hands of the balance. `side` is the one toward the camera (1) or away from it (-1).
fn both(beat: f32, side: f32) -> Vec3 {
    let z = along(&way(false), beat)[1];
    let swing = (beat * PI).sin();
    Vec3::new(0.0, 1.06 + 0.035 * swing, z + side * (0.30 + 0.05 * swing))
}

fn star(beat: f32) -> Vec3 {
    Vec3::new(0.0, 1.27 + 0.012 * (beat * TAU).cos(), 0.0)
}

/// The inner hands of the promenade swing to the front and to the back.
fn led(beat: f32) -> Vec3 {
    let [_, z, face] = along(&way(true), beat);
    let front = if face.to_radians().cos() > 0.0 {
        1.0
    } else {
        -1.0
    };
    let swing = (beat * PI).cos();
    Vec3::new(
        0.0,
        0.99 + 0.05 * swing * swing,
        z + front * (0.10 + 0.13 * swing),
    )
}

/// The raised hand over the woman who turns.
fn arch(beat: f32) -> Vec3 {
    let up = ease((beat - 32.9) / 1.0) * (1.0 - ease((beat - 38.6) / 1.0));
    // First between both, and then up and over her.
    Vec3::new(
        0.08_f32.mix(0.29, up),
        1.18_f32.mix(1.80, up),
        0.04 + 0.07 * up,
    )
}

/// How far a hand goes to the partner in the claps, from 0 to 1. On odd beats a dancer claps the own
/// hands, on even ones those of the partner: both, the right ones, the left ones.
fn meets(beat: f32, left: bool) -> f32 {
    let mine = match beat {
        b if b < 9.0 => false,
        b if b < 11.0 => true,
        b if b < 13.0 => !left,
        b if b < 15.0 => left,
        _ => false,
    };
    if mine {
        0.5 - 0.5 * (PI * (beat - 9.0)).cos()
    } else {
        0.0
    }
}

/// The palms of the claps.
fn clap(beat: f32, woman: bool, left: bool) -> Vec3 {
    let side = if woman { 1.0 } else { -1.0 };
    // The left hand of the man and the right hand of the woman are on the far side.
    let far = if left != woman { -1.0 } else { 1.0 };
    let wave = 0.5 - 0.5 * (PI * (beat - 9.0)).cos();
    let reach = meets(beat, left);
    let single = beat >= 11.0;
    let own = Vec3::new(side * (APART * 1.12 - 0.35), 1.24, 0.0);
    let meet = Vec3::new(0.0, 1.38, if single { 0.0 } else { far * 0.14 });
    let open = (PI * (beat - 9.0)).sin().abs().powf(0.8);
    let apart = 0.012 + 0.10 * open + 0.08 * (wave - reach).max(0.0);
    let own = own + Vec3::new(0.0, -0.04 * open, far * apart);
    own.lerp(meet, reach)
}

/// One place of a hand, from a beat to a beat.
struct Key {
    from: f32,
    to: f32,
    at: At,
    /// The direction of the elbow.
    elbow: f32,
    hand: Hand,
}

enum At {
    Body(Arm),
    Floor(Point),
}

const fn key(from: f32, to: f32, at: At, elbow: f32, hand: Hand) -> Key {
    Key {
        from,
        to,
        at,
        elbow,
        hand,
    }
}

/// The fist on the hip, the hand at the skirt, and the hand on the heart.
const AKIMBO: At = At::Body(at_hips(0.262, 0.165, 0.030, 78.0));
const SKIRT: At = At::Body(hanging(0.170, 0.060, 0.050, 20.0));
const WIDE_SKIRT: At = At::Body(hanging(0.265, 0.090, 0.085, 30.0));
const SIDE: At = At::Body(hanging(0.150, 0.040, 0.030, 14.0));
const HEART: At = At::Body(at_chest(0.030, -0.215, 0.150, 60.0));
const OPEN: At = At::Body(hanging(0.385, -0.090, 0.185, 40.0));
const FIST: Hand = hand(-20.0, 26.0, -8.0, 0.62);
const PINCH: Hand = hand(58.0, 8.0, 4.0, 0.55);
/// The hand of the man lies below, that of the woman on it.
const BELOW: Hand = hand(-62.0, -6.0, 0.0, 0.34);
const ABOVE: Hand = hand(78.0, 4.0, 0.0, 0.30);
const PALM: Hand = hand(8.0, -14.0, 4.0, 0.06);
/// The palm of a clap looks at the partner, and the fingers point up.
const FRONT: Hand = hand(66.0, -58.0, 0.0, 0.05);
/// A handshake: the thumb is up.
const GRIP: Hand = hand(-64.0, -6.0, 10.0, 0.40);
const RAISED: Hand = hand(28.0, 10.0, 0.0, 0.36);

/// The keys of an arm.
fn keys(woman: bool, left: bool) -> Vec<Key> {
    let far: Point = |beat| both(beat, -1.0);
    let near: Point = |beat| both(beat, 1.0);
    // The left hand of the man and the right hand of the woman are on the far side.
    let hold = if left != woman { far } else { near };
    let held = if woman { ABOVE } else { BELOW };
    let palms: Point = match (woman, left) {
        (false, false) => |beat| clap(beat, false, false),
        (false, true) => |beat| clap(beat, false, true),
        (true, false) => |beat| clap(beat, true, false),
        (true, true) => |beat| clap(beat, true, true),
    };
    let free = |from: f32, to: f32| match woman {
        true => key(from, to, SKIRT, 20.0, PINCH),
        false => key(from, to, AKIMBO, 70.0, FIST),
    };
    let mut keys = vec![
        key(0.0, 7.7, At::Floor(hold), 38.0, held),
        key(8.6, 15.6, At::Floor(palms), 34.0, PALM),
    ];
    // One pair of hands leads the promenade there, the other one back.
    let first = left != woman;
    if left {
        keys.push(free(16.6, 23.1));
        if !woman {
            // He turns to the front before he takes her hand.
            keys.push(key(24.1, 24.3, SIDE, 14.0, PALM));
        }
    } else {
        keys.push(key(16.7, 23.3, At::Floor(star), 40.0, GRIP));
    }
    if first {
        keys.push(key(25.1, 27.7, At::Floor(led), 14.0, held));
        keys.push(free(28.7, 39.4));
    } else {
        keys.push(free(24.5, 28.2));
        // These hands stay together: they lead back and go up for the turn.
        keys.push(key(29.3, 31.9, At::Floor(led), 14.0, held));
        keys.push(key(33.0, 39.2, At::Floor(arch), 45.0, RAISED));
    }
    // A hand goes around the body and not through it.
    keys.push(key(40.4, 40.4, SIDE, 14.0, PALM));
    keys.push(match (woman, left) {
        (true, _) => key(41.0, 45.8, WIDE_SKIRT, 30.0, PINCH),
        (false, true) => key(41.5, 45.3, OPEN, 40.0, hand(-40.0, -8.0, 6.0, 0.16)),
        (false, false) => key(41.4, 45.4, HEART, 48.0, hand(6.0, 34.0, -4.0, 0.10)),
    });
    keys.push(key(46.4, 46.4, SIDE, 14.0, PALM));
    keys.push(key(47.5, 48.0, At::Floor(hold), 38.0, held));
    keys
}

fn arm(keys: &[Key], beat: f32, frame: [f32; 3]) -> (Arm, Hand) {
    let place = |key: &Key| match key.at {
        At::Body(arm) => arm,
        At::Floor(point) => {
            let point = point(beat.clamp(key.from, key.to)) - Vec3::new(frame[0], 0.0, frame[1]);
            Arm {
                grasp: 1.0,
                point: Quat::from_rotation_y(-frame[2].to_radians()) * point,
                elbow: key.elbow,
                ..Arm::default()
            }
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

/// Up at the middle of a time and flat outside.
fn hump(beat: f32, from: f32, to: f32, soft: f32) -> f32 {
    ease((beat - from) / soft) * (1.0 - ease((beat - to + soft) / soft))
}

fn pose(woman: bool, beat: f32) -> Pose {
    let (own, falls) = (way(woman), falls(woman));
    let frame = along(&own, beat);
    let [x, z, face] = frame;
    let feet = [true, false].map(|left| foot(&own, &falls, left, beat));
    let middle = Vec2::new(x, z);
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
        let ball = turned(foot.ball - middle, -face);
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
    // next one before it lands.
    let lean = leaning(&falls, beat);
    let bow = hump(beat, 42.0, 46.0, 1.3);
    // A dancer is lowest just after the beat and nearly straight between two of them.
    let spin = hump(beat, 33.2, 39.0, 0.8);
    let hop = 0.008 + 0.004 * hump(beat, 8.0, 33.0, 1.0) + 0.003 * hump(beat, 16.0, 25.0, 1.0)
        - 0.007 * hump(beat, 41.0, 46.4, 0.8)
        - if woman { 0.007 * spin } else { 0.0 };
    let bounce = hop * ((beat - 0.12) * TAU).cos();
    let mut down = 0.003 + hop + bounce;
    if woman {
        down += 0.115 * bow - 0.012 * spin;
    }
    pose.shift = Vec3::new(0.042 * lean, 0.0, 0.0);
    // No leg is longer than it is: the pelvis goes down for a wide step.
    for (foot, (sign, ankle)) in feet.iter().zip([1.0, -1.0].into_iter().zip(ankles)) {
        let hip = Vec2::new(pose.shift.x + sign * 0.089, pose.shift.z);
        let wide = ankle.distance_squared(hip);
        let lifted = foot.up + BALL * foot.heel.to_radians().sin();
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

    let step = (beat * PI).sin();
    let walk = (ankles[0].y - ankles[1].y) / 0.4;
    let around = hump(beat, 16.4, 24.4, 1.0);
    let turning = if woman {
        hump(beat, 33.2, 39.4, 1.0)
    } else {
        0.0
    };
    let dip = bounce / 0.014;
    pose.hips = Turn::new(-9.0 * walk, 2.0 + 1.2 * dip, 4.5 * lean - 4.0 * around);
    pose.spine = Turn::new(
        14.0 * walk + 3.0 * step * (1.0 - turning),
        -2.5 - 1.5 * dip - 3.0 * turning,
        -7.0 * lean - 2.0 * around,
    );
    // The eyes stay with the partner. In a turn the head comes last and goes round first.
    let partner = along(&way(!woman), beat);
    let [dx, dz] = [partner[0] - x, partner[1] - z];
    let toward = (dx.atan2(dz).to_degrees() - face + 180.0).rem_euclid(360.0) - 180.0;
    let far = toward.abs();
    let most = 66.0;
    let look = if far < most {
        far
    } else {
        most * (1.0 - ease((far - most) / (180.0 - most)))
    };
    // In the promenade both look where they go, and back to each other.
    let ahead = hump(beat, 25.4, 28.2, 0.7) + hump(beat, 29.6, 31.6, 0.7);
    pose.head = Turn::new(
        look * toward.signum() * (1.0 - 0.75 * ahead),
        -3.0 + if woman { -5.0 * turning } else { 0.0 },
        2.5 * lean,
    );
    if woman {
        pose.spine.pitch += 9.0 * bow;
        pose.hips.pitch += 5.0 * bow;
        pose.head.pitch += 17.0 * bow;
    } else {
        pose.hips.pitch += 17.0 * bow;
        pose.spine.pitch += 26.0 * bow;
        pose.head.pitch += 34.0 * bow;
        pose.shift.z -= 0.09 * bow;
    }
    for (side, left) in [(&mut pose.left, true), (&mut pose.right, false)] {
        (side.arm, side.hand) = arm(&keys(woman, left), beat, frame);
        side.hand = side.hand.mix(FRONT, ease(meets(beat, left)));
        side.shoulder = shoulder(1.0 + 3.0 * side.arm.grasp, 2.0 * side.arm.grasp);
    }
    pose
}

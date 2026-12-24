//! A folk dance for a couple: six figures of eight beats that close to a loop.
//!
//! Both dancers share one place on the floor. The man starts at its side of negative X, the woman at
//! the other one, and they face each other. Their clips move them from there. Both reach for the
//! same points, so their hands meet. No two couples have the same arms, so the holds say when a hand
//! holds one of the partner, and the solver of the library brings them together.
use super::{
    body::{Hand, Mix, Pose, Turn},
    clips::{drift, ease, hand, hanging},
    dance::{
        AKIMBO, At, Dancer, FIST, HEART, Key, OPEN, PALM, PINCH, Point, RAISED, SIDE, SKIRT, Stop,
        Style, TEMPO, WIDE_SKIRT, hump, key, landings, step, touch,
    },
};
use human_core::{
    Vec2, Vec3,
    reach::{Grip, Hold, Side},
};
use std::f32::consts::{PI, TAU};

const BEATS: f32 = 48.0;
/// The length of the dance.
pub const SECONDS: f32 = BEATS * 60.0 / TEMPO;
/// Half of the way between the partners when they hold both hands.
const APART: f32 = 0.42;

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
    hold(Side::Right, Side::Left, Grip::Fingers, 29.4, 40.3, 0.6),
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
fn holds(woman: bool) -> Vec<Hold> {
    let second = 60.0 / TEMPO;
    HOLDS
        .iter()
        .map(|hold| Hold {
            own: if woman { hold.other } else { hold.own },
            other: if woman { hold.own } else { hold.other },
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

pub fn man(at: f32) -> Pose {
    pose(false, at * BEATS)
}

pub fn woman(at: f32) -> Pose {
    pose(true, at * BEATS)
}

fn dancer(woman: bool) -> Dancer {
    Dancer {
        beats: BEATS,
        // Two people do not move alike: her hips swing more, and she comes a little after the beat.
        sway: if woman { 0.056 } else { 0.050 },
        tilt: if woman { 6.0 } else { 4.2 },
        late: if woman { 0.17 } else { 0.12 },
        way: way(woman),
        falls: landings(BEATS, falls(woman)),
        arms: [true, false].map(|left| keys(woman, left)),
    }
}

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
    // Both stand a little open to the people who watch, and look at each other.
    let open = if woman { 6.0 } else { -12.0 };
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
        stop(beat, home, z, facing + open);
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
        // Under the arm: a small turn against it first, then two turns and three quarters. They go a little
        // too far and settle.
        stop(32.7, 0.40, 0.12, -531.0);
        stop(33.3, 0.46, 0.04, -556.0);
        stop(33.9, 0.50, 0.0, -608.0);
        for (beat, face) in [
            (34.6, -722.0),
            (35.4, -882.0),
            (36.3, -1064.0),
            (37.2, -1246.0),
            (38.0, -1402.0),
            (38.7, -1500.0),
            (39.3, -1539.0),
        ] {
            stop(beat, 0.50, 0.0, face);
        }
        stop(40.2, 0.50, 0.0, -1530.0);
    } else {
        // Near enough to reach over her head, and far enough for a skirt that flies.
        let (hx, hz) = (-0.20, -0.06);
        stop(33.2, -0.30, 0.08, -250.0);
        stop(34.0, hx, hz * 0.5, -272.0);
        stop(35.0, hx, hz, -270.0);
        stop(38.6, hx, hz, -270.0);
        stop(40.2, -0.38, 0.0, -270.0);
    }
    // Bow and curtsy, and back to the hands.
    let end = open + if woman { -1530.0 } else { -270.0 };
    stop(42.0, home * 1.5, 0.0, end);
    stop(45.6, home * 1.5, 0.0, end);
    stop(48.0, home, 0.0, end);
    way
}

fn falls(woman: bool) -> Vec<super::dance::Fall> {
    let mut falls = Vec::new();
    // Balance: step, close, step, touch, and back. The partners mirror each other.
    for k in [1.0, 2.0, 3.0] {
        let left = (k != 2.0) != woman;
        falls.push(step(k, left, 0.0, 0.0));
        falls.push(step(k + 4.0, !left, 0.0, 0.0));
    }
    falls.push(touch(4.0, woman, 0.0, 0.05, 16.0));
    falls.push(touch(8.0, !woman, 0.0, 0.05, 16.0));
    // Steps on each beat through claps, star and promenade.
    for k in 9..=33 {
        falls.push(step(k as f32, (k % 2 == 1) != woman, 0.0, 0.0));
    }
    if woman {
        // Small quick steps in the turn.
        falls.push(step(34.0, true, 0.0, 0.0));
        for k in 0..7 {
            falls.push(step(34.5 + 0.5 * k as f32, k % 2 == 1, -0.03, 0.0));
        }
        falls.push(step(38.0, true, -0.02, 0.0));
        falls.push(step(39.0, false, 0.0, 0.0));
        falls.push(step(40.0, true, 0.0, 0.0));
        falls.push(step(41.0, false, 0.0, 0.0));
        // One foot goes behind the other one for the curtsy.
        falls.push(touch(42.2, true, -0.13, -0.22, 16.0));
        falls.push(step(46.0, true, 0.0, 0.0));
        falls.push(step(47.0, false, 0.0, 0.0));
        falls.push(step(48.0, true, 0.0, 0.0));
    } else {
        for k in 34..=40 {
            falls.push(step(k as f32, k % 2 == 1, 0.0, 0.0));
        }
        falls.push(step(41.0, true, 0.0, 0.0));
        falls.push(step(42.0, false, 0.0, 0.0));
        falls.push(step(46.2, true, 0.0, 0.0));
        falls.push(step(47.6, false, 0.0, 0.0));
    }
    falls
}

/// The hands of the balance. `side` is the one toward the camera (1) or away from it (-1).
fn both(beat: f32, side: f32) -> Vec3 {
    let z = dancer(false).along(beat)[1];
    let swing = (beat * PI).sin();
    Vec3::new(0.0, 1.06 + 0.035 * swing, z + side * (0.30 + 0.05 * swing))
}

fn star(beat: f32) -> Vec3 {
    Vec3::new(0.0, 1.27 + 0.012 * (beat * TAU).cos(), 0.0)
}

/// The inner hands of the promenade are at the height of the chest, before a wide skirt, and swing a little.
fn led(beat: f32) -> Vec3 {
    let [_, z, face] = dancer(true).along(beat);
    let front = if face.to_radians().cos() > 0.0 {
        1.0
    } else {
        -1.0
    };
    let swing = (beat * PI).cos();
    Vec3::new(
        0.0,
        1.13 + 0.03 * swing * swing,
        z + front * (0.27 + 0.05 * swing),
    )
}

/// The raised hand of the turn, and how far it is over the head of the woman. It rises before both, on her left
/// side, and goes over her. When she faces him again it comes down beside both faces.
fn arch(beat: f32) -> (Vec3, f32) {
    let [x, z, _] = dancer(true).along(beat);
    let up = ease((beat - 32.2) / 1.6) * (1.0 - ease((beat - 38.9) / 1.8));
    let over = ease((beat - 32.9) / 1.05) * (1.0 - ease((beat - 38.8) / 1.1));
    let low = if beat < 36.0 {
        Vec3::new(0.03, 1.14, -0.10)
    } else {
        Vec3::new(0.14, 1.16, 0.28)
    };
    let high = Vec3::new(x, 2.04, z);
    let [x, y, z] = [
        (low.x, high.x, over),
        (low.y, high.y, up),
        (low.z, high.z, over),
    ]
    .map(|(from, to, share)| from.mix(to, share));
    (Vec3::new(x, y, z), over)
}

/// The elbow hangs below a hand that is low, and comes up beside the head after it.
fn leading(beat: f32) -> (Vec3, f32) {
    let (point, over) = arch(beat);
    (point, 16.0.mix(85.0, over))
}

fn led_over(beat: f32) -> (Vec3, f32) {
    let (point, over) = arch(beat);
    (point, 14.0.mix(96.0, over))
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

/// The hand of the man lies below, that of the woman on it.
const BELOW: Hand = hand(-62.0, -6.0, 0.0, 0.34);
const ABOVE: Hand = hand(78.0, 4.0, 0.0, 0.30);
/// The palm of a clap looks at the partner, and the fingers point up.
const FRONT: Hand = hand(66.0, -58.0, 0.0, 0.05);
/// A handshake: the thumb is up.
const GRIP: Hand = hand(-64.0, -6.0, 10.0, 0.40);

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
            // He turns to the front before he takes her hand. The ends of his sash fly out in the turn, so the
            // hand comes from above.
            let above = At::Body(hanging(0.330, 0.170, 0.430, 50.0));
            keys.push(key(24.0, 24.6, above, 50.0, PALM));
        }
    } else {
        keys.push(key(16.7, 23.3, At::Floor(star), 40.0, GRIP));
    }
    if first {
        keys.push(key(25.1, 27.7, At::Floor(led), 14.0, held));
        if woman {
            // The skirt flies below a hand on the hip.
            keys.push(free(28.7, 32.0));
            keys.push(key(33.2, 39.4, AKIMBO, 70.0, FIST));
        } else {
            keys.push(free(28.7, 39.4));
        }
    } else {
        keys.push(free(24.5, 28.2));
        // Both turn to each other. The straight way to the partner goes through the own body.
        let before = At::Body(hanging(0.18, 0.30, 0.30, 40.0));
        keys.push(key(28.7, 28.8, before, 40.0, held));
        // These hands stay together: they lead back and go up for the turn.
        keys.push(key(29.3, 31.9, At::Floor(led), 14.0, held));
        if woman {
            // Over her head the arm is an arch that turns with her. He follows it.
            let over = At::Body(hanging(-0.045, 0.02, 0.995, 96.0));
            keys.push(key(32.6, 33.3, At::Path(led_over), 0.0, RAISED));
            keys.push(key(33.9, 38.6, over, 0.0, RAISED));
            keys.push(key(39.2, 40.6, At::Path(led_over), 0.0, RAISED));
        } else {
            keys.push(key(32.6, 40.6, At::Path(leading), 0.0, RAISED));
        }
    }
    // A hand goes around the body and not through it.
    keys.push(key(41.2, 41.2, SIDE, 14.0, PALM));
    keys.push(match (woman, left) {
        // One hand comes a little after the other one.
        (true, true) => key(41.9, 45.7, WIDE_SKIRT, 30.0, PINCH),
        (true, false) => key(42.1, 45.9, WIDE_SKIRT, 30.0, PINCH),
        (false, true) => key(42.1, 45.3, OPEN, 40.0, hand(-40.0, -8.0, 6.0, 0.16)),
        (false, false) => key(42.0, 45.5, HEART, 48.0, hand(6.0, 34.0, -4.0, 0.10)),
    });
    keys.push(key(46.4, 46.4, SIDE, 14.0, PALM));
    keys.push(key(47.5, 48.0, At::Floor(hold), 38.0, held));
    keys
}

fn pose(woman: bool, beat: f32) -> Pose {
    let [own, partner] = [woman, !woman].map(dancer);
    let [x, z, _] = partner.along(beat);
    let bow = hump(beat, 42.0, 46.0, 1.3);
    // The knees bend before she turns, and he goes with her.
    let ready = hump(beat, 32.3, 33.9, 0.8);
    let hop = 0.008 + 0.004 * hump(beat, 8.0, 33.0, 1.0) + 0.003 * hump(beat, 16.0, 25.0, 1.0)
        - 0.007 * hump(beat, 41.0, 46.4, 0.8);
    // In the promenade both look where they go, and back to each other.
    let ahead = hump(beat, 25.4, 28.2, 0.7) + hump(beat, 29.6, 31.6, 0.7);
    let pitch = |pitch: f32| Turn::new(0.0, pitch * bow, 0.0);
    let style = Style {
        hop,
        around: hump(beat, 16.4, 24.4, 1.0),
        look: Vec2::new(x, z),
        share: 1.0 - 0.75 * ahead,
        ..Style::default()
    };
    let raised = hump(beat, 32.3, 40.3, 1.3);
    let style = if woman {
        let spin = hump(beat, 33.2, 39.0, 0.8);
        Style {
            hop: hop - 0.007 * spin,
            sink: 0.115 * bow + 0.030 * raised + 0.018 * ready,
            spin: hump(beat, 33.2, 39.4, 1.0),
            // The body is calm under the raised arm, and makes room for it beside the head.
            calm: 0.85 * raised,
            hips: pitch(5.0),
            spine: Turn::new(0.0, 9.0 * bow, 9.0 * raised),
            head: Turn::new(0.0, 17.0 * bow, 11.0 * raised),
            ..style
        }
    } else {
        Style {
            back: 0.09 * bow,
            sink: 0.012 * ready,
            calm: 0.7 * raised,
            hips: Turn::new(0.0, 17.0 * bow + 4.0 * raised, 0.0),
            // His shoulder follows the raised arm.
            spine: Turn::new(28.0 * raised, 26.0 * bow + 5.0 * raised, 0.0),
            head: pitch(34.0),
            ..style
        }
    };
    let mut pose = own.pose(beat, &style);
    // Small glances and nods of their own.
    let line = if woman { 6 } else { 11 };
    pose.head.yaw += 1.8 * drift(beat / BEATS, line);
    pose.head.pitch += 1.4 * drift(beat / BEATS, line + 1);
    for (side, left) in [(&mut pose.left, true), (&mut pose.right, false)] {
        side.hand = side.hand.mix(FRONT, ease(meets(beat, left)));
    }
    pose
}

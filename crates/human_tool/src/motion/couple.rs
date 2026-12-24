//! A folk dance for a couple: six figures of eight beats that close to a loop.
//!
//! Both dancers share one place on the floor. The man starts at its side of negative X, the woman at
//! the other one, and they face each other. Their clips move them from there. Both reach for the
//! same points, so their hands meet. No two couples have the same arms, so the holds say when a hand
//! holds one of the partner, and the solver of the library brings them together.
use super::{
    body::{Hand, Mix, Pose, Turn},
    clips::{ease, hand},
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
        // Far enough for a skirt that flies.
        stop(33.2, -0.30, 0.10, -250.0);
        stop(34.0, -0.27, 0.04, -270.0);
        stop(38.4, -0.27, 0.0, -270.0);
        stop(40.0, -0.38, 0.0, -270.0);
    }
    // Bow and curtsy, and back to the hands.
    let end = if woman { -1530.0 } else { -270.0 };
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

/// The raised hand over the woman who turns.
fn arch(beat: f32) -> Vec3 {
    let up = ease((beat - 32.4) / 1.9) * (1.0 - ease((beat - 38.2) / 1.7));
    // First between both, and then up and over her.
    Vec3::new(
        0.08_f32.mix(0.23, up),
        1.18_f32.mix(1.84, up),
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
            // He turns to the front before he takes her hand.
            keys.push(key(24.1, 24.3, SIDE, 14.0, PALM));
        }
    } else {
        keys.push(key(16.7, 23.3, At::Floor(star), 40.0, GRIP));
    }
    if first {
        keys.push(key(25.1, 27.7, At::Floor(led), 14.0, held));
        if woman {
            // The skirt flies below a hand on the hip.
            keys.push(free(28.7, 32.0));
            keys.push(key(33.2, 39.2, AKIMBO, 70.0, FIST));
        } else {
            keys.push(free(28.7, 39.4));
        }
    } else {
        keys.push(free(24.5, 28.2));
        // These hands stay together: they lead back and go up for the turn.
        keys.push(key(29.3, 31.9, At::Floor(led), 14.0, held));
        keys.push(key(32.8, 39.2, At::Floor(arch), 45.0, RAISED));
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

fn pose(woman: bool, beat: f32) -> Pose {
    let [own, partner] = [woman, !woman].map(dancer);
    let [x, z, _] = partner.along(beat);
    let bow = hump(beat, 42.0, 46.0, 1.3);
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
    let style = if woman {
        let spin = hump(beat, 33.2, 39.0, 0.8);
        Style {
            hop: hop - 0.007 * spin,
            sink: 0.115 * bow - 0.012 * spin,
            spin: hump(beat, 33.2, 39.4, 1.0),
            hips: pitch(5.0),
            spine: pitch(9.0),
            head: pitch(17.0),
            ..style
        }
    } else {
        Style {
            back: 0.09 * bow,
            hips: pitch(17.0),
            // His shoulder follows the raised arm.
            spine: Turn::new(13.0 * hump(beat, 33.0, 39.4, 1.2), 26.0 * bow, 0.0),
            head: pitch(34.0),
            ..style
        }
    };
    let mut pose = own.pose(beat, &style);
    for (side, left) in [(&mut pose.left, true), (&mut pose.right, false)] {
        side.hand = side.hand.mix(FRONT, ease(meets(beat, left)));
    }
    pose
}

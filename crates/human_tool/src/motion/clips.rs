//! The motions of the package `human.motion`.
//!
//! Each motion is a function of the part of the loop that has passed, from 0 to 1. All waves
//! have a whole number of turns in the loop and all key poses close it, so no loop has a seam.
use super::{
    body::{Arm, Foot, Hand, Mix, Pose, Shoulder, Side, Turn},
    dance,
};
use human_core::{Vec3, reach::Hold};
use std::f32::consts::TAU;

/// One clip: its name, its length, and the pose at each part of it.
pub struct Motion {
    pub name: &'static str,
    pub seconds: f32,
    /// Keys in a second. People at ease have no detail that needs more than 20, and a turn of a
    /// dancer needs 60 to keep the feet in their places.
    pub keys: f32,
    pub pose: fn(f32) -> Pose,
    /// When the hands hold those of a partner.
    pub holds: fn() -> Vec<Hold>,
}

pub const MOTIONS: &[Motion] = &[
    motion("Stand_Relaxed_Loop", 10.0, |at| alive(at, 3, MAN)),
    motion("Stand_Relaxed_F_Loop", 10.0, |at| alive(at, 3, WOMAN)),
    motion("Stand_Shift_Loop", 12.0, |at| shift(at, MAN, MAN_SHIFTED)),
    motion("Stand_Shift_F_Loop", 12.0, |at| {
        shift(at, WOMAN, WOMAN_SHIFTED)
    }),
    motion("Stand_Belt_Loop", 10.0, |at| alive(at, 3, at_the_belt(MAN))),
    motion("Stand_Belt_F_Loop", 10.0, |at| {
        alive(at, 3, at_the_belt(WOMAN))
    }),
    motion("Stand_Crossed_Loop", 10.0, |at| crossed(at, MAN, 0.0)),
    motion("Stand_Crossed_F_Loop", 10.0, |at| crossed(at, WOMAN, 0.035)),
    motion("Listen_Loop", 10.0, |at| listen(at, MAN)),
    motion("Listen_F_Loop", 10.0, |at| listen(at, WOMAN)),
    motion("Talk_Loop", 11.0, |at| talk(at, MAN)),
    motion("Talk_F_Loop", 11.0, |at| talk(at, WOMAN)),
    dancing(
        "Couple_Dance_Loop",
        dance::SECONDS,
        dance::man,
        dance::man_holds,
    ),
    dancing(
        "Couple_Dance_F_Loop",
        dance::SECONDS,
        dance::woman,
        dance::woman_holds,
    ),
];

const fn motion(name: &'static str, seconds: f32, pose: fn(f32) -> Pose) -> Motion {
    Motion {
        name,
        seconds,
        keys: 20.0,
        pose,
        holds: Vec::new,
    }
}

const fn dancing(
    name: &'static str,
    seconds: f32,
    pose: fn(f32) -> Pose,
    holds: fn() -> Vec<Hold>,
) -> Motion {
    Motion {
        keys: 60.0,
        holds,
        ..motion(name, seconds, pose)
    }
}

/// A wave with a whole number of turns in the loop.
fn wave(at: f32, turns: u32, start: f32) -> f32 {
    ((at * turns as f32 + start) * TAU).sin()
}

/// Slow, irregular motion from -1 to 1 that closes with the loop. Each `line` moves on its own.
fn drift(at: f32, line: u32) -> f32 {
    let start = |k: u32| ((line * 7 + k * 13) % 29) as f32 / 29.0;
    0.52 * wave(at, 1, start(1)) + 0.31 * wave(at, 2, start(2)) + 0.17 * wave(at, 3, start(3))
}

/// A rise and a fall around one moment of the loop.
fn pulse(at: f32, middle: f32, half: f32) -> f32 {
    let away = ((at - middle + 0.5).rem_euclid(1.0) - 0.5) / half;
    let near = 1.0 - away.abs().min(1.0);
    ease(near)
}

/// From 0 to 1 without a jerk at either end.
pub(super) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (10.0 - 15.0 * t + 6.0 * t * t)
}

/// Breath: in for a third of the time, out for the rest, with a short rest at the end.
fn breath(at: f32, turns: u32) -> f32 {
    let phase = (at * turns as f32).rem_euclid(1.0);
    ease(phase / 0.40) * (1.0 - ease((phase - 0.42) / 0.50))
}

/// What a living body does when it stands: it breathes, and its weight never rests.
fn alive(at: f32, breaths: u32, mut pose: Pose) -> Pose {
    let air = breath(at, breaths);
    pose.shift += Vec3::new(
        0.006 * drift(at, 1),
        0.002 * air - 0.001,
        0.005 * drift(at, 2),
    );
    pose.hips.yaw += 0.9 * drift(at, 3);
    pose.hips.roll += 0.4 * drift(at, 1);
    pose.spine.pitch += -1.1 * air + 0.5 * drift(at, 4);
    pose.spine.roll += -0.5 * drift(at, 1);
    pose.spine.yaw += 0.7 * drift(at, 5);
    pose.head.yaw += 2.2 * drift(at, 6);
    pose.head.pitch += 0.4 * air + 0.8 * drift(at, 7);
    pose.head.roll += 0.7 * drift(at, 8);
    for (side, line) in [(&mut pose.left, 9), (&mut pose.right, 13)] {
        side.shoulder.up += 1.3 * air;
        side.shoulder.front -= 0.6 * air;
        // The arms swing a little behind the chest.
        let swing = Vec3::new(0.003 * air, 0.0, 0.004 * drift(at - 0.03, line));
        side.arm.from_shoulder += swing * side.arm.hang;
        side.hand.flex += 1.5 * drift(at, line + 1);
        for (finger, curl) in side.hand.curl.iter_mut().enumerate() {
            *curl += 0.022 * drift(at, line + 2 + finger as u32 % 2);
        }
    }
    pose
}

/// A pose that the body holds from one part of the loop to another.
struct Key {
    from: f32,
    to: f32,
    pose: Pose,
}

/// Move through the poses of a loop. The hips lead, the chest and the head follow, and the arms
/// and the hands come last, so that no two parts start or stop at once.
fn through(at: f32, late: f32, keys: &[Key]) -> Pose {
    let pose = |delay: f32| {
        let at = (at - delay * late).rem_euclid(1.0);
        let last = keys.len() - 1;
        for (index, key) in keys.iter().enumerate() {
            if at < key.from {
                let before = &keys[if index == 0 { last } else { index - 1 }];
                let start = if index == 0 {
                    before.to - 1.0
                } else {
                    before.to
                };
                let share = ease((at - start) / (key.from - start));
                return before.pose.mix(key.pose, share);
            }
            if at <= key.to {
                return key.pose;
            }
        }
        let (before, key) = (&keys[last], &keys[0]);
        let share = ease((at - before.to) / (key.from + 1.0 - before.to));
        before.pose.mix(key.pose, share)
    };
    let [body, chest, head, arms, hands] = [0.0, 0.35, 0.55, 0.75, 1.0].map(pose);
    let side = |own: &Side, chest: &Side, arms: &Side, hands: &Side| Side {
        shoulder: chest.shoulder,
        arm: arms.arm,
        hand: hands.hand,
        foot: own.foot,
    };
    Pose {
        place: body.place,
        face: body.face,
        shift: body.shift,
        hips: body.hips,
        spine: chest.spine,
        head: head.head,
        left: side(&body.left, &chest.left, &arms.left, &hands.left),
        right: side(&body.right, &chest.right, &arms.right, &hands.right),
    }
}

/// The hand of an arm that hangs: each finger bends a little more than the one before it, and the thumb
/// lies beside the index finger. So the hand lies flat on the thigh.
pub(super) const fn loose(curl: f32) -> Hand {
    Hand {
        pronation: 30.0,
        flex: -2.0,
        tilt: 0.0,
        curl: [curl * 0.72, curl, curl * 1.16, curl * 1.28],
        spread: 3.0,
        thumb: 0.30,
        across: 0.15,
    }
}

/// An arm that hangs from the shoulder, a little bent. The elbow points back, and out by `elbow` degrees.
pub(super) const fn hanging(out: f32, front: f32, bend: f32, elbow: f32) -> Arm {
    Arm {
        hang: 1.0,
        from_shoulder: Vec3::new(out, bend - 0.545, front),
        rest: 0.0,
        from_hips: Vec3::ZERO,
        show: 0.0,
        from_chest: Vec3::ZERO,
        grasp: 0.0,
        point: Vec3::ZERO,
        elbow,
    }
}

/// A hand at the hips: the place of its wrist from the middle of the pelvis.
pub(super) const fn at_hips(out: f32, up: f32, front: f32, elbow: f32) -> Arm {
    Arm {
        hang: 0.0,
        from_shoulder: Vec3::ZERO,
        rest: 1.0,
        from_hips: Vec3::new(out, up, front),
        show: 0.0,
        from_chest: Vec3::ZERO,
        grasp: 0.0,
        point: Vec3::ZERO,
        elbow,
    }
}

/// A hand before the chest: the place of its wrist from the lower end of the neck.
pub(super) const fn at_chest(out: f32, up: f32, front: f32, elbow: f32) -> Arm {
    Arm {
        hang: 0.0,
        from_shoulder: Vec3::ZERO,
        rest: 0.0,
        from_hips: Vec3::ZERO,
        show: 1.0,
        from_chest: Vec3::new(out, up, front),
        grasp: 0.0,
        point: Vec3::ZERO,
        elbow,
    }
}

/// A hand by the turn of its forearm and the bend of its wrist, with loose fingers.
pub(super) const fn hand(pronation: f32, flex: f32, tilt: f32, curl: f32) -> Hand {
    Hand {
        pronation,
        flex,
        tilt,
        thumb: 0.35,
        across: 0.45,
        ..loose(curl)
    }
}

const fn foot(out: f32, front: f32, yaw: f32, knee: f32) -> Foot {
    Foot {
        out,
        front,
        yaw,
        up: 0.0,
        heel: 0.0,
        knee,
    }
}

pub(super) const fn shoulder(up: f32, front: f32) -> Shoulder {
    Shoulder { up, front }
}

/// A man at ease. His hips lie over the right leg and his shoulders lean back against them. The
/// left knee is loose, its foot points out, and the left hand lies on the front of that thigh.
const MAN: Pose = Pose {
    place: Vec3::ZERO,
    face: 0.0,
    shift: Vec3::new(-0.088, -0.022, 0.010),
    hips: Turn::new(8.0, 1.5, -8.0),
    spine: Turn::new(-7.0, -1.0, 13.0),
    head: Turn::new(8.0, 1.5, -3.0),
    left: Side {
        shoulder: shoulder(1.0, 0.0),
        arm: hanging(0.050, 0.085, 0.023, 14.0),
        hand: loose(0.30),
        foot: foot(0.098, 0.085, 32.0, 10.0),
    },
    right: Side {
        shoulder: shoulder(0.0, 1.0),
        arm: hanging(0.048, 0.022, 0.012, 12.0),
        hand: loose(0.34),
        foot: foot(0.075, -0.020, 12.0, 0.0),
    },
};

/// A woman at ease. Her hips lie over the left leg, and the right knee turns to the other one.
const WOMAN: Pose = Pose {
    place: Vec3::ZERO,
    face: 0.0,
    shift: Vec3::new(0.080, -0.024, 0.010),
    hips: Turn::new(-8.0, 0.5, 9.0),
    spine: Turn::new(7.0, -1.0, -13.5),
    head: Turn::new(-7.0, 1.0, 3.5),
    left: Side {
        shoulder: shoulder(0.0, 0.0),
        arm: hanging(0.045, -0.030, 0.010, 8.0),
        hand: loose(0.24),
        foot: foot(0.050, -0.010, 10.0, 0.0),
    },
    right: Side {
        shoulder: shoulder(1.0, 0.0),
        arm: hanging(0.050, -0.010, 0.011, 8.0),
        hand: loose(0.27),
        foot: foot(0.075, 0.085, 30.0, -10.0),
    },
};

/// The same people with the weight on the other leg. The feet stay where they are.
const MAN_SHIFTED: Pose = Pose {
    shift: Vec3::new(0.122, -0.026, 0.066),
    hips: Turn::new(-2.0, 1.5, 8.0),
    spine: Turn::new(3.0, -1.0, -13.0),
    head: Turn::new(-6.0, 1.0, 2.5),
    ..MAN
};
const WOMAN_SHIFTED: Pose = Pose {
    shift: Vec3::new(-0.086, -0.026, 0.066),
    hips: Turn::new(3.0, 0.5, -9.0),
    spine: Turn::new(-3.0, -1.0, 13.5),
    head: Turn::new(6.0, 0.5, -3.0),
    ..WOMAN
};

/// A human who changes the leg that carries the weight, and changes back.
fn shift(at: f32, first: Pose, second: Pose) -> Pose {
    let pose = through(
        at,
        0.05,
        &[
            Key {
                from: 0.0,
                to: 0.36,
                pose: first,
            },
            Key {
                from: 0.50,
                to: 0.86,
                pose: second,
            },
        ],
    );
    alive(at, 4, pose)
}

/// The left hand rests at the belt: the thumb is behind it and the fingers point down the hip.
fn at_the_belt(mut pose: Pose) -> Pose {
    pose.left.shoulder = shoulder(1.0, -1.0);
    pose.left.arm = at_hips(0.19, 0.150, 0.150, 62.0);
    pose.left.hand = Hand {
        thumb: 0.5,
        across: 0.1,
        ..hand(-16.0, 4.0, -12.0, 0.30)
    };
    pose.head.yaw += 3.0;
    pose
}

/// Arms crossed. The left forearm lies on the right one and its hand holds the other arm; the right
/// hand is tucked in. `low` moves both down, below the bust of a woman.
fn crossed(at: f32, mut pose: Pose, low: f32) -> Pose {
    pose.spine.pitch += 1.5;
    pose.left.shoulder = shoulder(1.0, 5.0);
    pose.right.shoulder = shoulder(1.0, 4.0);
    pose.left.arm = at_chest(-0.035, -0.225 - low, 0.205, 75.0);
    pose.left.hand = hand(-55.0, 30.0, 9.0, 0.44);
    pose.right.arm = at_chest(-0.030, -0.280 - low, 0.115, 72.0);
    pose.right.hand = hand(-40.0, 10.0, 6.0, 0.24);
    // Now and then the head turns, and the weight goes a little back.
    let look = pulse(at, 0.62, 0.20);
    pose.head.yaw -= 12.0 * look;
    pose.head.pitch += 2.0 * look;
    pose.shift.z -= 0.012 * pulse(at, 0.30, 0.24);
    alive(at, 3, pose)
}

/// A listener: the hands lie joined before the belt, the head leans to one side and nods.
fn listen(at: f32, mut pose: Pose) -> Pose {
    pose.left.shoulder = shoulder(-1.0, 3.0);
    pose.right.shoulder = shoulder(-1.0, 3.0);
    pose.left.arm = at_hips(0.075, 0.055, 0.245, 28.0);
    pose.left.hand = hand(18.0, 22.0, 4.0, 0.34);
    pose.right.arm = at_hips(0.045, 0.085, 0.265, 28.0);
    pose.right.hand = hand(24.0, 26.0, 2.0, 0.40);
    let nods = pulse(at, 0.22, 0.045) + 0.7 * pulse(at, 0.29, 0.045) + 0.8 * pulse(at, 0.71, 0.055);
    pose.head.pitch += 3.0 + 5.5 * nods;
    pose.head.roll += 4.5 + 3.0 * pulse(at, 0.50, 0.18);
    pose.head.yaw += 4.0 * pulse(at, 0.50, 0.22);
    // The listener leans to the speaker.
    pose.spine.pitch += 2.0 + 1.5 * pulse(at, 0.68, 0.24);
    pose.shift.z += 0.008 * pulse(at, 0.68, 0.24);
    alive(at, 3, pose)
}

/// A talk with both hands: they open, one of them marks the words, the other one shows aside.
fn talk(at: f32, base: Pose) -> Pose {
    let arms = |left: (Arm, Hand), right: (Arm, Hand)| {
        let mut pose = base;
        pose.left.shoulder = shoulder(-1.0, 2.0);
        pose.right.shoulder = shoulder(-1.0, 2.0);
        (pose.left.arm, pose.left.hand) = left;
        (pose.right.arm, pose.right.hand) = right;
        pose
    };
    let ready = |out: f32| {
        (
            at_chest(out, -0.43, 0.225, 26.0),
            hand(2.0, 10.0, 4.0, 0.34),
        )
    };
    let open = |out: f32| {
        (
            at_chest(out, -0.37, 0.265, 18.0),
            hand(-70.0, 4.0, 6.0, 0.20),
        )
    };
    let rest = arms(ready(0.17), ready(0.15));
    let mut wide = arms(open(0.265), open(0.255));
    wide.head.roll -= 3.0;
    wide.head.pitch -= 2.0;
    wide.spine.pitch -= 1.0;
    let mut mark = arms(
        ready(0.18),
        (
            at_chest(0.155, -0.29, 0.325, 20.0),
            hand(-14.0, 2.0, 14.0, 0.24),
        ),
    );
    mark.spine.yaw += 5.0;
    mark.spine.pitch += 2.5;
    mark.shift.z += 0.010;
    mark.head.pitch += 3.0;
    let mut aside = arms(
        (
            at_chest(0.345, -0.29, 0.225, 30.0),
            hand(-62.0, -8.0, 4.0, 0.16),
        ),
        ready(0.13),
    );
    aside.spine.yaw += 7.0;
    aside.head.yaw += 14.0;
    aside.head.roll += 2.0;
    let key = |from: f32, to: f32, pose: Pose| Key { from, to, pose };
    let mut pose = through(
        at,
        0.022,
        &[
            key(0.00, 0.05, rest),
            key(0.13, 0.22, wide),
            key(0.31, 0.47, mark),
            key(0.56, 0.61, rest),
            key(0.69, 0.79, aside),
            key(0.90, 1.00, rest),
        ],
    );
    // The hand that marks the words goes down with each of them, and the head goes with it.
    let words: f32 = [0.325, 0.375, 0.425, 0.46]
        .iter()
        .map(|word| pulse(at, *word, 0.024))
        .sum();
    pose.right.arm.from_chest.y -= 0.045 * words;
    pose.right.hand.tilt -= 9.0 * words;
    pose.head.pitch += 2.6 * words;
    // Speech keeps all of the body in small motion.
    let speech = 0.6 * wave(at, 13, 0.1) + 0.4 * wave(at, 19, 0.6);
    pose.head.pitch += 0.7 * speech;
    pose.head.yaw += 0.9 * wave(at, 8, 0.3);
    for (side, start) in [(&mut pose.left, 0.0), (&mut pose.right, 0.35)] {
        side.arm.from_chest += Vec3::new(
            0.004 * wave(at, 7, start),
            0.005 * wave(at, 12, start),
            0.005 * wave(at, 9, start + 0.2),
        );
    }
    alive(at, 4, pose)
}

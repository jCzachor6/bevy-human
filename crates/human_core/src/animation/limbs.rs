//! Elbows, knees and collar bones of an adapted clip move like those of a person.
use crate::{
    Quat, Vec3,
    rig::{FittedRig, UAL1_JOINT_NAMES},
};
use std::f64::consts::TAU;

/// The first and the second bone of each limb. Both bend about the X axis of their frames.
const LIMBS: [[&str; 2]; 4] = [
    ["upperarm_l", "lowerarm_l"],
    ["upperarm_r", "lowerarm_r"],
    ["thigh_l", "calf_l"],
    ["thigh_r", "calf_r"],
];
/// The roll of a limb follows the plane of its bend with this lag to both sides, in seconds.
const LAG: f64 = 0.10;
/// How much the roll of the source counts against the plane of a bent limb. It only decides for a
/// limb that is straight in the whole clip.
const SOURCE: f64 = 1e-4;
/// The widest turn of a bone of a limb from one sample to the next one, in radians.
const STEP: f32 = 0.35;
/// The part of the turn of an arm that its collar bone takes, below and above the arm of the
/// rest pose. The clips of the library lift the collar bones only for an arm over the head.
const SINK: f32 = 0.25;
const RISE: f32 = 0.12;

fn joint(name: &str) -> usize {
    let is = |joint: &&str| *joint == name;
    UAL1_JOINT_NAMES
        .iter()
        .position(is)
        .expect("a canonical joint")
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The times of a clip with more of them where a limb turns fast.
///
/// Each joint turns evenly from one sample to the next one. A limb that bends and rolls at once
/// then leaves the way of the source between both, by 7 degrees when it bends by 80. `rotation`
/// gives the source rotation of a joint at a time.
pub(super) fn finer(times: &[f32], rotation: impl Fn(usize, f32) -> Option<Quat>) -> Vec<f32> {
    let joints = LIMBS.map(|limb| limb.map(joint));
    let mut finer = Vec::with_capacity(times.len());
    for pair in times.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let turns = joints
            .as_flattened()
            .iter()
            .filter_map(|joint| Some(rotation(*joint, from)?.angle_between(rotation(*joint, to)?)));
        let parts = (turns.fold(0.0, f32::max) / STEP).ceil().max(1.0);
        finer.extend((0..parts as usize).map(|part| from + (to - from) * part as f32 / parts));
    }
    finer.extend(times.last());
    finer
}

/// Roll the bones of the limbs such that each elbow and each knee is a hinge.
///
/// The library bends a limb in any plane and gives the difference to the forearm or the calf as
/// a twist. On a body with an elbow and a kneecap, the crease then lies beside the bend. A person
/// rolls the upper arm and the thigh. The places of all joints and the turns of the hands and
/// the feet stay.
pub(super) fn hinge(times: &[f32], poses: &mut [Vec<Quat>]) {
    let Some((first, last)) = poses.first().zip(poses.last()) else {
        return;
    };
    // A loop has no ends: its last moments lie before the first ones.
    let closed = first
        .iter()
        .zip(last)
        .all(|(a, b)| a.dot(*b).abs() > 0.9999);
    for [upper, lower] in LIMBS.map(|limb| limb.map(joint)) {
        // The roll of the first bone that puts its X axis on the hinge. It counts more, the more
        // the limb is bent.
        let bends: Vec<[f64; 2]> = poses
            .iter()
            .map(|pose| {
                let across = (pose[upper] * Vec3::Y).cross(pose[lower] * Vec3::Y);
                let way = pose[upper].inverse() * across;
                let bent = smooth((across.length() - 0.08) / 0.30);
                [f64::from(-way.z).atan2(f64::from(way.x)), f64::from(bent)]
            })
            .collect();
        for (pose, roll) in poses.iter_mut().zip(rolls(times, &bends, closed)) {
            let (sin, cos) = roll.sin_cos();
            let hinge = pose[upper] * Vec3::new(cos as f32, 0.0, -sin as f32);
            for bone in [upper, lower] {
                let along = pose[bone] * Vec3::Y;
                if let Some(to) = hinge.reject_from_normalized(along).try_normalize() {
                    let turn = Quat::from_rotation_arc(pose[bone] * Vec3::X, to);
                    pose[bone] = (turn * pose[bone]).normalize();
                }
            }
        }
    }
}

/// The smoothest rolls that follow the bends of a limb. A bend is a roll with a weight.
///
/// The plane of a straight limb is unknown, and the bends before and after it can lie in opposite
/// planes. A mean of both flips somewhere, so the roll goes evenly from the one to the other. It has
/// the least sum of the squared distances to the bends and of the squared speeds.
fn rolls(times: &[f32], bends: &[[f64; 2]], closed: bool) -> Vec<f64> {
    // The last sample of a loop is the first one again.
    let count = if closed { bends.len() - 1 } else { bends.len() };
    // A plane is the same after a whole turn: take the turn next to the roll before it.
    let next_to = |roll: f64, near: f64| roll + ((near - roll) / TAU).round() * TAU;
    let mut near = 0.0;
    let mut targets = Vec::with_capacity(count);
    for [roll, weight] in &bends[..count] {
        let target = next_to(*roll, near);
        near += (target - near) * weight;
        targets.push(target);
    }
    // A limb that turns about itself in a loop ends some whole turns further.
    let first = bends[..count].iter().position(|[_, weight]| *weight > 0.5);
    let turns = first
        .filter(|_| closed)
        .map_or(0.0, |first| next_to(targets[first], near) - targets[first]);

    let step = |i: usize| f64::from(times[i + 1] - times[i]).max(1e-4);
    let (mut middle, mut sums) = (vec![0.0; count], vec![0.0; count]);
    let mut links = vec![0.0; count];
    for i in 0..bends.len() - 1 {
        let (next, over) = if i + 1 < count {
            (i + 1, 0.0)
        } else {
            (0, turns)
        };
        links[i] = LAG * LAG / step(i);
        middle[i] += links[i];
        middle[next] += links[i];
        sums[i] += links[i] * over;
        sums[next] -= links[i] * over;
        for at in [i, next] {
            let weight = bends[at][1] * step(i) * 0.5;
            middle[at] += weight + SOURCE * step(i) * 0.5;
            sums[at] += weight * targets[at];
        }
    }
    let mut rolls = if closed && count > 2 {
        // The first and the last sample are neighbours too. Take that link out, and put its part
        // into the result afterwards.
        let link = links[count - 1];
        middle[0] -= link;
        middle[count - 1] -= link;
        let mut ends = vec![0.0; count];
        (ends[0], ends[count - 1]) = (1.0, -1.0);
        let mut rolls = chain(&middle, &links, sums);
        let ends = chain(&middle, &links, ends);
        let across = |values: &[f64]| values[0] - values[count - 1];
        let share = link * across(&rolls) / (1.0 + link * across(&ends));
        for (roll, end) in rolls.iter_mut().zip(ends) {
            *roll -= share * end;
        }
        rolls
    } else {
        chain(&middle, &links, sums)
    };
    if closed {
        rolls.push(rolls[0] + turns);
    }
    rolls
}

/// Solve a chain of equations: each value has a middle factor and is linked to the next one.
fn chain(middle: &[f64], links: &[f64], mut sums: Vec<f64>) -> Vec<f64> {
    let mut factors = middle.to_vec();
    for i in 1..sums.len() {
        let share = links[i - 1] / factors[i - 1];
        factors[i] -= share * links[i - 1];
        sums[i] += share * sums[i - 1];
    }
    for i in (0..sums.len()).rev() {
        if i + 1 < sums.len() {
            sums[i] += links[i] * sums[i + 1];
        }
        sums[i] /= factors[i];
    }
    sums
}

/// The collar bones of a body follow its arms.
///
/// The arms of the rest pose stand off, so its shoulders are a little raised. When only the
/// arms sink, a shelf stays where the shoulder should slope from the neck to the arm.
pub(super) struct Shoulders {
    /// The frame of the chest at rest.
    chest: Quat,
    /// How far each arm stands off at rest: the cosine and the sine of its angle from below.
    arms: [[f32; 2]; 2],
}

impl Shoulders {
    pub const JOINTS: [&str; 2] = ["clavicle_l", "clavicle_r"];

    pub fn new(rig: &FittedRig) -> Self {
        let place = |name: &str| rig.rest_globals[joint(name)].w_axis.truncate();
        Self {
            chest: Quat::from_mat4(&rig.rest_globals[joint("spine_03")]).normalize(),
            arms: ["l", "r"].map(|side| {
                let elbow = place(&format!("lowerarm_{side}"));
                angle(elbow - place(&format!("upperarm_{side}")))
            }),
        }
    }

    /// The turn of a collar bone that the arm asks for, in model space.
    pub fn follow(&self, side: usize, chest: Quat, arm: Vec3) -> Quat {
        let turn = chest * self.chest.inverse();
        let [cos, sin] = angle(turn.inverse() * arm);
        let [rest_cos, rest_sin] = self.arms[side];
        // Half of the angle between both, about the axis to the front.
        let cosine = cos * rest_cos + sin * rest_sin;
        let sine = sin * rest_cos - cos * rest_sin;
        let half = ((1.0 + cosine) * 0.5).max(1e-6).sqrt();
        let share = if sine < 0.0 { SINK } else { RISE };
        let outward = if side == 0 { 1.0 } else { -1.0 };
        let way = Quat::from_xyzw(
            0.0,
            0.0,
            outward * share * sine / (2.0 * half),
            1.0 - share + share * half,
        );
        turn * way.normalize() * turn.inverse()
    }
}

/// The cosine and the sine of the angle between an arm and the line straight down.
fn angle(arm: Vec3) -> [f32; 2] {
    let cos = -arm.normalize_or_zero().y;
    [cos, (1.0 - cos * cos).max(0.0).sqrt()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arm at the side of the body whose forearm bends to the front, without any roll of the
    /// upper arm: the twist is in the forearm.
    fn arm(roll: f32, bend: f32) -> Vec<Quat> {
        let mut pose = vec![Quat::IDENTITY; UAL1_JOINT_NAMES.len()];
        let down = Quat::from_rotation_z(std::f32::consts::PI);
        pose[joint("upperarm_l")] = down * Quat::from_rotation_y(roll);
        pose[joint("lowerarm_l")] =
            Quat::from_rotation_x(-bend) * down * Quat::from_rotation_y(-roll);
        pose
    }

    #[test]
    fn the_roll_of_an_arm_puts_its_elbow_into_the_plane_of_the_bend() {
        let times: Vec<f32> = (0..30).map(|i| i as f32 / 30.0).collect();
        // The elbow gets straight for a moment.
        let bend = |time: f32| 0.9 * (time - 0.5).abs() * 2.0;
        let before: Vec<_> = times.iter().map(|time| arm(0.7, bend(*time))).collect();
        let mut after = before.clone();
        hinge(&times, &mut after);
        let [upper, lower] = [joint("upperarm_l"), joint("lowerarm_l")];
        for (old, new) in before.iter().zip(&after) {
            for bone in [upper, lower] {
                let way = |pose: &Vec<Quat>| pose[bone] * Vec3::Y;
                assert!(way(old).distance(way(new)) < 1e-5);
                assert!((new[bone] * Vec3::X).cross(Vec3::X).length() < 1e-3);
            }
        }
    }

    #[test]
    fn a_straight_limb_rolls_evenly_from_one_bend_to_the_opposite_one() {
        let times: Vec<f32> = (0..=30).map(|i| i as f32 / 30.0).collect();
        // Bent, straight for a third of a second, and bent in nearly the opposite plane.
        let bends: Vec<[f64; 2]> = (0..=30)
            .map(|i| match i {
                0..=10 => [0.2, 1.0],
                11..=20 => [-1.0, 0.0],
                _ => [0.2 + 3.0, 1.0],
            })
            .collect();
        let rolls = rolls(&times, &bends, false);
        assert!((rolls[0] - 0.2).abs() < 0.05 && (rolls[30] - 3.2).abs() < 0.05);
        for pair in rolls.windows(2) {
            let step = pair[1] - pair[0];
            assert!((0.0..3.0 / 10.0).contains(&step), "{step} in one sample");
        }
    }

    #[test]
    fn the_rolls_of_a_loop_close_also_after_a_whole_turn() {
        let times: Vec<f32> = (0..=40).map(|i| i as f32 / 40.0).collect();
        for turns in [0.0, 1.0, -1.0] {
            let bends: Vec<[f64; 2]> = (0..=40)
                .map(|i| {
                    let part = f64::from(i) / 40.0;
                    let roll = turns * TAU * part + 0.3 * (TAU * part).sin();
                    // The plane is known only up to a whole turn, and not everywhere.
                    [roll - (roll / TAU).round() * TAU, f64::from(i % 5 != 0)]
                })
                .collect();
            let rolls = rolls(&times, &bends, true);
            assert!((rolls[40] - rolls[0] - turns * TAU).abs() < 1e-9);
            let steps: Vec<f64> = rolls.windows(2).map(|pair| pair[1] - pair[0]).collect();
            let fastest = steps.iter().fold(0.0f64, |most, step| most.max(step.abs()));
            assert!(fastest < 0.25, "{fastest} rad in one sample");
            assert!((steps[0] - steps[39]).abs() < 0.05, "a jerk at the seam");
        }
    }

    #[test]
    fn a_clip_gets_more_samples_only_where_a_limb_turns_fast() {
        let elbow = joint("lowerarm_r");
        let turn = |index: usize, time: f32| {
            (index == elbow).then(|| Quat::from_rotation_x(0.1 * time + (time - 1.0).max(0.0)))
        };
        assert_eq!(
            finer(&[0.0, 0.5, 1.0, 2.0], turn),
            [0.0, 0.5, 1.0, 1.25, 1.5, 1.75, 2.0]
        );
        assert_eq!(finer(&[0.7], turn), [0.7]);
    }

    #[test]
    fn the_collar_bones_sink_with_the_arms_and_rise_less() {
        let away = |degrees: f32, side: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Vec3::new(side * sin, -cos, 0.0)
        };
        let shoulders = Shoulders {
            chest: Quat::IDENTITY,
            arms: [angle(away(41.0, 1.0)), angle(away(41.0, -1.0))],
        };
        // A chest that turns carries the turn of its collar bones with it.
        let chest = Quat::from_rotation_y(0.8);
        for (side, sign) in [(0, 1.0), (1, -1.0)] {
            for (degrees, expected) in [(41.0, 0.0), (11.0, -30.0 * SINK), (90.0, 49.0 * RISE)] {
                let turn = shoulders.follow(side, chest, chest * away(degrees, sign));
                let own = chest.inverse() * turn * chest;
                let angle = 2.0 * (own.z / own.w).atan() * sign;
                assert!((angle.to_degrees() - expected).abs() < 0.4, "{degrees}");
                assert!(own.x.abs() + own.y.abs() < 1e-6);
            }
        }
    }
}

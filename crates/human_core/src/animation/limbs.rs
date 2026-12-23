//! Elbows, knees and collar bones of an adapted clip move like those of a person.
use crate::{
    Quat, Vec3,
    rig::{FittedRig, UAL1_JOINT_NAMES},
};

/// The first and the second bone of each limb. Both bend about the X axis of their frames.
const LIMBS: [[&str; 2]; 4] = [
    ["upperarm_l", "lowerarm_l"],
    ["upperarm_r", "lowerarm_r"],
    ["thigh_l", "calf_l"],
    ["thigh_r", "calf_r"],
];
/// The way of a hinge is blurred over this time, in seconds. So a straight limb keeps the roll
/// of the moments in which it is bent.
const BLUR: f32 = 0.35;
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
    let length = times[times.len() - 1] - times[0];
    for [upper, lower] in LIMBS.map(|limb| limb.map(joint)) {
        // The hinge as seen from the frame of the first bone, X and Z. It counts more, the more
        // the limb is bent.
        let ways: Vec<[f32; 2]> = poses
            .iter()
            .map(|pose| {
                let across = (pose[upper] * Vec3::Y).cross(pose[lower] * Vec3::Y);
                let bent = smooth((across.length() - 0.08) / 0.30);
                let way = pose[upper].inverse() * across.normalize_or_zero() * bent;
                [way.x, way.z]
            })
            .collect();
        for (pose, time) in poses.iter_mut().zip(times) {
            // A limb that is always straight keeps the roll of the source.
            let mut way = Vec3::X * 0.005;
            for ([x, z], other) in ways.iter().zip(times) {
                let mut away = (other - time).abs();
                if closed {
                    away = away.min(length - away);
                }
                let near = 1.0 - (away / BLUR).min(1.0).powi(2);
                way += Vec3::new(*x, 0.0, *z) * (near * near);
            }
            let hinge = pose[upper] * way;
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

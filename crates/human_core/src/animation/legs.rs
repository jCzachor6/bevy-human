//! The legs of an adapted clip. Two bodies have other proportions of thigh and calf, other
//! ankles and other hips, so copied leg rotations put the feet somewhere near their places:
//! they slide, float or sink. Here the ball of each foot takes the scaled path of that of the
//! source, and hip and knee follow. A foot that stands still in the source stands still on each
//! body, also while it rolls or turns on its ball, and a sole on the ground is on the ground. A foot
//! that points away from the ground, as in a crawl, takes the path of the ankle.
use super::animation_error;
use crate::{
    HumanResult, Quat, Vec3,
    profile::ual1::PELVIS_INDEX,
    rig::{FittedRig, LocalTransform, Ual1Profile},
};
use glam::Mat3;

/// Thigh, calf and foot of each side.
const LEGS: [[usize; 3]; 2] = [[55, 56, 57], [60, 61, 62]];
/// A leg gets no straighter than this part of its length. The knee of a leg at its full
/// length moves by centimetres when the hip moves by a millimetre.
const REACH: f32 = 0.9995;
/// The hips go down by no more than this for a foot out of reach, on the source body.
const DROP: f32 = 0.05;
/// The ball leads a foot whose sole looks down by more than this (the cosine of 55 degrees), and the
/// ankle one whose sole looks to the side. The feet of two bodies have other lengths, so the ball of a
/// foot that points along a straight leg can be out of reach. The ankle never is.
const FLAT: f32 = 0.57;

pub(super) struct Legs {
    /// The length of the legs of the body in units of the legs of the source.
    pub scale: f32,
    sides: [Leg; 2],
    /// The middle of the hips of the body from its pelvis joint, in the frame of that joint.
    middle: Vec3,
}

struct Leg {
    joints: [usize; 3],
    thigh: f32,
    calf: f32,
    /// The hip of the source in its rest pose.
    source_hip: Vec3,
    /// The hip of the body when it stands like the source in its rest pose.
    hip: Vec3,
    /// The frame of the foot of the source in its rest pose.
    source_foot: Quat,
    /// By how much the way from the ankle to the ground below the ball is longer on the scaled
    /// source than on the body. The ankles of two bodies lie several centimeters apart in the same sole.
    ball: Vec3,
}

/// The hips and the feet of a source pose, relative to its root and turned back with it.
pub(super) struct Steps {
    hips: Vec3,
    /// The place of each ankle, and the direction of the foot.
    feet: [(Vec3, Quat); 2],
    /// The turn of the root from its rest pose. The root of the body has the same.
    root: Quat,
}

impl Steps {
    pub fn new(rest_root: Quat, rotations: &[Quat], places: &[Vec3]) -> Self {
        let root = (rotations[0] * rest_root.inverse()).normalize();
        let local = |point: Vec3| root.inverse() * (point - places[0]);
        let [left, right] = LEGS;
        Self {
            hips: local((places[left[0]] + places[right[0]]) * 0.5),
            feet: [left, right]
                .map(|leg| (local(places[leg[2]]), root.inverse() * rotations[leg[2]])),
            root,
        }
    }
}

impl Legs {
    pub fn new(profile: &Ual1Profile, rig: &FittedRig) -> HumanResult<Self> {
        let source = |joint: usize| profile.source_rest_global[joint].w_axis.truncate();
        let target = |joint: usize| rig.rest_globals[joint].w_axis.truncate();
        let bones = |at: &dyn Fn(usize) -> Vec3, [hip, knee, ankle]: [usize; 3]| {
            [at(hip).distance(at(knee)), at(knee).distance(at(ankle))]
        };
        let length = |at: &dyn Fn(usize) -> Vec3| -> f32 {
            LEGS.iter().flat_map(|leg| bones(at, *leg)).sum()
        };
        let scale = length(&target) / length(&source);
        if !scale.is_finite() || !(0.05..=20.0).contains(&scale) {
            return Err(animation_error("the fitted legs have no usable length"));
        }
        let sides = LEGS.map(|joints| {
            let [hip, _, ankle] = joints;
            let [thigh, calf] = bones(&target, joints);
            // Both soles are on the ground in the rest poses.
            let height = target(ankle).y + (source(hip).y - source(ankle).y) * scale;
            // From an ankle to the ground below the ball. The next joint after the ankle is the ball.
            let sole =
                |at: &dyn Fn(usize) -> Vec3| (at(ankle + 1) - at(ankle)).with_y(-at(ankle).y);
            let ball = sole(&source) * scale - sole(&target);
            Leg {
                joints,
                thigh,
                calf,
                source_hip: source(hip),
                hip: target(hip).with_y(height),
                source_foot: Quat::from_mat4(&profile.source_rest_global[ankle]).normalize(),
                ball,
            }
        });
        let middle = (target(LEGS[0][0]) + target(LEGS[1][0])) * 0.5;
        Ok(Self {
            scale,
            sides,
            middle: rig.rest_globals[PELVIS_INDEX]
                .inverse()
                .transform_point3(middle),
        })
    }

    /// Put the hips and the feet of a pose where the source has them. The pelvis joint lies
    /// elsewhere between the hips of the two bodies, so the middle of the hips takes the path.
    pub fn plant(&self, steps: &Steps, local: &mut [LocalTransform]) {
        let root = local[0];
        let pelvis_turn = root.rotation * local[PELVIS_INDEX].rotation;
        let [left, right] = &self.sides;
        let source = (left.source_hip + right.source_hip) * 0.5;
        let hips = (left.hip + right.hip) * 0.5 + (steps.hips - source) * self.scale;
        // The root is the origin of all points here.
        let mut pelvis = steps.root * hips - pelvis_turn * self.middle;
        let mut ways = [Vec3::ZERO; 2];
        let mut drop = 0.0f32;
        for ((leg, (ankle, foot)), way) in self.sides.iter().zip(steps.feet).zip(&mut ways) {
            let hip = pelvis + pelvis_turn * local[leg.joints[0]].translation;
            // Where the ankle has to be for the ball to be in its place.
            let tilt = foot * leg.source_foot.inverse();
            let flat = ((tilt * Vec3::Y).y / FLAT).clamp(0.0, 1.0);
            let turned = (tilt * leg.ball - leg.ball) * (flat * flat * (3.0 - 2.0 * flat));
            let place = leg.hip + (ankle - leg.source_hip) * self.scale + turned;
            *way = steps.root * place - hip;
            // Wider hips need longer legs for the same step. The hips go down when a foot
            // under them is out of reach.
            let reach = (leg.thigh + leg.calf) * REACH;
            let across = way.with_y(0.0).length_squared();
            if way.length() > reach && way.y < 0.0 && across < reach * reach {
                drop = drop.max(-way.y - (reach * reach - across).sqrt());
            }
        }
        let drop = Vec3::Y * drop.min(DROP * self.scale);
        pelvis -= drop;
        local[PELVIS_INDEX].translation = root.rotation.inverse() * pelvis;
        for (leg, way) in self.sides.iter().zip(ways) {
            let [thigh, calf, foot] = leg.joints;
            let away = way + drop;
            let old = [
                pelvis_turn * local[thigh].rotation,
                pelvis_turn * local[thigh].rotation * local[calf].rotation,
            ];
            let sole = old[1] * local[foot].rotation;
            let bones = [
                old[0] * local[calf].translation.normalize_or_zero(),
                old[1] * local[foot].translation.normalize_or_zero(),
            ];
            let Some(turns) = bend(away, [leg.thigh, leg.calf], bones, old[0] * Vec3::X) else {
                continue;
            };
            let [upper, lower] = [turns[0] * old[0], turns[1] * old[1]];
            local[thigh].rotation = (pelvis_turn.inverse() * upper).normalize();
            local[calf].rotation = (upper.inverse() * lower).normalize();
            local[foot].rotation = (lower.inverse() * sole).normalize();
        }
    }
}

/// The turns of two bones that bring their end to `away` from their start. Both bend about
/// `hinge`, which lies across both of them. `None` when the hinge points along the way.
pub(crate) fn bend(
    away: Vec3,
    [a, b]: [f32; 2],
    [u, l]: [Vec3; 2],
    hinge: Vec3,
) -> Option<[Quat; 2]> {
    let distance = away.length().clamp((a - b).abs() * 1.001, (a + b) * REACH);
    let line = away.try_normalize()?;
    let side = hinge.reject_from_normalized(line).try_normalize()?;
    // The law of cosines gives the angle of each bone to the line.
    let part = |own: f32, other: f32| {
        let cos = (own * own + distance * distance - other * other) / (2.0 * own * distance);
        let cos = cos.clamp(-1.0, 1.0);
        (cos, (1.0 - cos * cos).max(0.0).sqrt())
    };
    let forward = side.cross(line);
    let (cos, sin) = part(a, b);
    let upper = line * cos - forward * sin;
    let (cos, sin) = part(b, a);
    let lower = line * cos + forward * sin;
    let frame = |bone: Vec3, axis: Vec3| -> Option<Mat3> {
        let axis = axis.reject_from_normalized(bone).try_normalize()?;
        Some(Mat3::from_cols(bone, axis, bone.cross(axis)))
    };
    let turn = |from: Vec3, to: Vec3| -> Option<Quat> {
        Some(Quat::from_mat3(&(frame(to, side)? * frame(from, hinge)?.transpose())).normalize())
    };
    Some([turn(u, upper)?, turn(l, lower)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bones_reach_a_point_and_bend_in_their_plane() {
        let hinge = Vec3::X;
        let bones = [0.42f32, 0.40];
        // A knee bends its calf backwards, about +X.
        for angle in [0.0f32, 0.01, 0.4, 1.4] {
            let u = Vec3::NEG_Y;
            let l = Quat::from_rotation_x(angle) * u;
            for away in [
                Vec3::new(0.05, -0.7, 0.1),
                Vec3::new(-0.1, -0.5, -0.2),
                Vec3::new(0.0, -0.815, 0.0),
            ] {
                let [upper, lower] = bend(away, bones, [u, l], hinge).unwrap();
                let (upper, lower) = (upper * u * bones[0], lower * l * bones[1]);
                assert!((upper + lower - away).length() < 1e-5, "{angle} {away}");
                // The knee points forward.
                assert!(upper.z > away.z * 0.5);
                assert!((upper.cross(lower)).dot(hinge) > 0.0);
            }
        }
        // Out of reach: the leg points there and stays a little bent.
        let [upper, lower] = bend(Vec3::NEG_Y * 2.0, bones, [Vec3::NEG_Y; 2], hinge).unwrap();
        let end = upper * Vec3::NEG_Y * bones[0] + lower * Vec3::NEG_Y * bones[1];
        assert!(end.normalize().dot(Vec3::NEG_Y) > 0.99999);
        assert!((end.length() - 0.82 * REACH).abs() < 1e-4);
    }
}

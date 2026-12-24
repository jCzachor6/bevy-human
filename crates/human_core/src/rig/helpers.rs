//! Joints that only shape the skin.
//!
//! When the skin follows the joints of a clip alone, a turned wrist wrings like a cloth, a bent
//! knee folds flat and a seated hip loses a quarter of its flesh. A helper lies where such a
//! joint lies and takes a part of its turn, so the skin between both bones has a frame of its
//! own. No clip moves a helper: its transform follows from the joint that it helps. It is a joint like
//! all others for the skinning, so both skinning modes and an exported file give the same shape.
use super::{BoneDefinition, Influence, LocalTransform, UAL1_JOINT_NAMES, merge_weights};
use crate::{HumanResult, Mat4, Quat, Vec3};

/// What a helper of the UAL1 rig is, for the side `l` or `r`.
struct Plan {
    name: &'static str,
    /// The joint whose turn it shares.
    driver: &'static str,
    /// The part of the bend of the joint, and of its turn about a bone.
    bend: f32,
    twist: f32,
    /// The bone of the twist: that of the joint itself, or the one above it.
    own: bool,
}

const fn plan(name: &'static str, driver: &'static str, bend: f32, twist: f32, own: bool) -> Plan {
    Plan {
        name,
        driver,
        bend,
        twist,
        own,
    }
}

/// Half joints first: each takes the skin that both of its bones share. Then the twist joints,
/// which take the skin along a bone.
const HALVES: [Plan; 4] = [
    plan("shoulder", "upperarm", 0.5, 0.0, true),
    plan("elbow", "lowerarm", 0.5, 0.5, true),
    plan("hip", "thigh", 0.5, 0.1, true),
    plan("knee", "calf", 0.5, 0.5, true),
];
const TWISTS: [Plan; 6] = [
    plan("upperarm_twist_01", "upperarm", 1.0, 0.0, true),
    plan("upperarm_twist_02", "upperarm", 1.0, 0.5, true),
    plan("lowerarm_twist_01", "hand", 0.0, 0.5, false),
    plan("lowerarm_twist_02", "hand", 0.0, 1.0, false),
    plan("thigh_twist", "thigh", 1.0, 0.3, true),
    plan("calf_twist", "foot", 0.0, 0.6, false),
];

/// A bone whose skin follows several joints: from its joint to the one at its end, with the
/// places along the bone at which each joint has the skin for itself.
struct Bone {
    joint: &'static str,
    end: &'static str,
    stops: &'static [(f32, &'static str)],
}

const BONES: [Bone; 4] = [
    Bone {
        joint: "upperarm",
        end: "lowerarm",
        stops: &[
            (0.12, "upperarm_twist_01"),
            (0.52, "upperarm_twist_02"),
            (0.92, "upperarm"),
        ],
    },
    Bone {
        joint: "lowerarm",
        end: "hand",
        stops: &[
            (0.10, "lowerarm"),
            (0.52, "lowerarm_twist_01"),
            (0.95, "lowerarm_twist_02"),
        ],
    },
    Bone {
        joint: "thigh",
        end: "calf",
        stops: &[(0.10, "thigh_twist"), (0.75, "thigh")],
    },
    Bone {
        joint: "calf",
        end: "foot",
        stops: &[(0.25, "calf"), (0.80, "calf_twist")],
    },
];

/// A joint that follows another one. Both have the same parent and lie at the same place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Helper {
    /// The index of the helper among the bones of the rig.
    pub joint: usize,
    /// The index of the joint that it follows.
    pub driver: usize,
    bend: f32,
    twist: f32,
    /// The bone of the twist, in the frame of the parent.
    axis: Vec3,
    /// The rotation of the driver at rest.
    rest: Quat,
}

impl Helper {
    /// The part of the bend of its joint that the helper takes: 0 goes with the bone above the
    /// joint, and 1 with the bone below it.
    pub fn bend(&self) -> f32 {
        self.bend
    }

    /// The transform of the helper for a transform of its joint.
    pub fn follow(&self, driver: &LocalTransform) -> LocalTransform {
        let turn = short(driver.rotation * self.rest.inverse());
        let along = self.axis * turn.xyz().dot(self.axis);
        // Half a turn of the bend leaves no twist to see.
        let length = (along.length_squared() + turn.w * turn.w).sqrt();
        let twist = if length > 1e-4 {
            Quat::from_vec4(along.extend(turn.w) / length)
        } else {
            Quat::IDENTITY
        };
        let bend = short(turn * twist.inverse());
        LocalTransform {
            rotation: (part(bend, self.bend) * part(twist, self.twist) * self.rest).normalize(),
            ..*driver
        }
    }
}

fn short(turn: Quat) -> Quat {
    if turn.w < 0.0 { -turn } else { turn }
}

/// A part of a turn. A turn by half a circle has no short way, so the part fades to nothing
/// there instead of a jump from one side to the other.
fn part(turn: Quat, share: f32) -> Quat {
    if share == 0.0 || share == 1.0 {
        return if share == 0.0 { Quat::IDENTITY } else { turn };
    }
    let t = (turn.w / 0.15).clamp(0.0, 1.0);
    let share = share * t * t * (3.0 - 2.0 * t);
    Quat::from_vec4((turn.xyz() * share).extend(1.0 - share + share * turn.w)).normalize()
}

/// The helpers among the bones of a rig, in the order of their joints. A rig without them has
/// an empty list.
pub fn helpers<'a>(bones: impl Iterator<Item = (&'a str, LocalTransform)>) -> Vec<Helper> {
    let bones: Vec<_> = bones.collect();
    let index = |name: &str| bones.iter().position(|(bone, _)| *bone == name);
    let mut found = Vec::new();
    for side in ["l", "r"] {
        for plan in HALVES.iter().chain(&TWISTS) {
            let joint = index(&format!("{}_{side}", plan.name));
            let driver = index(&format!("{}_{side}", plan.driver));
            if let Some((joint, driver)) = joint.zip(driver) {
                let rest = bones[driver].1;
                let bone = if plan.own {
                    rest.rotation * Vec3::Y
                } else {
                    rest.translation
                };
                found.push(Helper {
                    joint,
                    driver,
                    bend: plan.bend,
                    twist: plan.twist,
                    axis: bone.normalize_or(Vec3::Y),
                    rest: rest.rotation,
                });
            }
        }
    }
    found.sort_by_key(|helper| helper.joint);
    found
}

/// Give a fitted UAL1 rig its helpers, and move the skin over to them.
pub(super) fn add(
    bones: &mut Vec<BoneDefinition>,
    rest_globals: &mut Vec<Mat4>,
    inverse_binds: &mut Vec<Mat4>,
    positions: &[Vec3],
    weights: &mut [Vec<Influence>],
) -> HumanResult<()> {
    let canonical = |name: &str, side: &str| {
        let is = |joint: &&str| {
            joint
                .strip_suffix(side)
                .is_some_and(|base| base.strip_suffix('_') == Some(name))
        };
        UAL1_JOINT_NAMES.iter().position(is)
    };
    // The joints at and below each joint of a limb.
    let below = |joint: usize, bones: &[BoneDefinition]| {
        let mut inside = vec![false; bones.len()];
        inside[joint] = true;
        for (index, bone) in bones.iter().enumerate() {
            if bone.parent.is_some_and(|parent| inside[parent as usize]) {
                inside[index] = true;
            }
        }
        inside
    };
    for side in ["l", "r"] {
        let first = bones.len();
        let mut halves = Vec::new();
        for (index, plan) in HALVES.iter().chain(&TWISTS).enumerate() {
            let Some(driver) = canonical(plan.driver, side) else {
                continue;
            };
            if index < HALVES.len() {
                halves.push((bones.len(), below(driver, bones)));
            }
            let source = &bones[driver];
            bones.push(BoneDefinition {
                name: format!("{}_{side}", plan.name),
                parent: source.parent,
                rest_local: source.rest_local,
                landmark_vertices: source.landmark_vertices.clone(),
            });
            rest_globals.push(rest_globals[driver]);
            inverse_binds.push(inverse_binds[driver]);
        }
        let named = |name: &str| {
            let own = format!("{name}_{side}");
            bones[first..]
                .iter()
                .position(|bone| bone.name == own)
                .map(|index| first + index)
                .or_else(|| canonical(name, side))
        };
        let runs: Vec<_> = BONES
            .iter()
            .filter_map(|bone| {
                let joint = canonical(bone.joint, side)?;
                let from = rest_globals[joint].w_axis.truncate();
                let way = rest_globals[canonical(bone.end, side)?].w_axis.truncate() - from;
                let stops: Option<Vec<_>> = bone
                    .stops
                    .iter()
                    .map(|(place, name)| Some((*place, named(name)?)))
                    .collect();
                Some((joint as u32, from, way / way.length_squared(), stops?))
            })
            .collect();
        for (vertex, (list, position)) in weights.iter_mut().zip(positions).enumerate() {
            let mut changed = false;
            for (half, inside) in &halves {
                let lower: f32 = list
                    .iter()
                    .filter(|own| inside.get(own.bone as usize).is_some_and(|inside| *inside))
                    .map(|own| own.weight)
                    .sum();
                let upper = 1.0 - lower;
                if lower < 1e-4 || upper < 1e-4 {
                    continue;
                }
                // The half joint has the skin in the middle for itself and none at both ends.
                let share = lower.min(upper);
                for own in list.iter_mut() {
                    let inside = inside.get(own.bone as usize).is_some_and(|inside| *inside);
                    own.weight *= 1.0 - share / if inside { lower } else { upper };
                }
                list.push(Influence {
                    bone: *half as u32,
                    weight: 2.0 * share,
                });
                changed = true;
            }
            for (joint, from, way, stops) in &runs {
                let Some(own) = list.iter().position(|own| own.bone == *joint) else {
                    continue;
                };
                let weight = std::mem::take(&mut list[own].weight);
                let place = (*position - *from).dot(*way);
                let last = stops.len() - 1;
                let next = stops
                    .iter()
                    .position(|(stop, _)| *stop > place)
                    .unwrap_or(last)
                    .max(1);
                let ((a, before), (b, after)) = (stops[next - 1], stops[next]);
                let t = ((place - a) / (b - a)).clamp(0.0, 1.0);
                let share = t * t * (3.0 - 2.0 * t);
                for (joint, share) in [(before, 1.0 - share), (after, share)] {
                    list.push(Influence {
                        bone: joint as u32,
                        weight: weight * share,
                    });
                }
                changed = true;
            }
            if changed {
                // A share that no eye can see only costs time.
                list.retain(|own| own.weight > 5e-4);
                *list = merge_weights(std::mem::take(list), vertex)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper(bend: f32, twist: f32) -> Helper {
        Helper {
            joint: 1,
            driver: 0,
            bend,
            twist,
            axis: Vec3::Y,
            rest: Quat::from_rotation_z(0.4),
        }
    }

    fn driven(turn: Quat, bend: f32, twist: f32) -> Quat {
        let helper = helper(bend, twist);
        let driver = LocalTransform {
            translation: Vec3::new(0.1, 0.2, 0.3),
            rotation: (turn * helper.rest).normalize(),
            scale: Vec3::ONE,
        };
        let own = helper.follow(&driver);
        assert_eq!(own.translation, driver.translation);
        own.rotation * helper.rest.inverse()
    }

    fn close(a: Quat, b: Quat) -> bool {
        a.dot(b).abs() > 1.0 - 1e-5
    }

    #[test]
    fn a_helper_takes_its_part_of_the_bend_and_of_the_twist() {
        let (bend, twist) = (Quat::from_rotation_x(1.2), Quat::from_rotation_y(-0.8));
        assert!(close(driven(bend * twist, 1.0, 1.0), bend * twist));
        assert!(close(driven(bend * twist, 0.0, 0.0), Quat::IDENTITY));
        assert!(close(driven(bend * twist, 1.0, 0.0), bend));
        assert!(close(driven(bend * twist, 0.0, 1.0), twist));
        assert!(close(
            driven(bend * twist, 0.5, 0.5),
            Quat::from_rotation_x(0.6) * Quat::from_rotation_y(-0.4)
        ));
    }

    #[test]
    fn a_turn_past_half_a_circle_does_not_jump() {
        let mut before = driven(Quat::from_rotation_y(2.6), 0.0, 0.5);
        for step in 1..=60 {
            let now = driven(Quat::from_rotation_y(2.6 + step as f32 * 0.02), 0.0, 0.5);
            assert!(before.angle_between(now) < 0.22, "{step}");
            before = now;
        }
    }
}

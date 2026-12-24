//! The soft parts of the body: the belly, the chest, the seat, the thighs, the upper arms, the
//! cheeks, and the flesh under the chin.
//!
//! Flesh follows the bone under it a little late. Each part has a joint of its own, which lies in the
//! middle of it and hangs on the joint that carries most of its skin. It takes a share of that
//! skin: all of it in the middle of the part, and nothing at the edge. A soft joint that nobody moves
//! goes with the joint above it, so it changes the shape of no pose. A host that moves it a few
//! millimeters moves the part, and the clothes over it too, because they take their weights from the
//! skin. `bevy_human` does so in each frame.
//!
//! The shares are fields on the base model in meters, as those of [`super::figure`]: `x` to the
//! left side of the character, `y` up and `z` forward.
use super::{
    MODEL,
    figure::{front, smooth},
};
use crate::{
    HumanResult, Mat4, Quat, Vec3,
    geometry::BaseModel,
    recipe::HumanRecipe,
    rig::{BoneDefinition, Influence, LocalTransform, merge_weights},
};

/// A soft part. All but the belly and the chin have one on each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftPart {
    Belly,
    Chest,
    Seat,
    Thigh,
    UpperArm,
    Cheek,
    Chin,
}

/// A joint of a soft part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoftJoint {
    pub part: SoftPart,
    /// The index among the bones of the rig.
    pub joint: usize,
}

struct Plan {
    part: SoftPart,
    name: &'static str,
    /// The joint that gives its skin, and hangs above. A `*` is the side.
    driver: &'static str,
    /// The names of the sides: that of the soft joint, that of the driver, and the sign of `x`.
    sides: &'static [(&'static str, &'static str, f32)],
}

const MIDDLE: &[(&str, &str, f32)] = &[("", "", 1.0)];
const LIMBS: &[(&str, &str, f32)] = &[("_l", "_l", 1.0), ("_r", "_r", -1.0)];
const FACE: &[(&str, &str, f32)] = &[("_l", ".L", 1.0), ("_r", ".R", -1.0)];

const fn plan(
    part: SoftPart,
    name: &'static str,
    driver: &'static str,
    sides: &'static [(&'static str, &'static str, f32)],
) -> Plan {
    Plan {
        part,
        name,
        driver,
        sides,
    }
}

const PLANS: [Plan; 7] = [
    plan(SoftPart::Belly, "soft_belly", "spine_01", MIDDLE),
    plan(SoftPart::Chest, "soft_chest", "breast", FACE),
    plan(SoftPart::Seat, "soft_seat", "hip", LIMBS),
    plan(SoftPart::Thigh, "soft_thigh", "thigh", LIMBS),
    plan(
        SoftPart::UpperArm,
        "soft_upperarm",
        "upperarm_twist_02",
        LIMBS,
    ),
    plan(SoftPart::Cheek, "soft_cheek", "jowl", LIMBS),
    plan(SoftPart::Chin, "soft_chin", "jaw", MIDDLE),
];

/// The heads of the bones of the left arm and leg on the base model.
const SHOULDER: Vec3 = Vec3::new(0.168, 0.525, 0.015);
const ELBOW: Vec3 = Vec3::new(0.313, 0.349, 0.013);
const HIP: Vec3 = Vec3::new(0.110, 0.049, 0.012);
const KNEE: Vec3 = Vec3::new(0.158, -0.369, 0.032);

/// 1 between two places, and 0 past the fades around them.
fn between(value: f32, [from, to]: [f32; 2], [before, after]: [f32; 2]) -> f32 {
    smooth((value - from + before) / before) * (1. - smooth((value - to) / after))
}

/// How much a place beside a bone lies on one side of it, from -1 to 1.
fn beside(p: Vec3, from: Vec3, to: Vec3, side: Vec3) -> f32 {
    let way = (to - from).normalize();
    let out = (p - from).reject_from_normalized(way);
    let side = side.reject_from_normalized(way);
    out.normalize_or_zero().dot(side.normalize())
}

/// The part of the skin of its driver that a soft joint takes at a place of the left side.
fn share(part: SoftPart, p: Vec3) -> f32 {
    match part {
        SoftPart::Belly => front(p),
        // The joints of the breasts have no other skin.
        SoftPart::Chest => 1.,
        SoftPart::Seat => {
            smooth((0.01 - p.z) / 0.07)
                * between(p.y, [-0.08, 0.05], [0.07, 0.11])
                * between(p.x, [0.05, 0.12], [0.07, 0.08])
        }
        // More on the inside and at the back than on the strong muscle in front.
        SoftPart::Thigh => {
            let soft = beside(p, HIP, KNEE, Vec3::new(-0.6, 0., -0.8));
            between(p.y, [-0.14, -0.14], [0.20, 0.12]) * (0.4 + 0.6 * smooth((soft + 0.5) / 1.1))
        }
        // The arms of the base stand off from the body, so their flesh hangs inward and down.
        SoftPart::UpperArm => {
            let soft = beside(p, SHOULDER, ELBOW, Vec3::new(-0.62, -0.51, -0.6));
            0.2 + 0.8 * smooth((soft + 0.4) / 1.1)
        }
        // The corner of the mouth stays.
        SoftPart::Cheek => {
            smooth((p.x - 0.022) / 0.018) * between(p.y, [0.652, 0.700], [0.012, 0.022])
        }
        // Behind the bone of the chin.
        SoftPart::Chin => {
            (1. - smooth((p.y - 0.628) / 0.018)) * between(p.z, [0.070, 0.112], [0.030, 0.030])
        }
    }
}

/// How much of a soft share a vertex can take. The fourth of its joints still has to count when a
/// vertex has four influences on the GPU, and a soft joint would push it out. So the parts leave out the
/// skin where many joints meet, such as the corners of the mouth in a smile.
fn room(list: &[Influence]) -> f32 {
    const LEAST: f32 = 0.08;
    let mut weights = list.iter().map(|own| own.weight).collect::<Vec<_>>();
    weights.sort_by(|a, b| b.total_cmp(a));
    1. - smooth(weights.get(3).map_or(0., |fourth| fourth / LEAST))
}

/// Give a rig that is fitted to this base model its soft joints, and move the skin over to them.
/// `positions` are those of the fitted body.
pub(crate) fn add(
    model: &BaseModel,
    positions: &[Vec3],
    bones: &mut Vec<BoneDefinition>,
    rest_globals: &mut Vec<Mat4>,
    inverse_binds: &mut Vec<Mat4>,
    weights: &mut [Vec<Influence>],
) -> HumanResult<()> {
    if model.id.as_str() != MODEL {
        return Ok(());
    }
    let rooms = weights.iter().map(|list| room(list)).collect::<Vec<_>>();
    for plan in &PLANS {
        for (own, side, sign) in plan.sides {
            let name = format!("{}{side}", plan.driver);
            let Some(driver) = bones.iter().position(|bone| bone.name == name) else {
                continue;
            };
            let joint = bones.len() as u32;
            let (mut middle, mut sum) = (Vec3::ZERO, 0.0);
            let places = model.logical_positions.iter().zip(positions);
            for (vertex, (list, (base, place))) in weights.iter_mut().zip(places).enumerate() {
                let Some(from) = list.iter_mut().find(|own| own.bone == driver as u32) else {
                    continue;
                };
                let base = Vec3::new(base.x * sign, base.y, base.z);
                let weight = from.weight * share(plan.part, base) * rooms[vertex];
                // A share that no eye can see only costs time.
                if weight < 2e-3 {
                    continue;
                }
                from.weight -= weight;
                list.push(Influence {
                    bone: joint,
                    weight,
                });
                list.retain(|own| own.weight > 5e-4);
                *list = merge_weights(std::mem::take(list), vertex)?;
                middle += *place * weight;
                sum += weight;
            }
            if sum <= 0.0 {
                continue;
            }
            let above = rest_globals[driver];
            let local = above.inverse().transform_point3(middle / sum);
            bones.push(BoneDefinition {
                name: format!("{}{own}", plan.name),
                parent: Some(driver as u32),
                rest_local: LocalTransform {
                    translation: local,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                landmark_vertices: Vec::new(),
            });
            let global = above * Mat4::from_translation(local);
            rest_globals.push(global);
            inverse_binds.push(global.inverse());
        }
    }
    Ok(())
}

/// The soft joints among the bones of a rig. A rig without them has an empty list.
pub fn soft_joints<'a>(bones: impl Iterator<Item = &'a str>) -> Vec<SoftJoint> {
    let names = PLANS.iter().flat_map(|plan| {
        let sides = plan.sides.iter();
        sides.map(|(own, ..)| (plan.part, format!("{}{own}", plan.name)))
    });
    let names = names.collect::<Vec<_>>();
    let known = |(joint, bone)| {
        let (part, _) = names.iter().find(|(_, name)| name == bone)?;
        Some(SoftJoint { part: *part, joint })
    };
    bones.enumerate().filter_map(known).collect()
}

/// How soft a part of a body is: 0 for one that follows the bone, and 1 for that of a very heavy
/// human. It grows with the weight and the age and shrinks with the muscles. Below the age of an adult it is 0.
pub fn softness(recipe: &HumanRecipe, part: SoftPart) -> f32 {
    let body = &recipe.body;
    if body.age < 0.5 {
        return 0.0;
    }
    let ramp = |value: f64, from: f64, to: f64| ((value - from) / (to - from)).clamp(0.0, 1.0);
    let modifier = |name: &str| recipe.modifiers.get(name).copied().unwrap_or(0.0);
    // Both sides of a limb have a modifier.
    let limb = |name: &str| {
        let side = |side: &str| modifier(&format!("armslegs/{side}-{name}-fat-decr|incr"));
        0.5 * (side("l") + side("r"))
    };
    let fat = ramp(body.weight, 0.35, 0.95).powf(1.5);
    let firm = 1.0 - 0.65 * ramp(body.muscle, 0.4, 0.9);
    let old = ramp(body.age, 0.55, 0.9);
    let woman = 1.0 - body.gender;
    let soft = match part {
        SoftPart::Belly => {
            (fat + 0.55 * modifier("sculpt/belly").max(0.0)) * firm * (1.0 + 0.5 * old)
        }
        SoftPart::Chest => {
            let size = 0.15 + 0.7 * body.breast_size.powf(1.2);
            let own = size * (1.25 - 0.7 * body.breast_firmness) * (1.0 + 0.3 * old);
            woman * own + body.gender * 0.6 * fat * firm * (1.0 + 0.5 * old)
        }
        SoftPart::Seat => {
            let own = 0.1 + 0.1 * woman + 0.9 * fat + 0.25 * limb("upperleg");
            own * firm * (1.0 + 0.5 * old)
        }
        SoftPart::Thigh => (0.06 + 0.8 * fat + 0.35 * limb("upperleg")) * firm * (1.0 + 0.5 * old),
        SoftPart::UpperArm => {
            (0.04 + 0.75 * fat + 0.4 * limb("upperarm")) * firm * (1.0 + 0.9 * old)
        }
        SoftPart::Cheek => (0.1 + 0.6 * fat) * (1.0 + 0.8 * old),
        SoftPart::Chin => (0.02 + 0.9 * fat) * (1.0 + 0.8 * old),
    };
    soft.clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: [SoftPart; 7] = [
        SoftPart::Belly,
        SoftPart::Chest,
        SoftPart::Seat,
        SoftPart::Thigh,
        SoftPart::UpperArm,
        SoftPart::Cheek,
        SoftPart::Chin,
    ];

    #[test]
    fn a_part_ends_without_an_edge() {
        // Lines over the skin of the trunk, a thigh, an arm and the face, in steps of a millimeter.
        for (from, to) in [
            (Vec3::new(0.05, -0.4, 0.1), Vec3::new(0.05, 0.6, 0.1)),
            (Vec3::new(0.08, -0.4, -0.09), Vec3::new(0.08, 0.3, -0.09)),
            (Vec3::new(-0.05, 0.0, -0.08), Vec3::new(0.25, 0.0, -0.08)),
            (Vec3::new(0.05, -0.2, -0.05), Vec3::new(0.05, -0.2, 0.12)),
            (Vec3::new(0.18, 0.43, -0.02), Vec3::new(0.29, 0.31, -0.02)),
            (Vec3::new(0.20, 0.41, -0.02), Vec3::new(0.27, 0.46, -0.03)),
            (Vec3::new(0.0, 0.68, 0.13), Vec3::new(0.07, 0.68, 0.10)),
            (Vec3::new(0.02, 0.58, 0.10), Vec3::new(0.02, 0.70, 0.15)),
        ] {
            let count = (from.distance(to) * 1000.) as usize;
            let place = |i: usize| from.lerp(to, i as f32 / count as f32);
            for part in PARTS {
                for i in 0..count {
                    let (a, b) = (share(part, place(i)), share(part, place(i + 1)));
                    let at = place(i);
                    assert!((0.0..=1.0).contains(&a), "{part:?} at {at}: {a}");
                    assert!((a - b).abs() < 0.13, "{part:?} at {at}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_part_leaves_out_the_skin_of_many_joints() {
        let list = |weights: &[f32]| {
            let list = weights.iter().zip(0..);
            let list = list.map(|(&weight, bone)| Influence { bone, weight });
            room(&list.collect::<Vec<_>>())
        };
        assert_eq!(list(&[0.6, 0.3, 0.1]), 1.);
        assert_eq!(list(&[0.1, 0.4, 0.2, 0.3]), 0.);
        let half = list(&[0.04, 0.4, 0.26, 0.3]);
        assert!((0.4..0.6).contains(&half), "{half}");
    }

    #[test]
    fn weight_and_age_make_soft_and_muscles_make_firm() {
        let text = include_str!("../../../../../assets/humans/adult.human.json");
        let mut lean = HumanRecipe::from_json(text).unwrap().into_recipe();
        lean.body.weight = 0.38;
        lean.body.muscle = 0.62;
        lean.body.gender = 1.0;
        let change = |change: &dyn Fn(&mut HumanRecipe)| {
            let mut recipe = lean.clone();
            change(&mut recipe);
            recipe
        };
        let heavy = change(&|r| r.body.weight = 0.9);
        let old = change(&|r| (r.body.weight, r.body.age) = (0.6, 0.9));
        let young = change(&|r| r.body.weight = 0.6);
        let strong = change(&|r| (r.body.weight, r.body.muscle) = (0.9, 0.9));
        for part in PARTS {
            let soft = |recipe: &HumanRecipe| softness(recipe, part);
            assert!(soft(&lean) < 0.13, "{part:?}: {}", soft(&lean));
            assert!(soft(&heavy) > 0.35, "{part:?}: {}", soft(&heavy));
            assert!(soft(&old) > 1.2 * soft(&young), "{part:?}");
            // The muscles do not reach the face.
            if !matches!(part, SoftPart::Cheek | SoftPart::Chin) {
                assert!(soft(&strong) < 0.7 * soft(&heavy), "{part:?}");
            }
        }
    }
}

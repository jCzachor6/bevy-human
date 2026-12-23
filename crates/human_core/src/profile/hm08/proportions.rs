//! The proportions of the face.
//!
//! The macro shapes of hm08 have eyeballs of 28 to 32 mm, a nose that is too long, too wide and
//! straight from the forehead on, and a wide jaw with a chin that falls back. Large eyes that stand
//! close together read as a cartoon, and a long nose over a heavy jaw makes a man of every woman. This step measures the shaped head and drives the face
//! to the proportions that people have. In life the ball of the eye has 24 to 26 mm and the iris
//! 11.7 mm, on small and on large heads of every origin, so the eyes have a size and a distance in
//! millimeters, and the widths of the face are shares of the breadth of the head.
use super::{SIDES, face::smooth};
use crate::{
    HumanRecipe, Vec3,
    face::{eye_anchors, globe},
    geometry::BaseModel,
};

/// The radius of an eyeball in meters.
const BALL: f32 = 0.0133;
/// The usual radius of a raw one. The skin around an eye gets the size that fits to it, so the
/// lids have the same space on every head.
const RAW_BALL: f32 = 0.0158;
/// How far the front of the ball goes back from that of hm08.
const BACK: f32 = 0.0005;

/// A measure of the face. Each pair of values is for a woman and for a man.
struct Goal {
    /// What the measure becomes on the usual raw face.
    goal: [f32; 2],
    raw: [f32; 2],
    /// The part that stays of what the ancestry, the weight, the age and the modifiers add.
    kept: f32,
}

/// The distance between the pupils in meters. Surveys have means of 61.7 and 64.0 mm. The raw one is
/// a share of the breadth of the head above the ears.
const PUPILS: Goal = Goal {
    goal: [0.0625, 0.0645],
    raw: [0.408, 0.411],
    kept: 1. / 3.,
};
/// The width of the face at the cheekbones, as a share of the breadth of the head.
const CHEEKBONES: Goal = Goal {
    goal: [0.838, 0.870],
    raw: [0.978, 0.972],
    kept: 2. / 3.,
};
/// The width of the jaw below the ears, as a share of that at the cheekbones.
const JAW: Goal = Goal {
    goal: [0.710, 0.825],
    raw: [0.810, 0.835],
    kept: 0.45,
};
/// The height from the point below the nose to the pupils, and from the chin to that point.
const NOSE: Goal = Goal {
    goal: [0.0440, 0.0525],
    raw: [0.0516, 0.0595],
    kept: 0.4,
};
const CHIN: Goal = Goal {
    goal: [0.0555, 0.0630],
    raw: [0.0595, 0.0635],
    kept: 0.4,
};
/// How far the root of the nose, its tip and the chin stand in front of the point below the nose.
const ROOT: Goal = Goal {
    goal: [-0.0090, -0.0095],
    raw: [-0.0050, -0.0060],
    kept: 0.5,
};
const TIP: Goal = Goal {
    goal: [0.0108, 0.0145],
    raw: [0.0125, 0.0140],
    kept: 0.5,
};
const CHIN_FRONT: Goal = Goal {
    goal: [-0.0032, -0.0035],
    raw: [-0.0078, -0.0055],
    kept: 0.4,
};
/// How far the floor of the chin rises to the throat.
const FLOOR: [f32; 2] = [0.0055, 0.0035];
/// What stays of the width of the nose at its wings.
const WINGS: [f32; 2] = [0.78, 0.88];
/// What stays of the width of the chin besides that.
const CHIN_WIDTH: [f32; 2] = [0.87, 1.];
/// How far the eyes go down below the brows, in meters.
const EYES_DOWN: [f32; 2] = [0.0025, 0.0010];
/// The pupils of a very narrow head stand no further apart than this share of the face.
const WIDEST_PUPILS: f32 = 0.5;

fn mix([woman, man]: [f32; 2], male: f32) -> f32 {
    woman + (man - woman) * male
}

impl Goal {
    /// The new value of a measure, in the unit of `scale`.
    fn of(&self, measured: f32, scale: f32, male: f32) -> f32 {
        let usual = mix(self.raw, male) * scale;
        mix(self.goal, male) * scale + self.kept * (measured - usual)
    }
}

/// How far each vertex goes with a part of the face, from 0 to 1.
type Field = Vec<(usize, f32)>;

/// Places on the base model.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Proportions {
    /// Negative on the right side.
    with_eye: Field,
    with_side: Field,
    with_wings: Field,
    with_jaw: Field,
    with_chin_width: Field,
    with_nose: Field,
    with_chin: Field,
    /// These go to the front and to the back.
    with_root: Field,
    with_tip: Field,
    with_chin_front: Field,
    with_floor: Field,
    /// The skin of the skull above the ears, where the head is broadest.
    skull: Vec<usize>,
    /// The skin between the eyes and the mouth in front of the ears, where the face is widest.
    cheekbones: Vec<usize>,
    /// The skin of the jaw below the ears.
    jaws: Vec<usize>,
    /// The points below the nose and at the chin, then the root and the tip of the nose, and the
    /// front of the chin.
    middle: [usize; 5],
    /// The joints at the middle of the right and of the left eye, which turn it and its lids.
    joints: [Vec<usize>; 2],
}

/// 1 at the first place, 0 at the second one.
fn fades(place: f32, [all, none]: [f32; 2]) -> f32 {
    1. - smooth((place - all) / (none - all))
}

/// From 0 to 1 at a nearly even pace.
fn ramp(t: f32) -> f32 {
    0.5 * (t.clamp(0., 1.) + smooth(t))
}

fn width(points: &[Vec3], of: &[usize]) -> f32 {
    2. * of.iter().map(|i| points[*i].x.abs()).fold(0., f32::max)
}

impl Proportions {
    pub(super) fn new(model: &BaseModel) -> Self {
        let rest = &model.logical_positions;
        let Some([left, right]) = eye_anchors(model, rest) else {
            return Self::default();
        };
        let middle = 0.5 * (left + right);
        // All places are in millimeters from the point between the eyes.
        let place = |i: usize| (rest[i] - middle) * 1000.;
        let mut found = Self::default();
        for (i, &p) in rest.iter().enumerate() {
            let q = place(i);
            let side = q.x.abs();
            let (sign, eye) = if p.x < 0. { (-1., right) } else { (1., left) };
            // The lids and the socket go with the eye. The middle of the nose stays.
            let with_eye = fades(p.distance(eye), [0.0155, 0.032]) * smooth(side / 5.);
            // The side of the face goes in with the ears, from the temple to the jaw. The nose, the
            // mouth, the skull and the neck stay.
            let front = smooth((q.z + 70.) / 30.);
            let above = front * fades(q.y, [6., 60.]) + (1. - front) * fades(q.y, [8., 44.]);
            let with_side = fades(side, [62., 16.])
                * above
                * fades(q.y, [-40., -105.])
                * fades(q.z, [-80., -128.])
                * (1. - with_eye);
            let with_wings = fades(side, [17., 27.])
                * smooth((-10. - q.y) / 16.)
                * fades(q.y, [-46., -56.])
                * smooth((q.z - 4.) / 8.);
            // The jaw is wide beside the mouth, and all of the chin belongs to it.
            let with_jaw = smooth((-44. - q.y) / 30.)
                * fades(q.y, [-108., -150.])
                * smooth((q.z + 112.) / 36.)
                * smooth((side - 20.) / 22.).max(smooth((-82. - q.y) / 10.));
            let with_chin_width =
                smooth((-72. - q.y) / 26.) * fades(q.y, [-112., -135.]) * smooth((q.z + 46.) / 40.);
            // The parts of the face below the eyes go up with the nose and the chin, the inside of
            // the mouth too. The ears and the nape stay, and the throat evens out.
            let upright = fades(q.z, [-76., -122.]) * fades(q.y, [-112., -167.]);
            let with_root = fades(side, [5., 20.])
                * fades(q.y, [3., 20.])
                * smooth((q.y + 30.) / 20.)
                * smooth(q.z / 8.);
            let with_tip = fades(side, [7., 19.])
                * smooth((-14. - q.y) / 15.)
                * smooth((q.y + 50.) / 10.)
                * smooth((q.z - 6.) / 10.);
            let with_chin_front = fades(side, [14., 50.])
                * smooth((-64. - q.y) / 25.)
                * fades(q.y, [-113., -140.])
                * smooth((q.z + 34.) / 38.);
            let with_floor = smooth((8. - q.z) / 28.)
                * smooth((-94. - q.y) / 14.)
                * fades(q.y, [-116., -155.])
                * fades(side, [26., 62.]);
            for (field, share) in [
                (&mut found.with_eye, sign * with_eye),
                (&mut found.with_side, sign * with_side),
                (&mut found.with_wings, with_wings),
                (&mut found.with_jaw, with_jaw),
                (&mut found.with_chin_width, with_chin_width),
                (&mut found.with_nose, upright * ramp((-4. - q.y) / 47.)),
                (&mut found.with_chin, upright * ramp((-51. - q.y) / 60.)),
                (&mut found.with_root, with_root),
                (&mut found.with_tip, with_tip),
                (&mut found.with_chin_front, with_chin_front),
                (&mut found.with_floor, with_floor),
            ] {
                if share.abs() > 1e-4 {
                    field.push((i, share));
                }
            }
        }
        for &i in &model.visible_body_vertices {
            let (i, q) = (i as usize, place(i as usize));
            if (40. ..100.).contains(&q.y) {
                found.skull.push(i);
            } else if (-38. ..-4.).contains(&q.y) && q.z > -46. {
                found.cheekbones.push(i);
            } else if (-92. ..-72.).contains(&q.y) && q.z > -70. {
                found.jaws.push(i);
            }
        }
        let nearest = |to: Vec3| {
            let skin = model.visible_body_vertices.iter().map(|i| *i as usize);
            let distance = |i: &usize| place(*i).distance_squared(to);
            skin.min_by(|a, b| distance(a).total_cmp(&distance(b)))
        };
        let middle_line = [
            [-51., 31.],
            [-111., 16.],
            [-2., 26.],
            [-35., 43.],
            [-96., 25.],
        ];
        found.middle = middle_line.map(|[y, z]| nearest(Vec3::new(0., y, z)).unwrap_or_default());
        for (_, vertices) in model.groups.iter().filter(|(n, _)| n.starts_with("joint-")) {
            let mean = vertices.iter().map(|i| rest[*i as usize]).sum::<Vec3>()
                / vertices.len().max(1) as f32;
            for (eye, joints) in [right, left].into_iter().zip(&mut found.joints) {
                if mean.distance(eye) < 0.003 {
                    joints.extend(vertices.iter().map(|i| *i as usize));
                }
            }
        }
        found
    }

    /// Drive the shaped head to the proportions of a face.
    pub(super) fn place(&self, model: &BaseModel, points: &mut [Vec3], recipe: &HumanRecipe) {
        let Some([left, right]) = eye_anchors(model, points) else {
            return;
        };
        let male = recipe.body.gender as f32;
        // A child has other proportions.
        let grown = super::calibration::grown(&recipe.body) as f32;
        // The front of an eye keeps its depth in the face.
        let [right_eye, left_eye] = SIDES.map(|(helper, _)| {
            let (center, radius) = globe(points, &model.groups[helper]);
            (center + Vec3::Z * radius, RAW_BALL / radius - 1.)
        });
        for &(i, share) in &self.with_eye {
            let (front, growth) = if share < 0. { right_eye } else { left_eye };
            let from_front = points[i] - front;
            points[i] += from_front * (growth * share.abs());
        }

        let breadth = width(points, &self.skull);
        let cheekbones = width(points, &self.cheekbones);
        let pupils = left.x - right.x;
        let face = CHEEKBONES.of(cheekbones, breadth, male);
        // The goal of the pupils is a length, and their raw measure a share.
        let usual = mix(PUPILS.raw, male) * breadth;
        let distance = mix(PUPILS.goal, male) + PUPILS.kept * (pupils - usual);
        let distance = distance.min(WIDEST_PUPILS * face);
        for (field, way) in [
            (&self.with_eye, 0.5 * (distance - pupils)),
            (&self.with_side, 0.5 * (face - cheekbones)),
        ] {
            for &(i, share) in field {
                points[i].x += grown * way * share;
            }
        }
        let jaw = width(points, &self.jaws).max(1e-4);
        for (field, stays) in [
            (&self.with_wings, mix(WINGS, male)),
            (&self.with_jaw, JAW.of(jaw, face, male) / jaw),
            (&self.with_chin_width, mix(CHIN_WIDTH, male)),
        ] {
            for &(i, share) in field {
                points[i].x *= 1. + grown * (stays - 1.) * share;
            }
        }

        let [below, _, root, tip, front] = self.middle.map(|i| points[i].z);
        let depth = |goal: &Goal, at: f32| goal.of(at - below, 1., male) - (at - below);
        for (field, way) in [
            (&self.with_root, depth(&ROOT, root)),
            (&self.with_tip, depth(&TIP, tip)),
            (&self.with_chin_front, depth(&CHIN_FRONT, front)),
        ] {
            for &(i, share) in field {
                points[i].z += grown * way * share;
            }
        }

        let [nose, chin, ..] = self.middle.map(|i| points[i].y);
        let eyes = 0.5 * (left.y + right.y);
        let down = mix(EYES_DOWN, male);
        let nose_up = eyes - down - nose - NOSE.of(eyes - nose, 1., male);
        let shorter = nose - chin - CHIN.of(nose - chin, 1., male);
        for (field, way) in [
            (&self.with_eye, -down),
            (&self.with_nose, nose_up),
            (&self.with_chin, shorter),
            (&self.with_floor, mix(FLOOR, male)),
        ] {
            for &(i, share) in field {
                points[i].y += grown * way * share.abs();
            }
        }
    }

    /// Give an eye the size of a human one. The joints go with its middle, so it turns in place.
    /// Returns the middle and the radius that it had.
    pub(super) fn resize(&self, points: &mut [Vec3], helper: &[u32], side: usize) -> (Vec3, f32) {
        let (center, radius) = globe(points, helper);
        let way = Vec3::Z * (radius - BALL - BACK);
        for &i in helper {
            let p = &mut points[i as usize];
            *p = center + way + (*p - center).normalize_or(Vec3::Z) * BALL;
        }
        for &i in &self.joints[side] {
            points[i] += way;
        }
        (center, radius)
    }
}

//! The size and the place of the eyes, and the width of the face around them.
//!
//! The macro shapes of hm08 have eyeballs of 28 to 32 mm with 55 to 59 mm between the pupils, in
//! a face that is wide for a woman. Large eyes that stand close together read as a cartoon. In
//! life the ball has 24 to 26 mm and the iris 11.7 mm, on small and on large heads of every
//! origin. So the eyes have a size and a distance in millimeters here, whatever the size of the
//! head is, and the width of the face is a share of the breadth of the head.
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

// Each pair of values is for a woman and for a man.

/// The distance between the pupils in meters. Surveys have means of 61.7 and 64.0 mm.
const PUPILS: [f32; 2] = [0.0625, 0.0645];
/// The width of the face at the cheekbones, as a share of the breadth of the head above the ears.
const CHEEKBONES: [f32; 2] = [0.858, 0.870];
/// The same two measures of the usual raw shapes, both as shares of the breadth of the head.
const RAW_PUPILS: [f32; 2] = [0.408, 0.411];
const RAW_CHEEKBONES: [f32; 2] = [0.978, 0.972];
/// The part that stays of what the ancestry, the weight and the modifiers add to a raw measure.
const KEPT_PUPILS: f32 = 1. / 3.;
const KEPT_CHEEKBONES: f32 = 2. / 3.;
/// The pupils of a very narrow head stand no further apart than this share of the face.
const WIDEST_PUPILS: f32 = 0.5;

// Where the side of the face goes in, in millimeters from the point between the eyes: all of it at
// the first place, and nothing at the second one. The nose, the mouth, the skull and the neck
// stay. The ears go with the side of the face.
const SIDE: [f32; 2] = [62., 16.];
const TEMPLE: [f32; 2] = [6., 60.];
const EAR: [f32; 2] = [8., 44.];
const JAW: [f32; 2] = [-40., -105.];
const NAPE: [f32; 2] = [-80., -128.];

/// Places on the base model.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Proportions {
    /// How far each vertex goes with its eye, and with the side of the face: from 0 to 1, and
    /// negative on the right side.
    with_eye: Vec<(usize, f32)>,
    with_side: Vec<(usize, f32)>,
    /// The skin of the skull above the ears, where the head is broadest.
    skull: Vec<usize>,
    /// The skin between the eyes and the mouth in front of the ears, where the face is widest.
    cheekbones: Vec<usize>,
    /// The joints at the middle of the right and of the left eye, which turn it and its lids.
    joints: [Vec<usize>; 2],
}

fn fades(place: f32, [all, none]: [f32; 2]) -> f32 {
    1. - smooth((place - all) / (none - all))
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
        let mut found = Self::default();
        for (i, &p) in rest.iter().enumerate() {
            let (side, eye) = if p.x < 0. { (-1., right) } else { (1., left) };
            // The lids and the socket go with the eye. The middle of the nose stays.
            let with_eye = fades(p.distance(eye), [0.0155, 0.032]) * smooth(p.x.abs() / 0.005);
            let q = (p - middle) * 1000.;
            let front = smooth((q.z + 70.) / 30.);
            let with_side = fades(q.x.abs(), SIDE)
                * (front * fades(q.y, TEMPLE) + (1. - front) * fades(q.y, EAR))
                * fades(q.y, JAW)
                * fades(q.z, NAPE)
                * (1. - with_eye);
            for (list, share) in [
                (&mut found.with_eye, with_eye),
                (&mut found.with_side, with_side),
            ] {
                if share > 1e-4 {
                    list.push((i, side * share));
                }
            }
        }
        for &i in &model.visible_body_vertices {
            let q = (rest[i as usize] - middle) * 1000.;
            if (40. ..100.).contains(&q.y) {
                found.skull.push(i as usize);
            } else if (-38. ..-4.).contains(&q.y) && q.z > -46. {
                found.cheekbones.push(i as usize);
            }
        }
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

    /// Set the size of the skin around the eyes, the distance between them, and the width of the
    /// face beside them.
    pub(super) fn place(&self, model: &BaseModel, points: &mut [Vec3], recipe: &HumanRecipe) {
        let Some([left, right]) = eye_anchors(model, points) else {
            return;
        };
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
        let male = recipe.body.gender as f32;
        let mix = |[woman, man]: [f32; 2]| woman + (man - woman) * male;
        let breadth = width(points, &self.skull);
        let cheekbones = width(points, &self.cheekbones);
        let pupils = left.x - right.x;
        let own = |raw: f32, usual: [f32; 2], kept: f32| kept * (raw - mix(usual) * breadth);
        let face = mix(CHEEKBONES) * breadth + own(cheekbones, RAW_CHEEKBONES, KEPT_CHEEKBONES);
        let distance =
            (mix(PUPILS) + own(pupils, RAW_PUPILS, KEPT_PUPILS)).min(WIDEST_PUPILS * face);
        for (shares, way) in [
            (&self.with_eye, 0.5 * (distance - pupils)),
            (&self.with_side, 0.5 * (face - cheekbones)),
        ] {
            for &(i, share) in shares {
                points[i].x += way * share;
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

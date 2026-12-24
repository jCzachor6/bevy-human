//! The joints of the face that show an expression.
//!
//! The skeleton of MakeHuman turns the lips and the cheeks about points deep in the skull. A lip
//! that turns cannot stretch over the teeth, so a wide smile folded the upper lip away. These joints
//! take the place of its bones around the mouth, on the cheeks and on the brows. They lie in the
//! flesh that they move, and they move as well as they turn.
//!
//! A joint has a region on the base head with a weight that fades to its border. The regions follow
//! from the polygon rings of the lips and from landmarks, so they are the same on each human. The
//! joints themselves lie in the middle of their regions on the fitted head.
use super::{BODY, face::smooth, layout::lips};
use crate::{
    HumanResult, Mat4, Vec3,
    geometry::BaseModel,
    profile::ual1::JAW,
    rig::{BoneDefinition, FittedRig, Influence, LocalTransform, merge_weights},
};
use std::collections::{BTreeMap, BTreeSet};

/// The bone that carries a joint.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Parent {
    Head,
    Jaw,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lip {
    Upper,
    Lower,
}

/// The skin that a joint moves.
enum Region {
    /// The middle of a lip, or a half of it.
    Lip(Lip, Side),
    /// The corner where both lips meet.
    Corner,
    /// The skin around a curve through landmarks, in millimeters from the point between the eyes of
    /// the base head. `reach` is how far the joint works to the side, up and down.
    Skin {
        path: &'static [[f32; 3]],
        reach: [f32; 3],
    },
}

/// The place of a lip joint along the lip.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Middle,
    Half,
}

struct Joint {
    /// A joint that is not in the middle of the face has the endings `_l` and `_r`.
    name: &'static str,
    parent: Parent,
    region: Region,
}

const fn skin(
    name: &'static str,
    parent: Parent,
    path: &'static [[f32; 3]],
    reach: [f32; 3],
) -> Joint {
    Joint {
        name,
        parent,
        region: Region::Skin { path, reach },
    }
}

const fn lip(name: &'static str, parent: Parent, lip: Lip, side: Side) -> Joint {
    Joint {
        name,
        parent,
        region: Region::Lip(lip, side),
    }
}

const JOINTS: [Joint; 14] = [
    // From the nose to the temple.
    skin(
        "brow_inner",
        Parent::Head,
        &[[8., 17., 29.], [17., 20., 27.]],
        [17., 40., 13.],
    ),
    skin(
        "brow",
        Parent::Head,
        &[[27., 21., 23.], [35., 20., 19.]],
        [17., 40., 12.],
    ),
    skin(
        "brow_outer",
        Parent::Head,
        &[[45., 15., 10.], [53., 7., -4.]],
        [17., 34., 13.],
    ),
    skin(
        "nostril",
        Parent::Head,
        &[[15., -37., 24.], [17., -41., 20.]],
        [8., 10., 8.],
    ),
    // The flesh beside the nose, which a sneer lifts.
    skin(
        "sneer",
        Parent::Head,
        &[[12., -20., 21.], [19., -31., 19.], [25., -43., 18.]],
        [13., 13., 13.],
    ),
    // The apple of the cheek.
    skin(
        "cheek",
        Parent::Head,
        &[[32., -27., 16.], [42., -28., 9.]],
        [25., 22., 25.],
    ),
    // The flesh beside the corner of the mouth and below it.
    skin(
        "jowl",
        Parent::Head,
        &[[39., -58., 9.], [40., -74., 4.]],
        [22., 20., 22.],
    ),
    skin(
        "chin",
        Parent::Jaw,
        &[[-8., -95., 23.], [8., -95., 23.]],
        [18., 14., 16.],
    ),
    lip("lip_upper", Parent::Head, Lip::Upper, Side::Middle),
    lip("lip_upper", Parent::Head, Lip::Upper, Side::Half),
    Joint {
        name: "lip_corner",
        parent: Parent::Head,
        region: Region::Corner,
    },
    lip("lip_lower", Parent::Jaw, Lip::Lower, Side::Half),
    lip("lip_lower", Parent::Jaw, Lip::Lower, Side::Middle),
    // The tip of the nose goes down with a long upper lip.
    skin(
        "nose",
        Parent::Head,
        &[[0., -33., 41.], [0., -41., 38.]],
        [12., 13., 8.],
    ),
];

impl Joint {
    /// The names of the joint and the sides of the face: -1 is the right side of the character.
    fn sides(&self) -> Vec<(String, f32)> {
        let middle = match self.region {
            Region::Lip(_, side) => side == Side::Middle,
            Region::Corner => false,
            Region::Skin { path, .. } => path.iter().map(|p| p[0]).sum::<f32>() == 0.,
        };
        if middle {
            return vec![(self.name.to_owned(), 0.)];
        }
        [("l", 1.), ("r", -1.)]
            .map(|(end, side)| (format!("{}_{end}", self.name), side))
            .into()
    }
}

/// The distances that the units of the face are made for, in meters: from one corner of the mouth to the
/// other, and from the eyes down to the mouth.
const USUAL: [f32; 2] = [0.0500, 0.0665];

/// Whether a joint moves the flesh of the face. The skin of these joints bulges and folds, so its
/// normals follow from its shape: see [`FleshNormals`](crate::rig::FleshNormals). The soft joints of
/// the cheeks and the chin (`super::soft`) have a part of the same skin.
pub fn moves_flesh(joint: &str) -> bool {
    let joint = joint.strip_prefix("soft_").unwrap_or(joint);
    let name = joint.strip_suffix("_l").or(joint.strip_suffix("_r"));
    JOINTS.iter().any(|own| own.name == name.unwrap_or(joint))
}

/// The size of a face beside the usual one. The ways of the pose units grow with it.
pub(crate) fn face_size(rig: &FittedRig) -> f32 {
    let measure = || {
        let [a, b] = [
            rig.rest_point("lip_corner_l")?,
            rig.rest_point("lip_corner_r")?,
        ];
        let [c, d] = rig.roles().eyes?.map(|eye| rig.rest_point(eye));
        let height = 0.5 * (c? + d?).distance(a + b);
        Some(0.5 * (a.distance(b) / USUAL[0] + height / USUAL[1]))
    };
    // A rig without a face has no units that move a joint.
    measure()
        .filter(|size| size.is_finite())
        .map_or(1., |size: f32| size.clamp(0.7, 1.4))
}

/// How much of a vertex each joint has, and how much stays with the bones of the skull.
#[derive(Clone, Debug, PartialEq)]
struct Share {
    vertex: usize,
    keep: f32,
    parts: Vec<(usize, f32)>,
}

/// A joint of the face on the base model.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    name: String,
    on_jaw: bool,
    /// The vertices around the joint, with their parts of its place.
    around: Vec<(usize, f32)>,
}

/// The regions of all joints on the vertices of the base model.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Mimic {
    joints: Vec<Place>,
    shares: Vec<Share>,
}

/// The weight at a distance, as a share of the reach.
fn fade(share: f32) -> f32 {
    let t = 1. - (share * share).min(1.);
    t * t * t
}

/// Joints that lie close together share the skin between them, and one alone has it for itself.
/// The sum of their raw weights becomes 1 without an edge.
fn fill(sum: f32) -> f32 {
    sum / (1. + sum.powi(4)).powf(0.25)
}

/// The nearest point of a line of points: the start of its piece, the share of the piece and the
/// distance.
fn nearest(line: &[Vec3], closed: bool, p: Vec3) -> (usize, f32, f32) {
    let mut best = (0, 0., p.distance(line[0]));
    let pieces = if closed { line.len() } else { line.len() - 1 };
    for i in 0..pieces {
        let (a, along) = (line[i], line[(i + 1) % line.len()] - line[i]);
        let t = ((p - a).dot(along) / along.length_squared().max(1e-9)).clamp(0., 1.);
        let distance = p.distance(a + along * t);
        if distance < best.2 {
            best = (i, t, distance);
        }
    }
    best
}

/// The columns of the rings around the mouth.
struct Columns {
    /// How far a column is from the middle of the mouth (0) to its corner (1).
    along: Vec<f32>,
    lower: Vec<bool>,
    side: Vec<f32>,
}

/// A place on the lips: how far it is to the corner, whether it is on the lower lip, and the side of the
/// face.
#[derive(Clone, Copy)]
struct OnLip {
    along: f32,
    lower: bool,
    side: f32,
}

impl Columns {
    fn new(points: &[Vec3], line: &[usize]) -> Self {
        let width = line.iter().map(|i| points[*i].x.abs()).fold(1e-6, f32::max);
        let half = |i: usize| if i > lips::HALF { line.len() - i } else { i };
        let corner = (1..lips::HALF)
            .max_by(|a, b| {
                let x = |i: usize| points[line[i]].x.abs();
                x(*a).total_cmp(&x(*b))
            })
            .unwrap_or(1);
        Self {
            along: line.iter().map(|i| points[*i].x.abs() / width).collect(),
            lower: (0..line.len()).map(|i| half(i) > corner).collect(),
            side: line.iter().map(|i| points[*i].x.signum()).collect(),
        }
    }

    fn at(&self, column: usize, share: f32) -> OnLip {
        let next = (column + 1) % self.along.len();
        let near = if share > 0.5 { next } else { column };
        OnLip {
            along: self.along[column] + (self.along[next] - self.along[column]) * share,
            lower: self.lower[near],
            side: self.side[near],
        }
    }
}

/// The parts of the joints of a lip at a place: its middle, its half and the corner. Neighbors
/// overlap, so the lip bends evenly from one to the next. The part of the corner falls at once beside it:
/// the lips of an open mouth then part in a round corner, and not in a long, sharp one.
fn along(place: f32) -> [f32; 3] {
    let middle = 1. - smooth(place / 0.66);
    let corner = ((place - 0.36) / 0.64).clamp(0., 1.).powf(2.2);
    let sum = (middle + corner).max(1.);
    [middle / sum, 1. - (middle + corner) / sum, corner / sum]
}

impl Mimic {
    /// `rings` are the polygon rings around the mouth, from the first row inside it.
    pub(super) fn new(model: &BaseModel, rings: &[Vec<usize>]) -> Self {
        let Some([left, right]) = crate::face::eye_anchors(model, &model.logical_positions) else {
            return Self::default();
        };
        let middle = 0.5 * (left + right);
        let points: Vec<Vec3> = model
            .logical_positions
            .iter()
            .map(|p| (*p - middle) * 1000.)
            .collect();
        let mut joints = Vec::new();
        let mut index = BTreeMap::new();
        for (kind, joint) in JOINTS.iter().enumerate() {
            for (name, side) in joint.sides() {
                index.insert((kind, side as i32), joints.len());
                joints.push(Place {
                    name,
                    on_jaw: joint.parent == Parent::Jaw,
                    around: Vec::new(),
                });
            }
        }
        let skin = Skin::new(model, &points);
        let mut weights: BTreeMap<usize, [Vec<f32>; 2]> = BTreeMap::new();
        let count = joints.len();
        let empty = || [vec![0.; count], vec![0.; count]];
        for &vertex in &skin.vertices {
            let p = points[vertex];
            for (kind, joint) in JOINTS.iter().enumerate() {
                let Region::Skin { path, reach } = joint.region else {
                    continue;
                };
                let line: Vec<Vec3> = path.iter().map(|p| Vec3::from(*p)).collect();
                for (_, side) in joint.sides() {
                    let q = if side < 0. {
                        p * Vec3::new(-1., 1., 1.)
                    } else {
                        p
                    };
                    let (piece, t, _) = nearest(&line, false, q);
                    let away = q - line[piece].lerp(line[(piece + 1).min(line.len() - 1)], t);
                    let height = away.y / if away.y > 0. { reach[1] } else { reach[2] };
                    let across = Vec3::new(away.x / reach[0], height, 0.7 * away.z / reach[0]);
                    let weight = 1.7 * fade(across.length());
                    if weight > 0. {
                        weights.entry(vertex).or_insert_with(empty)[0]
                            [index[&(kind, side as i32)]] = weight;
                    }
                }
            }
        }
        for (vertex, share, place) in skin.lips(rings) {
            let [middle, half, corner] = along(place.along);
            let own = &mut weights.entry(vertex).or_insert_with(empty)[1];
            for (kind, joint) in JOINTS.iter().enumerate() {
                let (part, side) = match joint.region {
                    Region::Lip(lip, side) if (lip == Lip::Lower) == place.lower => match side {
                        Side::Middle => (middle, 0),
                        Side::Half => (half, place.side as i32),
                    },
                    Region::Corner => (corner, place.side as i32),
                    _ => continue,
                };
                own[index[&(kind, side)]] = share * part;
            }
        }
        skin.soften(&mut weights, count);
        let mut shares = Vec::new();
        for (vertex, [flesh, lips]) in weights {
            let on_lips: f32 = lips.iter().sum::<f32>().min(1.);
            // The lips take their skin first, and the flesh around them shares what is left.
            let sum = flesh.iter().sum::<f32>().max(1e-5);
            let scale = fill(sum) / sum * (1. - on_lips);
            let parts: Vec<(usize, f32)> = flesh
                .iter()
                .zip(&lips)
                .map(|(flesh, lip)| flesh * scale + lip)
                .enumerate()
                .filter(|(_, weight)| *weight > 2e-3)
                .collect();
            let keep = 1. - parts.iter().map(|(_, weight)| weight).sum::<f32>();
            if !parts.is_empty() {
                shares.push(Share {
                    vertex,
                    keep: keep.max(0.),
                    parts,
                });
            }
        }
        // A joint lies in the middle of its region. Those of the lips lie on the line of the mouth, so lips that
        // get thin or roll in stay closed.
        let line: BTreeSet<usize> = rings[1].iter().copied().collect();
        for (joint, own) in joints.iter_mut().enumerate() {
            let on_lip = own.name.starts_with("lip");
            let around = shares
                .iter()
                .filter(|s| !on_lip || line.contains(&s.vertex));
            let parts = around.filter_map(|share| {
                let (_, weight) = share.parts.iter().find(|(own, _)| *own == joint)?;
                Some((share.vertex, weight * weight))
            });
            own.around = parts.collect();
            let sum: f32 = own.around.iter().map(|(_, part)| part).sum();
            own.around.iter_mut().for_each(|(_, part)| *part /= sum);
        }
        Self { joints, shares }
    }

    /// Add the joints to a fitted skeleton and give them their skin. `points` is the fitted body.
    pub(crate) fn fit(
        &self,
        points: &[Vec3],
        bones: &mut Vec<BoneDefinition>,
        globals: &mut Vec<Mat4>,
        binds: &mut Vec<Mat4>,
        weights: &mut [Vec<Influence>],
    ) -> HumanResult<()> {
        let find = |bones: &[BoneDefinition], name| bones.iter().position(|b| b.name == name);
        let (Some(head), Some(jaw)) = (find(bones, "Head"), find(bones, JAW)) else {
            return Ok(());
        };
        lower_face(weights, head as u32, jaw as u32);
        let first = bones.len() as u32;
        for joint in &self.joints {
            let place: Vec3 = joint
                .around
                .iter()
                .map(|(i, part)| points[*i] * *part)
                .sum();
            let nearest = joint.around.iter().max_by(|a, b| a.1.total_cmp(&b.1));
            let parent = if joint.on_jaw { jaw } else { head };
            let local = globals[parent].inverse() * Mat4::from_translation(place);
            let (_, rotation, translation) = local.to_scale_rotation_translation();
            let rest_local = LocalTransform {
                translation,
                rotation: rotation.normalize(),
                scale: Vec3::ONE,
            };
            bones.push(BoneDefinition {
                name: joint.name.clone(),
                parent: Some(parent as u32),
                rest_local,
                landmark_vertices: nearest.map(|(i, _)| *i as u32).into_iter().collect(),
            });
            let global = globals[parent] * rest_local.matrix();
            globals.push(global);
            binds.push(global.inverse());
        }
        for share in &self.shares {
            let list = &mut weights[share.vertex];
            for own in list.iter_mut() {
                own.weight *= share.keep;
            }
            list.extend(share.parts.iter().map(|(joint, weight)| Influence {
                bone: first + *joint as u32,
                weight: *weight,
            }));
            *list = merge_weights(std::mem::take(list), share.vertex)?;
        }
        Ok(())
    }
}

/// The imported weights let the chin lag behind the jaw by a fifth of the way. The chin is bone under thin
/// skin: it goes all the way, and the cheek takes up the difference.
fn lower_face(weights: &mut [Vec<Influence>], head: u32, jaw: u32) {
    for list in weights {
        let of = |bone: u32| {
            let own = list.iter().find(|own| own.bone == bone);
            own.map_or(0., |own| own.weight)
        };
        let (upper, lower) = (of(head), of(jaw));
        if lower <= 0. || upper <= 0. {
            continue;
        }
        let share = smooth((lower / (upper + lower) - 0.06) / 0.72);
        for own in list.iter_mut() {
            if own.bone == head {
                own.weight = (upper + lower) * (1. - share);
            } else if own.bone == jaw {
                own.weight = (upper + lower) * share;
            }
        }
        list.retain(|own| own.weight > 0.);
    }
}

/// The skin of the head with its edges.
struct Skin<'a> {
    points: &'a [Vec3],
    vertices: Vec<usize>,
    neighbours: BTreeMap<usize, BTreeSet<usize>>,
}

impl<'a> Skin<'a> {
    fn new(model: &BaseModel, points: &'a [Vec3]) -> Self {
        let mut neighbours: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for polygon in model.polygons.iter().filter(|p| p.group == BODY) {
            let corners: Vec<usize> = polygon
                .corners
                .iter()
                .map(|c| c.logical_vertex as usize)
                .collect();
            if corners.iter().any(|i| points[*i].y < -200.) {
                continue;
            }
            for (i, &a) in corners.iter().enumerate() {
                let b = corners[(i + 1) % corners.len()];
                neighbours.entry(a).or_default().insert(b);
                neighbours.entry(b).or_default().insert(a);
            }
        }
        Self {
            points,
            vertices: neighbours.keys().copied().collect(),
            neighbours,
        }
    }

    /// The skin that goes with the lips: how much of it, and its place. It is all of the red, the
    /// skin around it, and the inside of the lips.
    fn lips(&self, rings: &[Vec<usize>]) -> Vec<(usize, f32, OnLip)> {
        /// The ring at the edge of the red.
        const EDGE: usize = 7;
        const INSIDE: f32 = 15.;
        let columns = Columns::new(self.points, &rings[1]);
        let line =
            |ring: usize| -> Vec<Vec3> { rings[ring].iter().map(|i| self.points[*i]).collect() };
        let (edge, last, inner) = (line(EDGE), line(rings.len() - 1), line(0));
        let mut out = Vec::new();
        let mut on_ring = BTreeMap::new();
        for (ring, row) in rings.iter().enumerate() {
            for (column, vertex) in row.iter().enumerate() {
                on_ring.entry(*vertex).or_insert((ring, column));
            }
        }
        // The skin of the mouth is behind the first ring: do not walk through the line of the lips.
        let mut inside: BTreeSet<usize> = rings[1].iter().copied().collect();
        let mut open: Vec<usize> = rings[0].clone();
        while let Some(vertex) = open.pop() {
            if inside.insert(vertex) {
                open.extend(
                    self.neighbours[&vertex]
                        .iter()
                        .filter(|v| !inside.contains(v)),
                );
            }
        }
        for &vertex in &self.vertices {
            let p = self.points[vertex];
            let (share, place) = if let Some(&(ring, column)) = on_ring.get(&vertex) {
                let place = columns.at(column, 0.);
                let (_, _, away) = nearest(&edge, true, p);
                let away = if ring > EDGE { away } else { 0. };
                (fade(away / reach(place)), place)
            } else if inside.contains(&vertex) {
                let (column, t, away) = nearest(&inner, true, p);
                (fade(away / INSIDE), columns.at(column, t))
            } else {
                let (_, _, away) = nearest(&edge, true, p);
                let (column, t, _) = nearest(&last, true, p);
                let place = columns.at(column, t);
                (fade(away / reach(place)), place)
            };
            if share > 1e-3 {
                out.push((vertex, share, place));
            }
        }
        out
    }

    /// Take the last edges out of the weights: each becomes a mean with those around it.
    fn soften(&self, weights: &mut BTreeMap<usize, [Vec<f32>; 2]>, count: usize) {
        const STEPS: usize = 2;
        for _ in 0..STEPS {
            let mut next = BTreeMap::new();
            let around: BTreeSet<usize> = weights
                .keys()
                .flat_map(|v| self.neighbours[v].iter().copied().chain([*v]))
                .collect();
            for vertex in around {
                let near = &self.neighbours[&vertex];
                let mut mean = [vec![0.; count], vec![0.; count]];
                let mut add = |vertex: usize, share: f32| {
                    if let Some(own) = weights.get(&vertex) {
                        for (sum, own) in mean.iter_mut().zip(own) {
                            sum.iter_mut().zip(own).for_each(|(a, b)| *a += b * share);
                        }
                    }
                };
                add(vertex, 0.5);
                near.iter().for_each(|v| add(*v, 0.5 / near.len() as f32));
                if mean.iter().flatten().any(|w| *w > 1e-4) {
                    next.insert(vertex, mean);
                }
            }
            *weights = next;
        }
    }
}

/// How far the skin goes with the lips, in millimeters from the edge of the red: less over the
/// upper lip, where the nose begins, and more beside the corners.
fn reach(place: OnLip) -> f32 {
    let middle = if place.lower { 16. } else { 14. };
    middle + (25. - middle) * smooth((place.along - 0.35) / 0.65)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_of_a_lip_sum_to_one_and_the_corner_has_its_end_alone() {
        for i in 0..=100 {
            let parts = along(i as f32 / 100.);
            assert!(
                parts.iter().all(|part| (0. ..=1.).contains(part)),
                "{parts:?}"
            );
            assert!((parts.iter().sum::<f32>() - 1.).abs() < 1e-5, "{parts:?}");
        }
        assert_eq!(along(0.), [1., 0., 0.]);
        assert_eq!(along(1.), [0., 0., 1.]);
    }

    #[test]
    fn a_joint_beside_the_middle_of_the_face_is_a_pair() {
        let names: Vec<String> = JOINTS
            .iter()
            .flat_map(|joint| joint.sides().into_iter().map(|(name, _)| name))
            .collect();
        let known: BTreeSet<&String> = names.iter().collect();
        assert_eq!(known.len(), names.len());
        for name in &names {
            if let Some(base) = name.strip_suffix("_l") {
                assert!(known.contains(&format!("{base}_r")), "{name}");
            }
        }
    }
}

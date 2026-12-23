//! Rest corrections for the polygon rings of the hm08 lip and eyelid islands.
//! The first row turns inward to the mouth or socket.
//! No fitting depends on the paint seed, the camera or the actor's current pose.
use super::{LASHES, SIDES, eyelids::fit_lids, layout::lips};
use crate::{
    HumanRecipe, Vec3,
    geometry::{BaseModel, Corner},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RestFace {
    mouth: Vec<Vec<usize>>,
    /// The skin beside the right and the left corner of the mouth.
    corners: [MouthCorner; 2],
    pub(super) lids: [Vec<Vec<usize>>; 2],
}

/// The skin around one corner of the mouth.
#[derive(Clone, Debug, Default, PartialEq)]
struct MouthCorner {
    vertex: usize,
    relaxed: Vec<Relaxed>,
    /// The small pit in which the line of the mouth ends: vertices, and their share of its depth.
    pit: Vec<(usize, f32)>,
}

/// A vertex that moves toward the mean of its neighbours in the mesh.
#[derive(Clone, Debug, PartialEq)]
struct Relaxed {
    vertex: usize,
    strength: f32,
    /// The weights fall with the length of the edge in the base model, so a relaxed patch keeps
    /// the proportions of its polygons and the paint on them.
    neighbours: Vec<(usize, f32)>,
}

impl RestFace {
    pub(crate) fn new(
        model: &BaseModel,
        mouth: Vec<Vec<Corner>>,
        lids: [Vec<Vec<Corner>>; 2],
    ) -> Self {
        let logical = |grid: Vec<Vec<Corner>>| {
            grid.into_iter()
                .map(|row| row.into_iter().map(|v| v.logical_vertex as usize).collect())
                .collect()
        };
        let mouth: Vec<Vec<usize>> = logical(mouth);
        Self {
            corners: [-1., 1.].map(|side| MouthCorner::new(model, &mouth, side)),
            mouth,
            lids: lids.map(logical),
        }
    }

    pub(crate) fn fit(&self, model: &BaseModel, points: &mut [Vec3], recipe: &HumanRecipe) {
        let control = |name: &str| recipe.modifiers.get(name).copied().unwrap_or_default() as f32;
        // A dropped jaw and independently positioned lips can have a
        // deliberate opening. Do not close it or move the teeth to meet it.
        let open = control("chin/chin-jaw-drop-decr|incr") > 0.
            || control("mouth/mouth-upperlip-middle-down|up") > 0.
            || control("mouth/mouth-upperlip-ext-down|up") > 0.
            || control("mouth/mouth-lowerlip-middle-down|up") < 0.
            || control("mouth/mouth-lowerlip-ext-down|up") < 0.;
        if !open {
            close_mouth(points, &self.mouth);
        }
        for corner in &self.corners {
            corner.fit(points);
        }
        if !open {
            fit_mouth_interior(points, model, &self.mouth[1]);
        }
        let Some([left, right]) = crate::face::eye_anchors(model, points) else {
            return;
        };
        for (i, (name, _)) in SIDES.iter().enumerate() {
            let helper = &model.groups[*name];
            fit_lids(
                points,
                &self.lids[i],
                model,
                helper,
                left.distance(right),
                LASHES[i],
            );
        }
    }
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Blend the normals of the small folds into the broader curvature of the
/// face. This approximates the soft terminator of skin in a standard material.
/// Use head space and the distance between eyes so both sides of each UV seam
/// have identical shading, independent of the light, pose and camera.
pub(crate) fn skin_normals(body: &mut crate::geometry::RenderGeometry, [a, b]: [Vec3; 2]) {
    let scale = a.distance(b);
    if scale < 1e-5 {
        return;
    }
    let center = 0.5 * (a + b);
    for (&p, n) in body.positions.iter().zip(&mut body.normals) {
        let q = (p - center) / scale;
        if q.y < -1.65 || q.y > 0.65 || q.z < -0.22 || q.x.abs() > 1.12 {
            continue;
        }
        let area = smooth((q.z + 0.22) / 0.32)
            * smooth((1.12 - q.x.abs()) / 0.36)
            * smooth((q.y + 1.65) / 0.4)
            * smooth((0.65 - q.y) / 0.45);
        let broad = Vec3::new(0.38 * q.x, 0.10 * q.y, 1.).normalize();
        let facing = n.dot(broad);
        // Leave silhouettes, the nostril cavities and outward planes intact.
        let fold = smooth((facing + 0.38) / 0.43) * (1. - facing).clamp(0., 1.);
        let wrap = 0.48 + 1.11 * smooth(-n.y * 1.8);
        *n = (*n + wrap * area * fold * broad).normalize_or(*n);
    }
}

/// Place the top incisors just below the seam. The fitted helper sometimes
/// ends above the upper lip, leaving only the tongue in view on jaw opening.
/// Translate both arches together to preserve the bite and molar clearance.
fn fit_mouth_interior(points: &mut [Vec3], model: &BaseModel, seam: &[usize]) {
    let mid = 0.5 * (points[seam[0]] + points[seam[lips::HALF]]);
    let width = seam.iter().map(|&i| points[i].x.abs()).fold(0., f32::max);
    if let (Some(upper), Some(lower)) = (
        model.groups.get(super::UPPER_TEETH),
        model.groups.get(super::LOWER_TEETH),
    ) {
        let tip = upper
            .iter()
            .map(|&i| points[i as usize])
            .filter(|p| p.x.abs() < width * 0.25)
            .map(|p| p.y)
            .reduce(f32::min);
        if let Some(tip) = tip {
            let down = (tip - mid.y + 0.105 * width).clamp(0., 0.17 * width);
            for &i in upper.iter().chain(lower) {
                points[i as usize].y -= down;
            }
        }
    }
    if let Some(tongue) = model.groups.get(super::TONGUE) {
        for &i in tongue {
            let p = &mut points[i as usize];
            let front = smooth(1. - (mid.z - p.z) / (2.6 * width).max(1e-5));
            *p -= Vec3::new(0., 0.18, 0.12) * width * front;
        }
    }
}

/// Evaluate one lip at the same horizontal position as a vertex of the
/// opposite lip. There are more vertices on the upper edge than the lower one.
fn at_x(curve: &[Vec3], x: f32) -> Vec3 {
    for pair in curve.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let span = b.x.abs() - a.x.abs();
        if span > 1e-6 && x <= b.x.abs() {
            return a.lerp(b, ((x - a.x.abs()) / span).clamp(0., 1.));
        }
    }
    curve[curve.len() - 1]
}

fn close_mouth(points: &mut [Vec3], rings: &[Vec<usize>]) {
    // Read the complete contact line before moving either half. The two
    // midline vertices are shared by the left and right halves.
    let seam = &rings[1];
    let original: [Vec3; lips::AROUND] = std::array::from_fn(|i| points[seam[i]]);
    for mirror in [false, true] {
        let place = |i| {
            if mirror {
                (lips::AROUND - i) % lips::AROUND
            } else {
                i
            }
        };
        let half: [Vec3; lips::HALF + 1] = std::array::from_fn(|i| original[place(i)]);
        let corner = (1..lips::HALF)
            .max_by(|a, b| half[*a].x.abs().total_cmp(&half[*b].x.abs()))
            .unwrap();
        let width = half[corner].x.abs();
        if width < 1e-5 {
            continue;
        }
        let mut lower = half;
        lower[corner..].reverse();
        // The line of a mouth at rest: lowest under the cupid's bow, and otherwise nearly straight
        // to the corners. The raw corners hang a little: raise them to the height of the middle.
        let middle = half[0].lerp(half[lips::HALF], 0.46).y;
        let droop = half[corner].y - middle + 0.045 * width;
        let calm = |u: f32| {
            let bow = smooth(u / 0.30) * (1. - smooth((u - 0.30) / 0.60));
            middle + droop * smooth(u / 0.9) + 0.022 * width * bow
        };
        for (i, p) in half.iter().enumerate() {
            if mirror && (i == 0 || i == lips::HALF) {
                continue;
            }
            let x = p.x.abs();
            let u = (x / width).min(1.);
            let upper = at_x(&half[..=corner], x);
            let bottom = at_x(&lower[corner..], x);
            let mut contact = upper.lerp(bottom, 0.46);
            contact.y += 0.8 * (calm(u) - contact.y);
            let side = if i < corner { 1. } else { -1. };
            let edge = 1. - smooth((u - 0.98) / 0.02);
            // Keep a narrow, curved contact line with a small overhang. Both
            // lips retain their own vertices, UVs and jaw influences.
            let dy =
                (contact.y - p.y - side * width * 0.013 * edge).clamp(-0.16 * width, 0.16 * width);
            let dz =
                (contact.z - p.z + side * width * 0.011).clamp(-width * 0.12, width * 0.12) * edge;
            for (k, ring) in rings.iter().enumerate() {
                let v = &mut points[ring[place(i)]];
                let weight = if k == 0 {
                    0.55
                } else {
                    1. - smooth((k as f32 - 1.) / 5.)
                };
                v.y += dy * weight;
                v.z += dz * weight;
            }
        }
    }
}

impl MouthCorner {
    /// Find the skin around one corner, outside the contact line. The macro shapes of hm08 give it
    /// a sharp fold that continues the line of the mouth into the cheek.
    fn new(model: &BaseModel, rings: &[Vec<usize>], side: f32) -> Self {
        let rest = &model.logical_positions;
        let vertex = *rings[1]
            .iter()
            .max_by(|a, b| (side * rest[**a].x).total_cmp(&(side * rest[**b].x)))
            .expect("a ring of the mouth");
        let corner = rest[vertex];
        let width = side * corner.x;
        if width < 1e-5 {
            return Self::default();
        }
        let mut neighbours: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for polygon in model.polygons.iter().filter(|p| p.group == super::BODY) {
            let count = polygon.corners.len();
            for k in 0..count {
                let [a, b] =
                    [k, (k + 1) % count].map(|k| polygon.corners[k].logical_vertex as usize);
                if rest[a].distance(corner) < width && rest[b].distance(corner) < width {
                    neighbours.entry(a).or_default().insert(b);
                    neighbours.entry(b).or_default().insert(a);
                }
            }
        }
        // Do not walk through the contact line into the mouth.
        let mut seen: BTreeSet<usize> = rings[0].iter().chain(&rings[1]).copied().collect();
        let mut open: Vec<usize> = rings[2].clone();
        let mut outside = BTreeSet::new();
        while let Some(vertex) = open.pop() {
            if seen.insert(vertex)
                && let Some(around) = neighbours.get(&vertex)
            {
                outside.insert(vertex);
                open.extend(around.iter().filter(|v| !seen.contains(v)));
            }
        }
        let mut relaxed = Vec::new();
        for &vertex in &outside {
            let p = rest[vertex];
            // The body of the lips keeps its volume.
            let strength = (1. - smooth((p.distance(corner) / width - 0.22) / 0.56))
                * smooth((side * p.x / width - 0.52) / 0.34);
            if strength > 0. {
                let around = &neighbours[&vertex];
                let weight = |v: usize| 1. / rest[v].distance(p).max(1e-4);
                let sum: f32 = around.iter().map(|v| weight(*v)).sum();
                relaxed.push(Relaxed {
                    vertex,
                    strength,
                    neighbours: around.iter().map(|v| (*v, weight(*v) / sum)).collect(),
                });
            }
        }
        let lips: BTreeSet<usize> = rings[0].iter().chain(&rings[1]).copied().collect();
        let pit = lips
            .union(&outside)
            .filter_map(|&vertex| {
                let distance = rest[vertex].distance(corner) / width;
                let share = (-(distance / 0.19).powi(2)).exp();
                (share > 0.01).then_some((vertex, share))
            })
            .collect();
        Self {
            vertex,
            relaxed,
            pit,
        }
    }

    fn fit(&self, points: &mut [Vec3]) {
        const STEPS: usize = 28;
        const DEPTH: f32 = 0.055;
        let mut next = vec![Vec3::ZERO; self.relaxed.len()];
        for _ in 0..STEPS {
            for (v, next) in self.relaxed.iter().zip(&mut next) {
                let mean: Vec3 = v.neighbours.iter().map(|(i, w)| points[*i] * *w).sum();
                *next = points[v.vertex].lerp(mean, 0.9 * v.strength);
            }
            for (v, next) in self.relaxed.iter().zip(&next) {
                points[v.vertex] = *next;
            }
        }
        let depth = DEPTH * points[self.vertex].x.abs();
        for &(vertex, share) in &self.pit {
            points[vertex].z -= depth * share;
        }
    }
}

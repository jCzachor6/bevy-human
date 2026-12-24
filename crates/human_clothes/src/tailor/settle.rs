//! Lets sewn cloth settle on the body.
//!
//! Extended position-based dynamics with one pass over the constraints in each small step.
//! A triangle resists a stretch along its warp and its weft, and a shear between them more
//! weakly, as woven cloth does. A pair of triangles resists a bend with the linear model for
//! cloth that does not stretch. The result depends on the order of the loops only, so it is the
//! same on every run.
use super::field::Field;
use human_core::{Vec2, Vec3};
use std::collections::BTreeMap;

/// How a cloth behaves while it settles.
#[derive(Clone, Copy, Debug)]
pub(super) struct Weave {
    /// Kilograms per square meter.
    pub mass: f32,
    /// The resistance to a bend in newton meters. Linen has about `1.5e-5`.
    pub bend: f32,
    /// The resistance to a shear in newtons per meter: about 40 for a loose weave.
    pub shear: f32,
    /// The resistance to a push along the cloth in newtons per meter. Cloth buckles long
    /// before it shrinks, so 40 is enough for folds. A large value locks the triangles.
    pub press: f32,
}

/// A belt or a tight band: cloth at this height stays near the body.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cinch {
    pub height: f32,
    pub half_width: f32,
    /// The largest distance to the body.
    pub distance: f32,
}

/// Two vertices with a distance, such as the sides of a laced opening.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tie {
    pub ends: [u32; 2],
    pub distance: f32,
}

/// One sewn piece of cloth.
pub(super) struct Cloth {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// The flat shape of each triangle in meters: weft in `x`, warp in `y`.
    pub flat: Vec<[Vec2; 3]>,
    /// The weave of each triangle.
    pub weaves: Vec<Weave>,
    /// The distance that each vertex keeps from the body.
    pub clearance: Vec<f32>,
    /// 0 holds a vertex in its place, 1 leaves it free. Between them the first position pulls.
    pub free: Vec<f32>,
    pub cinches: Vec<Cinch>,
    pub ties: Vec<Tie>,
    /// The distance that two layers of the cloth keep, or 0 to let them pass.
    pub layers: f32,
    pub friction: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Schedule {
    pub steps: usize,
    /// The time of a step in seconds.
    pub step: f32,
    /// The part of the speed that is lost in a second.
    pub drag: f32,
}

struct Triangle {
    ids: [u32; 3],
    /// The inverse of the flat shape.
    inverse: [f32; 4],
    stretch: f32,
    press: f32,
    shear: f32,
}

struct Hinge {
    ids: [u32; 4],
    k: [f32; 4],
    compliance: f32,
}

const GRAVITY: f32 = 9.81;
/// The least length of a fold in edges of the mesh.
const FOLD: f32 = 1.5;
/// The resistance to a stretch in newtons per meter.
const STRETCH: f32 = 3000.;

fn cot(corner: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (u, v) = (a - corner, b - corner);
    (u.dot(v) / u.perp_dot(v).abs().max(1e-12)).clamp(-20., 20.)
}

impl Cloth {
    fn masses(&self) -> Vec<f32> {
        let mut mass = vec![0f32; self.positions.len()];
        for ((ids, flat), weave) in self.triangles.iter().zip(&self.flat).zip(&self.weaves) {
            let area = 0.5 * (flat[1] - flat[0]).perp_dot(flat[2] - flat[0]).abs();
            for i in ids {
                mass[*i as usize] += area * weave.mass / 3.;
            }
        }
        mass.iter()
            .zip(&self.free)
            .map(|(m, free)| if *free <= 0. || *m <= 0. { 0. } else { 1. / m })
            .collect()
    }

    fn triangles(&self, h2: f32) -> Vec<Triangle> {
        let mut out: Vec<Triangle> = Vec::with_capacity(self.triangles.len());
        for ((ids, flat), weave) in self.triangles.iter().zip(&self.flat).zip(&self.weaves) {
            let (e, f) = (flat[1] - flat[0], flat[2] - flat[0]);
            let det = e.perp_dot(f);
            let area = 0.5 * det.abs();
            if area < 1e-9 {
                continue;
            }
            let compliance = |stiffness: f32| 1. / (stiffness.max(1e-3) * area * h2);
            out.push(Triangle {
                ids: *ids,
                inverse: [f.y / det, -f.x / det, -e.y / det, e.x / det],
                stretch: compliance(STRETCH),
                press: compliance(weave.press),
                shear: compliance(weave.shear),
            });
        }
        // From the top to the bottom, so that a pass carries the weight to the pins. The
        // vertices are in this order already.
        out.sort_by(|a, b| {
            let first = |t: &Triangle| t.ids.iter().min().copied();
            first(a).cmp(&first(b)).then(a.ids.cmp(&b.ids))
        });
        out
    }

    /// The pairs of triangles that share an edge.
    fn hinges(&self, h2: f32) -> Vec<Hinge> {
        let mut edges: BTreeMap<(u32, u32), (usize, usize)> = BTreeMap::new();
        let mut out = Vec::new();
        for (t, ids) in self.triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (ids[(k + 1) % 3], ids[(k + 2) % 3]);
                let key = (a.min(b), a.max(b));
                let Some((o, j)) = edges.remove(&key) else {
                    edges.insert(key, (t, k));
                    continue;
                };
                let corner = |t: usize, id: u32| {
                    let k = (0..3).find(|&k| self.triangles[t][k] == id).unwrap_or(0);
                    self.flat[t][k]
                };
                // Cotangents at both ends of the edge, in the flat shape of each triangle.
                let mut sums = [0f32; 2];
                let mut tips = [0f32; 2];
                let mut areas = 0.;
                for (n, (t, k)) in [(o, j), (t, k)].into_iter().enumerate() {
                    let (p0, p1) = (corner(t, key.0), corner(t, key.1));
                    let tip = self.flat[t][k];
                    let (c0, c1) = (cot(p0, p1, tip), cot(p1, p0, tip));
                    sums[0] += c1;
                    sums[1] += c0;
                    tips[n] = -(c0 + c1);
                    areas += 0.5 * (p1 - p0).perp_dot(tip - p0).abs();
                }
                let weaves = [self.weaves[t], self.weaves[o]];
                let bend = 0.5 * (weaves[0].bend + weaves[1].bend);
                // Folds that are tighter than the mesh turn into zigzags, which hold the cloth
                // up like corrugated iron. Cloth folds over the length `(bend / weight)^(1/3)`:
                // keep it above the size of the triangles.
                let size = (areas * 0.5 * 2.31).sqrt();
                let weight = 0.5 * (weaves[0].mass + weaves[1].mass) * GRAVITY;
                let bend = bend.max(weight * (FOLD * size).powi(3));
                if areas < 1e-9 || bend <= 0. {
                    continue;
                }
                out.push(Hinge {
                    ids: [key.0, key.1, self.triangles[o][j], ids[k]],
                    k: [sums[0], sums[1], tips[0], tips[1]],
                    compliance: areas / (3. * bend * h2),
                });
            }
        }
        out.sort_by_key(|h: &Hinge| h.ids);
        out
    }

    /// For each vertex the nearest held vertex along the cloth, and that distance.
    fn tethers(&self) -> Vec<Option<(usize, f32)>> {
        let n = self.positions.len();
        let mut near = vec![Vec::new(); n];
        for (ids, flat) in self.triangles.iter().zip(&self.flat) {
            for k in 0..3 {
                let (a, b) = (ids[k] as usize, ids[(k + 1) % 3] as usize);
                let length = flat[k].distance(flat[(k + 1) % 3]);
                near[a].push((b, length));
                near[b].push((a, length));
            }
        }
        let mut best: Vec<Option<(usize, f32)>> = vec![None; n];
        let mut queue = std::collections::BinaryHeap::new();
        // Whole micrometers give the heap a total order.
        let key = |d: f32| std::cmp::Reverse((d * 1e6) as u64);
        for i in 0..n {
            if self.free[i] <= 0. {
                best[i] = Some((i, 0.));
                queue.push((key(0.), i));
            }
        }
        while let Some((d, i)) = queue.pop() {
            let (source, distance) = best[i].expect("a queued vertex has a source");
            if d != key(distance) {
                continue;
            }
            for &(j, length) in &near[i] {
                let next = distance + length;
                if best[j].is_none_or(|(_, old)| next + 1e-6 < old) {
                    best[j] = Some((source, next));
                    queue.push((key(next), j));
                }
            }
        }
        for (i, tether) in best.iter_mut().enumerate() {
            if self.free[i] <= 0. {
                *tether = None;
            }
        }
        best
    }

    /// Number the vertices in rows from the top to the bottom. The loops then walk through the
    /// memory in order. Returns the old number of each vertex.
    fn sort(&mut self) -> Vec<u32> {
        let n = self.positions.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&i| {
            let p = self.positions[i as usize] * 1000.;
            let row = (-p.y / 12.).floor() as i32;
            // Around the body within a row.
            let half = p.z < 40.;
            let x = p.x as i32;
            (row, half, if half { -x } else { x }, i)
        });
        let mut new = vec![0u32; n];
        for (k, &i) in order.iter().enumerate() {
            new[i as usize] = k as u32;
        }
        self.positions = order.iter().map(|&i| self.positions[i as usize]).collect();
        self.clearance = order.iter().map(|&i| self.clearance[i as usize]).collect();
        self.free = order.iter().map(|&i| self.free[i as usize]).collect();
        for i in self.triangles.iter_mut().flatten() {
            *i = new[*i as usize];
        }
        for tie in &mut self.ties {
            tie.ends = tie.ends.map(|i| new[i as usize]);
        }
        order
    }

    fn restore(&mut self, order: &[u32]) {
        let mut positions = vec![Vec3::ZERO; order.len()];
        let mut clearance = vec![0.; order.len()];
        let mut free = vec![0.; order.len()];
        for (k, &i) in order.iter().enumerate() {
            positions[i as usize] = self.positions[k];
            clearance[i as usize] = self.clearance[k];
            free[i as usize] = self.free[k];
        }
        self.positions = positions;
        self.clearance = clearance;
        self.free = free;
        for i in self.triangles.iter_mut().flatten() {
            *i = order[*i as usize];
        }
        for tie in &mut self.ties {
            tie.ends = tie.ends.map(|i| order[i as usize]);
        }
    }

    /// Run the schedule. `field` is the body with all the cloth below this one.
    pub fn settle(&mut self, field: &Field, schedule: Schedule) {
        let order = self.sort();
        self.run(field, schedule);
        self.restore(&order);
    }

    fn run(&mut self, field: &Field, schedule: Schedule) {
        let n = self.positions.len();
        let h = schedule.step;
        let h2 = h * h;
        let w = self.masses();
        let triangles = self.triangles(h2);
        let hinges = self.hinges(h2);
        let tethers = self.tethers();
        let home = self.positions.clone();
        let keep = (-schedule.drag * h).exp();
        // A vertex never moves farther than this in a step, so it cannot pass a layer.
        let limit = (self.layers * 0.4).max(0.0012);
        let mut speed = vec![Vec3::ZERO; n];
        let mut last = self.positions.clone();
        let mut layers = Layers::new(self);
        // The distance to the body at the last sample, and the plane there.
        let mut planes = vec![(0f32, Vec3::ZERO); n];
        let p = &mut self.positions;
        for step in 0..schedule.steps {
            for i in 0..n {
                if w[i] == 0. {
                    continue;
                }
                speed[i].y -= GRAVITY * h;
                speed[i] *= keep;
                let mut d = speed[i] * h;
                let length = d.length();
                if length > limit {
                    d *= limit / length;
                }
                last[i] = p[i];
                p[i] += d;
            }
            let pass = |t: &Triangle, p: &mut [Vec3]| {
                let [i, j, k] = t.ids.map(|i| i as usize);
                let (w0, w1, w2) = (w[i], w[j], w[k]);
                if w0 + w1 + w2 == 0. {
                    return;
                }
                let [a, b, c, d] = t.inverse;
                for (x, y) in [(a, c), (b, d)] {
                    let f = (p[j] - p[i]) * x + (p[k] - p[i]) * y;
                    let length = f.length();
                    if length < 1e-6 {
                        continue;
                    }
                    let error = length - 1.;
                    let soft = if error < 0. { t.press } else { t.stretch };
                    let z = x + y;
                    let sum = w0 * z * z + w1 * x * x + w2 * y * y;
                    let move_ = f * (-error / (length * (sum + soft)));
                    p[i] -= move_ * (w0 * z);
                    p[j] += move_ * (w1 * x);
                    p[k] += move_ * (w2 * y);
                }
                let (e, g) = (p[j] - p[i], p[k] - p[i]);
                let (u, v) = (e * a + g * c, e * b + g * d);
                let error = u.dot(v);
                let g1 = v * a + u * b;
                let g2 = v * c + u * d;
                let g0 = -(g1 + g2);
                let sum = w0 * g0.length_squared()
                    + w1 * g1.length_squared()
                    + w2 * g2.length_squared()
                    + t.shear;
                let scale = -error / sum;
                p[i] += g0 * (scale * w0);
                p[j] += g1 * (scale * w1);
                p[k] += g2 * (scale * w2);
            };
            if step % 2 == 0 {
                triangles.iter().for_each(|t| pass(t, p));
            } else {
                triangles.iter().rev().for_each(|t| pass(t, p));
            }
            for hinge in &hinges {
                let [a, b, c, d] = hinge.ids.map(|i| i as usize);
                let [ka, kb, kc, kd] = hinge.k;
                let bow = p[a] * ka + p[b] * kb + p[c] * kc + p[d] * kd;
                let sum = w[a] * ka * ka + w[b] * kb * kb + w[c] * kc * kc + w[d] * kd * kd;
                if sum == 0. {
                    continue;
                }
                let move_ = bow * (-1. / (sum + hinge.compliance));
                p[a] += move_ * (w[a] * ka);
                p[b] += move_ * (w[b] * kb);
                p[c] += move_ * (w[c] * kc);
                p[d] += move_ * (w[d] * kd);
            }
            for tie in &self.ties {
                let [a, b] = tie.ends.map(|i| i as usize);
                let sum = w[a] + w[b];
                let d = p[b] - p[a];
                let length = d.length();
                if sum > 0. && length > 1e-6 {
                    let move_ = d * ((length - tie.distance) / (length * sum));
                    p[a] += move_ * w[a];
                    p[b] -= move_ * w[b];
                }
            }
            for i in 0..n {
                if let Some((source, reach)) = tethers[i] {
                    let d = p[i] - p[source];
                    let length = d.length();
                    if length > reach {
                        p[i] -= d * (0.6 * (length - reach) / length);
                    }
                }
                let free = self.free[i];
                if free > 0. && free < 1. {
                    // A weak pull home. It is stronger near a held edge.
                    let pull = (1. - free).powi(3) * 0.2;
                    p[i] = p[i].lerp(home[i], pull);
                }
            }
            if self.layers > 0. {
                layers.keep_apart(step, p, &w, &self.triangles);
            }
            for i in 0..n {
                if w[i] == 0. {
                    continue;
                }
                if (step + i).is_multiple_of(SAMPLE) || step == 0 {
                    let (d, normal) = field.sample(p[i]);
                    planes[i] = (d - normal.dot(p[i]), normal);
                }
                let (offset, normal) = planes[i];
                let d = offset + normal.dot(p[i]);
                let mut push = self.clearance[i] - d;
                if push < 0. {
                    push = 0.;
                    for cinch in &self.cinches {
                        let over = d - cinch.distance;
                        if over > 0. && (p[i].y - cinch.height).abs() < cinch.half_width {
                            push = -over * 0.25;
                        }
                    }
                }
                if push != 0. {
                    p[i] += normal * push;
                    let d = p[i] - last[i];
                    let slide = d - normal * d.dot(normal);
                    let length = slide.length();
                    let grip = self.friction * push.abs();
                    if length <= grip {
                        p[i] -= slide;
                    } else {
                        p[i] -= slide * (grip / length);
                    }
                }
                speed[i] = (p[i] - last[i]) / h;
            }
        }
    }

    /// The largest and the mean stretch of the edges, to check a pattern.
    pub fn strain(&self) -> (f32, f32) {
        let (mut most, mut sum, mut count) = (0f32, 0f32, 0f32);
        for (ids, flat) in self.triangles.iter().zip(&self.flat) {
            for k in 0..3 {
                let rest = flat[k].distance(flat[(k + 1) % 3]);
                let [a, b] = [ids[k], ids[(k + 1) % 3]].map(|i| self.positions[i as usize]);
                let strain = a.distance(b) / rest.max(1e-6) - 1.;
                most = most.max(strain);
                sum += strain.max(0.);
                count += 1.;
            }
        }
        (most, sum / count.max(1.))
    }
}

/// A vertex near a triangle of another layer.
#[derive(Clone, Copy)]
struct Contact {
    vertex: u32,
    triangle: u32,
    /// The side of the triangle where the vertex belongs: 1 along its normal, -1 against it.
    side: f32,
}

/// Keeps the layers of one cloth apart: a vertex stays on its side of the triangles near it, so
/// one fold cannot pass through another, however coarse the mesh is.
struct Layers {
    distance: f32,
    /// The size of a cell for the search.
    cell: f32,
    /// The contacts of the next steps, by vertex and triangle.
    contacts: Vec<Contact>,
    /// The vertices within two edges of each vertex, as sorted lists. They are one place of the
    /// cloth.
    joined: Vec<Vec<u32>>,
}

/// The steps between two samples of the distance to the body. Between them a plane stands for it.
const SAMPLE: usize = 5;

/// The steps between two searches for near layers, and how far two layers come closer in them.
const SEARCH: usize = 5;
const APPROACH: f32 = 0.009;

/// The weights of a point beside a triangle, and its height over it along the normal.
fn over(p: Vec3, [a, b, c]: [Vec3; 3]) -> Option<([f32; 3], Vec3, f32)> {
    let (e, f) = (b - a, c - a);
    let n = e.cross(f);
    let size = n.length_squared();
    if size < 1e-16 {
        return None;
    }
    let d = p - a;
    let v = d.cross(f).dot(n) / size;
    let w = e.cross(d).dot(n) / size;
    let n = n / size.sqrt();
    Some(([1. - v - w, v, w], n, d.dot(n)))
}

impl Layers {
    fn new(cloth: &Cloth) -> Self {
        let n = cloth.positions.len();
        let mut near = vec![Vec::new(); n];
        let mut length = 0.;
        for (ids, flat) in cloth.triangles.iter().zip(&cloth.flat) {
            for k in 0..3 {
                near[ids[k] as usize].push(ids[(k + 1) % 3]);
                near[ids[k] as usize].push(ids[(k + 2) % 3]);
                length += flat[k].distance(flat[(k + 1) % 3]);
            }
        }
        let joined = (0..n)
            .map(|i| {
                let mut all: Vec<u32> = near[i].clone();
                for &j in &near[i] {
                    all.extend(&near[j as usize]);
                }
                all.sort_unstable();
                all.dedup();
                all
            })
            .collect();
        let edge = length / (3 * cloth.triangles.len()).max(1) as f32;
        Self {
            distance: cloth.layers,
            cell: edge.max(cloth.layers + APPROACH),
            contacts: Vec::new(),
            joined,
        }
    }

    fn search(&mut self, p: &[Vec3], w: &[f32], triangles: &[[u32; 3]]) {
        let reach = self.distance + APPROACH;
        let cell = |v: f32| (v / self.cell).floor() as i32;
        // Sort the vertices by cell. The key keeps 21 bits of each axis.
        let key = |x: i32, y: i32, z: i32| {
            let part = |v: i32| (i64::from(v) + (1 << 20)) as u64 & 0x1f_ffff;
            part(y) << 42 | part(z) << 21 | part(x)
        };
        let mut order: Vec<(u64, u32)> = p
            .iter()
            .enumerate()
            .map(|(i, p)| (key(cell(p.x), cell(p.y), cell(p.z)), i as u32))
            .collect();
        order.sort_unstable();
        let mut found = Vec::new();
        for (t, ids) in triangles.iter().enumerate() {
            let corners = ids.map(|i| p[i as usize]);
            let [a, b, c] = corners;
            let low = a.min(b).min(c) - Vec3::splat(reach);
            let high = a.max(b).max(c) + Vec3::splat(reach);
            for y in cell(low.y)..=cell(high.y) {
                for z in cell(low.z)..=cell(high.z) {
                    // The cells of a row follow each other.
                    let (first, last) = (key(cell(low.x), y, z), key(cell(high.x), y, z));
                    let start = order.partition_point(|(k, _)| *k < first);
                    for &(k, i) in &order[start..] {
                        if k > last {
                            break;
                        }
                        let q = p[i as usize];
                        if q.cmplt(low).any() || q.cmpgt(high).any() {
                            continue;
                        }
                        if w[i as usize] == 0. && ids.iter().all(|j| w[*j as usize] == 0.) {
                            continue;
                        }
                        let one_place = ids
                            .iter()
                            .any(|j| *j == i || self.joined[i as usize].binary_search(j).is_ok());
                        if one_place {
                            continue;
                        }
                        let Some((weights, _, height)) = over(q, corners) else {
                            continue;
                        };
                        if height.abs() < reach && weights.iter().all(|w| *w > -0.25) {
                            found.push(Contact {
                                vertex: i,
                                triangle: t as u32,
                                side: 1f32.copysign(height),
                            });
                        }
                    }
                }
            }
        }
        found.sort_unstable_by_key(|c| (c.vertex, c.triangle));
        // A vertex that touched this triangle or one beside it keeps its side.
        for contact in &mut found {
            let from = self
                .contacts
                .partition_point(|old| old.vertex < contact.vertex);
            let ids = triangles[contact.triangle as usize];
            let old = self.contacts[from..]
                .iter()
                .take_while(|old| old.vertex == contact.vertex)
                .find(|old| {
                    let other = triangles[old.triangle as usize];
                    ids.iter().any(|i| other.contains(i))
                });
            if let Some(old) = old {
                contact.side = old.side;
            }
        }
        self.contacts = found;
    }

    fn keep_apart(&mut self, step: usize, p: &mut [Vec3], w: &[f32], triangles: &[[u32; 3]]) {
        if step.is_multiple_of(SEARCH) {
            self.search(p, w, triangles);
        }
        for contact in &self.contacts {
            let i = contact.vertex as usize;
            let ids = triangles[contact.triangle as usize].map(|i| i as usize);
            let Some((weights, n, height)) = over(p[i], ids.map(|i| p[i])) else {
                continue;
            };
            let gap = height * contact.side;
            if gap >= self.distance || weights.iter().any(|w| *w < -0.05) {
                continue;
            }
            let sum = w[i]
                + (0..3)
                    .map(|k| weights[k] * weights[k] * w[ids[k]])
                    .sum::<f32>();
            if sum == 0. {
                continue;
            }
            let push = n * (contact.side * 0.5 * (self.distance - gap) / sum);
            p[i] += push * w[i];
            for k in 0..3 {
                p[ids[k]] -= push * (weights[k] * w[ids[k]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tailor::field::Solid;

    /// A square sheet, `n` by `n` cells, held at its top edge or free.
    fn sheet(n: usize, size: f32, held: bool) -> Cloth {
        let step = size / n as f32;
        let id = |r: usize, c: usize| (r * (n + 1) + c) as u32;
        let mut positions = Vec::new();
        let mut free = Vec::new();
        for r in 0..=n {
            for c in 0..=n {
                positions.push(Vec3::new(c as f32 * step, 0., r as f32 * step));
                free.push(if held && r == 0 { 0. } else { 1. });
            }
        }
        let mut triangles = Vec::new();
        let mut flat = Vec::new();
        for r in 0..n {
            for c in 0..n {
                for t in [
                    [id(r, c), id(r + 1, c), id(r, c + 1)],
                    [id(r + 1, c), id(r + 1, c + 1), id(r, c + 1)],
                ] {
                    triangles.push(t);
                    flat.push(t.map(|i| {
                        let p = positions[i as usize];
                        Vec2::new(p.x, p.z)
                    }));
                }
            }
        }
        let weave = Weave {
            mass: 0.25,
            bend: 1.5e-5,
            shear: 40.,
            press: 40.,
        };
        Cloth {
            weaves: vec![weave; triangles.len()],
            clearance: vec![0.003; positions.len()],
            positions,
            triangles,
            flat,
            free,
            cinches: Vec::new(),
            ties: Vec::new(),
            layers: 0.,
            friction: 0.4,
        }
    }

    fn block() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions = (0..8)
            .map(|k| {
                let sign = |bit, r: f32| if k & bit == 0 { -r } else { r };
                Vec3::new(
                    0.15 + sign(1, 0.05),
                    -0.15 + sign(2, 0.1),
                    0.15 + sign(4, 0.05),
                )
            })
            .collect();
        let quads: [[u32; 4]; 6] = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let triangles = quads
            .iter()
            .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
            .collect();
        (positions, triangles)
    }

    #[test]
    fn a_held_sheet_hangs_down_and_keeps_its_length() {
        let (positions, triangles) = block();
        let far = positions
            .iter()
            .map(|p| *p + Vec3::X * 5.)
            .collect::<Vec<_>>();
        let field = Field::new(
            &[Solid {
                positions: &far,
                triangles: &triangles,
            }],
            0.02,
            Vec3::splat(0.05),
        );
        let mut cloth = sheet(12, 0.3, true);
        let schedule = Schedule {
            steps: 2500,
            step: 0.0008,
            drag: 3.,
        };
        cloth.settle(&field, schedule);
        let low = cloth.positions.iter().map(|p| p.y).fold(0., f32::min);
        assert!((-0.303..-0.295).contains(&low), "{low}");
        let (most, _) = cloth.strain();
        assert!(most < 0.005, "{most}");
        // The same input gives the same bytes.
        let mut again = sheet(12, 0.3, true);
        again.settle(&field, schedule);
        assert_eq!(cloth.positions, again.positions);
    }

    #[test]
    fn a_layer_does_not_fall_through_another_one_with_wide_meshes() {
        let (positions, triangles) = block();
        let far: Vec<Vec3> = positions.iter().map(|p| *p + Vec3::X * 5.).collect();
        let solid = Solid {
            positions: &far,
            triangles: &triangles,
        };
        let field = Field::new(&[solid], 0.02, Vec3::splat(0.05));
        // A held sheet, and a small one above it. The vertices are 30 mm apart.
        let mut cloth = sheet(10, 0.3, true);
        cloth.free = vec![0.; cloth.free.len()];
        let mut small = sheet(3, 0.09, false);
        for p in &mut small.positions {
            *p += Vec3::new(0.107, 0.03, 0.093);
        }
        let first = cloth.positions.len() as u32;
        cloth.positions.extend(&small.positions);
        cloth.clearance.extend(&small.clearance);
        cloth.free.extend(&small.free);
        let moved = small.triangles.iter().map(|t| t.map(|i| i + first));
        cloth.triangles.extend(moved);
        cloth.flat.extend(&small.flat);
        cloth.weaves.extend(&small.weaves);
        cloth.layers = 0.006;
        let schedule = Schedule {
            steps: 1200,
            step: 0.0011,
            drag: 2.5,
        };
        cloth.settle(&field, schedule);
        for p in &cloth.positions[first as usize..] {
            assert!((0.004..0.02).contains(&p.y), "{p}");
        }
    }

    #[test]
    fn a_free_sheet_lies_on_a_block_and_folds_at_its_corners() {
        let (positions, triangles) = block();
        let solid = Solid {
            positions: &positions,
            triangles: &triangles,
        };
        let field = Field::new(&[solid], 0.01, Vec3::splat(0.1));
        let mut cloth = sheet(24, 0.3, false);
        cloth.layers = 0.006;
        cloth.settle(
            &field,
            Schedule {
                steps: 1500,
                step: 0.001,
                drag: 4.,
            },
        );
        let top = cloth.positions[(12 * 25 + 12) as usize];
        assert!((top.y - -0.047).abs() < 0.004, "{top}");
        let corner = cloth.positions[0];
        assert!(corner.y < -0.09, "{corner}");
        for p in &cloth.positions {
            assert!(field.sample(*p).0 > 0.001, "{p}");
        }
    }
}

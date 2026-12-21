//! Greedy edge collapse in independent one-rings. Rebuild adjacency at the
//! start of each pass so a candidate never uses a stale topology.
use super::{DetailLevel, ReducedSurface, SurfaceKind};
use crate::{
    HumanResult, Vec3,
    geometry::RenderGeometry,
    rig::{Influence, merge_weights},
};
use std::collections::HashMap;

struct Edge {
    a: usize,
    b: usize,
    cost: f32,
}

fn weight_distance(left: &[Influence], right: &[Influence]) -> f32 {
    // The total variation distance includes influences beyond GPU4.
    1.0 - left
        .iter()
        .filter_map(|a| {
            right
                .iter()
                .find(|b| a.bone == b.bone)
                .map(|b| a.weight.min(b.weight))
        })
        .sum::<f32>()
        .min(1.)
}

struct Rings {
    triangles: Vec<Vec<usize>>,
    neighbors: Vec<Vec<usize>>,
    locked: Vec<bool>,
    edges: Vec<(usize, usize)>,
}

impl Rings {
    fn new(g: &RenderGeometry) -> Self {
        let n = g.positions.len();
        let mut triangles = vec![Vec::new(); n];
        let mut neighbors = vec![Vec::new(); n];
        let mut locked = vec![false; n];
        let mut copies = HashMap::with_capacity(n);
        for (i, &id) in g.render_to_logical.iter().enumerate() {
            if let Some(other) = copies.insert(id, i) {
                locked[i] = true;
                locked[other] = true;
            }
        }
        let mut uses = HashMap::with_capacity(g.indices.len() / 2);
        for (t, tri) in g.indices.as_chunks::<3>().0.iter().enumerate() {
            for i in 0..3 {
                let (a, b) = (tri[i] as usize, tri[(i + 1) % 3] as usize);
                triangles[a].push(t);
                *uses.entry((a.min(b), a.max(b))).or_insert(0_u32) += 1;
            }
        }
        let mut edges = Vec::new();
        for ((a, b), count) in uses {
            neighbors[a].push(b);
            neighbors[b].push(a);
            if count != 2 {
                // Both open and non-manifold edges must keep their exact position.
                locked[a] = true;
                locked[b] = true;
            } else {
                edges.push((a, b));
            }
        }
        Self {
            triangles,
            neighbors,
            locked,
            edges,
        }
    }

    fn cost(
        &self,
        g: &RenderGeometry,
        a: usize,
        b: usize,
        position: Vec3,
        tolerance: f32,
    ) -> Option<f32> {
        // Link condition. Do not join the opposite walls of a thin opening.
        if self.neighbors[a]
            .iter()
            .filter(|v| self.neighbors[b].contains(v))
            .count()
            != 2
        {
            return None;
        }
        let uv = if self.locked[a] {
            g.uvs[a]
        } else {
            (g.uvs[a] + g.uvs[b]) * 0.5
        };
        let mut error = 0.0;
        for &t in self.triangles[a].iter().chain(&self.triangles[b]) {
            let ids = g.indices.as_chunks::<3>().0[t].map(|i| i as usize);
            let [p, q, r] = ids.map(|i| g.positions[i]);
            let normal = (q - p).cross(r - p);
            let d = normal.normalize_or_zero().dot(position - p);
            if d.abs() > tolerance {
                return None;
            }
            error += d * d;
            if ids.contains(&a) && ids.contains(&b) {
                continue;
            }
            let moved = |i| i == a || i == b;
            let [x, y, z] = ids.map(|i| if moved(i) { position } else { g.positions[i] });
            let new = (y - x).cross(z - x);
            if normal.dot(new) <= normal.length_squared() * 0.04 {
                return None;
            }
            let [p, q, r] = ids.map(|i| g.uvs[i]);
            let [x, y, z] = ids.map(|i| if moved(i) { uv } else { g.uvs[i] });
            let before = (q - p).perp_dot(r - p);
            let after = (y - x).perp_dot(z - x);
            if before != 0. && before * after <= 0. {
                return None;
            }
        }
        Some(error)
    }
}

pub(super) fn simplify(
    surface: &mut ReducedSurface,
    kind: SurfaceKind,
    level: DetailLevel,
) -> HumanResult<()> {
    let (fraction, mut tolerance, bend) = match level {
        DetailLevel::L0 => return Ok(()),
        DetailLevel::L1 => (0.53, 0.0016, 0.18),
        DetailLevel::L2 => (0.25, 0.0040, 0.32),
        DetailLevel::L3 => (0.10, 0.0100, 0.48),
    };
    if matches!(kind, SurfaceKind::Garment) {
        tolerance *= 0.75;
    }
    let g = &mut surface.geometry;
    let weights = &mut surface.weights;
    let close_skin = level != DetailLevel::L3 && matches!(kind, SurfaceKind::Hm08Body);
    let protected = close_skin.then(|| {
        g.uvs
            .iter()
            .map(|&uv| crate::profile::hm08::layout::contact_island(uv, level == DetailLevel::L1))
            .collect::<Vec<_>>()
    });
    let target = ((g.indices.len() / 3) as f32 * fraction) as usize;
    for _ in 0..24 {
        let mut remaining = g.indices.len() / 3;
        if remaining <= target + 1 {
            break;
        }
        let rings = Rings::new(g);
        let mut candidates = Vec::with_capacity(rings.edges.len());
        for &(mut a, mut b) in &rings.edges {
            if protected.as_ref().is_some_and(|fixed| fixed[a] || fixed[b]) {
                continue;
            }
            if rings.locked[b] {
                std::mem::swap(&mut a, &mut b);
            }
            if rings.locked[b] || rings.neighbors[b].len() < 3 {
                continue;
            }
            let difference = if weights.is_empty() {
                0.
            } else {
                weight_distance(&weights[a], &weights[b])
            };
            if difference > bend {
                continue;
            }
            let length = g.positions[a].distance_squared(g.positions[b]);
            let point = if rings.locked[a] {
                g.positions[a]
            } else {
                (g.positions[a] + g.positions[b]) * 0.5
            };
            let Some(error) = rings.cost(g, a, b, point, tolerance) else {
                continue;
            };
            let cost = error + length * (0.012 + difference * difference);
            candidates.push(Edge { a, b, cost });
        }
        if candidates.is_empty() {
            break;
        }
        candidates.sort_unstable_by(|x, y| {
            x.cost
                .total_cmp(&y.cost)
                .then_with(|| (x.a, x.b).cmp(&(y.a, y.b)))
        });
        let mut taken = vec![false; g.positions.len()];
        let mut remap: Vec<u32> = (0..g.positions.len() as u32).collect();
        for Edge { a, b, .. } in candidates {
            if taken[a] || taken[b] {
                continue;
            }
            for &i in rings.neighbors[a].iter().chain(&rings.neighbors[b]) {
                taken[i] = true;
            }
            remap[b] = a as u32;
            if !rings.locked[a] {
                g.positions[a] = (g.positions[a] + g.positions[b]) * 0.5;
                if close_skin {
                    g.normals[a] = (g.normals[a] + g.normals[b]).normalize_or(g.normals[a]);
                }
                g.uvs[a] = (g.uvs[a] + g.uvs[b]) * 0.5;
                if !weights.is_empty() {
                    let influences = weights[a].iter().chain(&weights[b]).copied().collect();
                    weights[a] = merge_weights(influences, a)?;
                }
            }
            remaining -= 2;
            if remaining <= target + 1 {
                break;
            }
        }
        let mut indices = Vec::with_capacity(remaining * 3);
        for tri in g.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| remap[i as usize]);
            if a != b && b != c && c != a {
                indices.extend([a, b, c]);
            }
        }
        g.indices = indices;
    }
    Ok(())
}

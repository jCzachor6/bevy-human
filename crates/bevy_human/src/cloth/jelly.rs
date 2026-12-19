//! Fitted tetrahedral domains and the embedded hm08 contact surface.
use super::{
    HumanSoftBody,
    topology::{Rows, Topology, graph},
};
use bevy::prelude::*;
use human_core::{build::GeneratedHuman, rig::FittedRig};
use std::collections::{BTreeMap, BTreeSet};

const WIDTH: usize = 6;
const DEPTH: usize = 5;
pub(super) const NODES: usize = 2 * WIDTH * WIDTH * DEPTH;
pub(super) const RADIUS: f32 = 0.003;

// Each element lists corners of a unit cube, using the bits x, y, z.
// Reflect the decomposition on alternate cells so the shared faces match.
const CELLS: [[usize; 4]; 5] = [
    [0, 1, 3, 5],
    [0, 3, 2, 6],
    [0, 4, 5, 6],
    [7, 3, 5, 6],
    [0, 3, 5, 6],
];

#[derive(Component, Clone, Copy)]
pub(crate) struct Profile {
    pub firmness: f32,
    pub eligible: bool,
}

#[derive(Default)]
pub(super) struct Jelly {
    pub tets: Vec<[u32; 4]>,
    pub graph: Rows,
    pub inverse: Vec<[f32; 4]>,
    pub material: Vec<[f32; 4]>,
    pub damping: f32,
    pub chest: usize,
    pub surface: Vec<usize>,
    pub embedding: Vec<[u32; 8]>,
    pub vertices: Vec<[u32; 8]>,
    pub corners: Vec<[u32; 4]>,
    pub body_len: usize,
    pub lift: Vec<f32>,
    // Triangles on the skin, before garment masking. Indices are local to surface.
    faces: Vec<[u32; 3]>,
    positions: Vec<Vec3>,
    pub grid: Vec<Vec3>,
    pub mass: Vec<f32>,
    pub pinned: Vec<bool>,
}

struct Domain {
    start: usize,
    lo: Vec3,
    cell: Vec3,
}
impl Domain {
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        self.start + (z * WIDTH + y) * WIDTH + x
    }
    fn elements(&self, x: usize, y: usize, z: usize) -> [[usize; 4]; 5] {
        let parity = (x + y + z) % 2;
        CELLS.map(|tet| {
            tet.map(|c| {
                let k = c ^ parity;
                self.index(x + (k & 1), y + ((k >> 1) & 1), z + (k >> 2))
            })
        })
    }
    fn embed(&self, p: Vec3, nodes: &[Vec3], strength: f32) -> Result<[u32; 8], String> {
        let coords = ((p - self.lo) / self.cell).clamp(
            Vec3::ZERO,
            Vec3::new((WIDTH - 1) as f32, (WIDTH - 1) as f32, (DEPTH - 1) as f32),
        );
        let p = self.lo + coords * self.cell;
        let [x, y, z] = coords.as_uvec3().to_array();
        for ids in self.elements(
            (x as usize).min(WIDTH - 2),
            (y as usize).min(WIDTH - 2),
            (z as usize).min(DEPTH - 2),
        ) {
            let [a, b, c, d] = ids.map(|i| nodes[i]);
            let v = Mat3::from_cols(b - a, c - a, d - a).inverse() * (p - a);
            let weights = Vec4::new(1. - v.element_sum(), v.x, v.y, v.z);
            if weights.min_element() >= -1e-4 {
                let w = weights.max(Vec4::ZERO);
                let mut out = [0; 8];
                out[..4].copy_from_slice(&ids.map(|i| i as u32));
                out[4..].copy_from_slice(
                    &(w * (strength / w.element_sum()))
                        .to_array()
                        .map(f32::to_bits),
                );
                return Ok(out);
            }
        }
        Err("cannot embed the fitted hm08 surface".into())
    }
}

impl Jelly {
    fn domain(&mut self, points: impl Iterator<Item = Vec3>, young: f32) -> Result<Domain, String> {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for p in points {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        if !(hi - lo).is_finite() || (hi - lo).min_element() < 0.01 {
            return Err("degenerate hm08 chest region".into());
        }
        let grid = Domain {
            start: self.grid.len(),
            lo,
            cell: (hi - lo) / Vec3::new((WIDTH - 1) as f32, (WIDTH - 1) as f32, (DEPTH - 1) as f32),
        };
        for z in 0..DEPTH {
            for y in 0..WIDTH {
                for x in 0..WIDTH {
                    self.grid
                        .push(lo + Vec3::new(x as f32, y as f32, z as f32) * grid.cell);
                    self.pinned.push(z == 0);
                    self.mass.push(0.);
                }
            }
        }
        let poisson = 0.37;
        for z in 0..DEPTH - 1 {
            let e = young * (1. + 0.7 * (1. - z as f32 / (DEPTH - 2) as f32));
            let mu = e / (2. * (1. + poisson));
            let lambda = e * poisson / ((1. + poisson) * (1. - 2. * poisson));
            for y in 0..WIDTH - 1 {
                for x in 0..WIDTH - 1 {
                    for mut ids in grid.elements(x, y, z) {
                        let [a, b, c, d] = ids.map(|i| self.grid[i]);
                        let mut dm = Mat3::from_cols(b - a, c - a, d - a);
                        if dm.determinant() < 0. {
                            ids.swap(1, 2);
                            dm = Mat3::from_cols(c - a, b - a, d - a);
                        }
                        let volume = dm.determinant() / 6.;
                        if !volume.is_finite() || volume < 1e-10 {
                            return Err("degenerate Jelly tetrahedron".into());
                        }
                        self.tets.push(ids.map(|i| i as u32));
                        for i in ids {
                            self.mass[i] += volume * 520. / 4.;
                        }
                        self.material.push([volume, mu, lambda, 0.]);
                        let inv = dm.inverse();
                        self.inverse
                            .extend((0..3).map(|i| inv.row(i).extend(0.).to_array()));
                    }
                }
            }
        }
        Ok(grid)
    }

    /// A single fitted volume with an inner core that follows the head.
    pub fn afro(points: &[Vec3], stiffness: f32) -> Result<Self, String> {
        let mut result = Self::default();
        let domain = result.domain(points.iter().copied(), 2200. * stiffness)?;
        let half = domain.cell
            * Vec3::new((WIDTH - 1) as f32, (WIDTH - 1) as f32, (DEPTH - 1) as f32)
            * 0.5;
        let radius = |p: Vec3| ((p - domain.lo - half) / half).length();
        for (i, &node) in result.grid.iter().enumerate() {
            result.pinned[i] = radius(node) < 0.82;
            // A porous shell is lighter than the same volume of tissue.
            result.mass[i] *= 0.20;
        }
        for &p in points {
            let w = ((radius(p) - 0.58) / 0.42).clamp(0., 1.);
            result
                .embedding
                .push(domain.embed(p, &result.grid, w * w * (3. - 2. * w))?);
        }
        Ok(result)
    }

    pub fn fit(
        human: &GeneratedHuman,
        rig: &FittedRig,
        profile: Profile,
        settings: HumanSoftBody,
    ) -> Result<Self, String> {
        if !profile.eligible {
            return Err("Jelly requires the adult hm08 body without a proxy".into());
        }
        if ![settings.stiffness, settings.damping]
            .into_iter()
            .all(|v| (0.5..=2.).contains(&v))
        {
            return Err("Jelly multipliers must be in 0.5..=2".into());
        }
        let bone = |name: &str| {
            rig.bones
                .iter()
                .position(|b| b.name == name)
                .ok_or_else(|| format!("missing {name}"))
        };
        let [left, right] = human_core::profile::ual1::BREASTS;
        let sides = [bone(left)?, bone(right)?];
        let mut result = Self {
            chest: bone(human_core::profile::ual1::CHEST)?,
            damping: 28. * settings.damping,
            body_len: human.body.positions.len(),
            ..default()
        };
        let body = &human.body;
        // The helper geometry has bone weights too. Only use physical skin triangles.
        let triangles: Vec<_> = body
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .chain(human.masked_body_indices.as_chunks::<3>().0)
            .copied()
            .collect();
        let logical = |r: u32| body.render_to_logical[r as usize] as usize;
        let visible: BTreeSet<_> = triangles.iter().flatten().copied().map(logical).collect();
        let weights: Vec<_> = rig
            .weights
            .iter()
            .map(|list| {
                sides.map(|side| {
                    list.iter()
                        .find(|i| i.bone as usize == side)
                        .map_or(0., |i| i.weight)
                })
            })
            .collect();
        let mut domains = Vec::new();
        for side in [0, 1] {
            let points = visible
                .iter()
                .copied()
                .filter(|&i| weights[i][side] >= 0.15)
                .map(|i| human.logical_positions[i]);
            domains.push(result.domain(
                points,
                (4900. + 13500. * profile.firmness) * settings.stiffness,
            )?);
        }
        let active = |i: usize| weights[i].into_iter().any(|w| w > 0.065);
        let mut patch = BTreeSet::new();
        for face in &triangles {
            let ids = face.map(logical);
            if ids.into_iter().any(active) {
                patch.extend(ids);
            }
        }
        let mut local = BTreeMap::new();
        let mut uv_ids = BTreeMap::new();
        let mut render_faces = Vec::new();
        let mut uv_to_local = Vec::new();
        for face in &triangles {
            if !face.iter().any(|&r| patch.contains(&logical(r))) {
                continue;
            }
            let mut ids = [0; 3];
            let mut uv = [0; 3];
            for (k, &r) in face.iter().enumerate() {
                let i = logical(r);
                ids[k] = *local.entry(i).or_insert_with(|| {
                    result.surface.push(r as usize);
                    result.positions.push(human.logical_positions[i]);
                    (result.surface.len() - 1) as u32
                });
                uv[k] = *uv_ids.entry(r).or_insert_with(|| {
                    uv_to_local.push((r, ids[k]));
                    (uv_to_local.len() - 1) as u32
                });
            }
            result.faces.push(ids);
            render_faces.push(uv);
        }
        let normal_rows = Rows::corners(&result.faces, local.len());
        let uv_rows = Rows::corners(&render_faces, uv_to_local.len());
        for (r, id) in uv_to_local {
            let uv = body.uvs[r as usize];
            let start = result.corners.len() as u32;
            let mut append = |rows: &Rows, fs: &[[u32; 3]], i: usize| {
                for &k in &rows.indices[rows.offsets[i] as usize..rows.offsets[i + 1] as usize] {
                    let [a, b, c] = fs[k as usize / 3];
                    result.corners.push([a, b, c, 0]);
                }
                result.corners.len() as u32
            };
            let mid = append(&normal_rows, &result.faces, id as usize);
            let end = append(&uv_rows, &render_faces, result.vertices.len());
            result.vertices.push([
                id,
                start,
                mid,
                end,
                uv.x.to_bits(),
                uv.y.to_bits(),
                r,
                patch.contains(&logical(r)) as u32,
            ]);
        }
        for (&r, &p) in result.surface.iter().zip(&result.positions) {
            let w = weights[logical(r as u32)];
            let side = usize::from(w[1] > w[0]);
            let t = ((w[side] - 0.065) / 0.48).clamp(0., 1.);
            result
                .embedding
                .push(domains[side].embed(p, &result.grid, t * t * (3. - 2. * t))?);
        }
        Ok(result)
    }

    // Only release the front over the fitted patch at or above the belt
    // line. Resolve the initial overlap along the hm08 forward axis before
    // recording the membrane rest metric and hinge angles.
    pub fn fit_tunic(
        &self,
        rest: &mut [Vec3],
        pins: &mut [bool],
        faces: &[[u32; 3]],
        belt_top_y: f32,
    ) {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for (p, w) in self.positions.iter().zip(&self.embedding) {
            if w[4..].iter().any(|&a| a != 0) {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
        }
        let front: Vec<_> = rest
            .iter()
            .map(|p| {
                p.y >= belt_top_y
                    && p.x >= lo.x
                    && p.x <= hi.x
                    && p.y >= lo.y
                    && p.y <= hi.y
                    && p.z > lo.z.lerp(hi.z, 0.28)
            })
            .collect();
        for (i, &release) in front.iter().enumerate() {
            if release {
                pins[i] = false;
            }
        }
        for _ in 0..4 {
            let mut lifts = vec![0.0f32; rest.len()];
            for &f in faces {
                let ids = f.map(|i| i as usize);
                if !ids.iter().any(|&i| front[i]) {
                    continue;
                }
                let [a, b, c] = ids.map(|i| rest[i]);
                // Project only onto the front of the tunic. At the side seam
                // the same ray can hit several folds. Pushing those almost
                // edge-on triangles forward stretches the seam on each pass.
                let normal = (b - a).cross(c - a);
                if normal.z < 0.5 * normal.length() {
                    continue;
                }
                let m = Mat2::from_cols((b - a).truncate(), (c - a).truncate());
                if m.determinant().abs() < 1e-8 {
                    continue;
                }
                let inv = m.inverse();
                let min = a.min(b).min(c);
                let max = a.max(b).max(c);
                for p in &self.positions {
                    if p.x < min.x || p.x > max.x || p.y < min.y || p.y > max.y {
                        continue;
                    }
                    let uv = inv * (*p - a).truncate();
                    let weights = [1. - uv.x - uv.y, uv.x, uv.y];
                    if weights.iter().any(|&w| w < -1e-5) {
                        continue;
                    }
                    let z = a.z + uv.x * (b.z - a.z) + uv.y * (c.z - a.z);
                    let missing = p.z + RADIUS - z;
                    if missing <= 0. || missing > 0.045 {
                        continue;
                    }
                    let denom: f32 = ids
                        .iter()
                        .zip(weights)
                        .filter(|(i, _)| front[**i])
                        .map(|(_, w)| w * w)
                        .sum();
                    for (i, w) in ids.into_iter().zip(weights) {
                        if front[i] {
                            lifts[i] = lifts[i].max((missing * w / denom.max(0.1)).min(0.015));
                        }
                    }
                }
            }
            for (p, lift) in rest.iter_mut().zip(lifts) {
                p.z += lift;
            }
        }
    }

    pub fn attach(
        mut self,
        t: &mut Topology,
        simulated: Option<&human_core::geometry::RenderGeometry>,
    ) {
        // Solver order: tunic, two solids, embedded skin.
        let s = t.simulated;
        let offset = s as u32;
        let skin = (t.rest.len() + NODES) as u32;
        if let Some(g) = simulated {
            self.lift = (0..s)
                .map(|i| t.rest[i].z - g.positions[t.representative[i]].z)
                .collect();
        }
        let mut edges = BTreeSet::new();
        let mut add_edge = |a: u32, b: u32| {
            edges.insert([a.min(b), a.max(b)]);
        };
        for tet in &mut self.tets {
            for k in 0..4 {
                for &other in &tet[k + 1..] {
                    add_edge(tet[k], other);
                }
            }
            for id in tet.iter_mut() {
                *id += offset;
            }
        }
        for bind in &mut self.embedding {
            for v in &mut bind[..4] {
                *v += offset;
            }
        }
        self.graph = graph(NODES, &edges.into_iter().collect::<Vec<_>>());
        t.mass.splice(s..s, self.mass.drain(..));
        t.pinned.splice(s..s, self.pinned.drain(..));
        t.rest.splice(s..s, self.grid.drain(..));
        t.mass.resize(skin as usize + self.surface.len(), 0.);
        t.rest.append(&mut self.positions);
        t.pinned.extend(
            self.embedding
                .iter()
                .map(|b| b[4..].iter().all(|&x| x == 0)),
        );
        for f in &mut t.contact_faces {
            for i in &mut f[..3] {
                if *i >= offset {
                    *i += NODES as u32;
                }
            }
        }
        if s > 0 {
            t.contact_faces.extend(
                self.faces
                    .iter()
                    .map(|&[a, b, c]| [skin + a, skin + b, skin + c, 1]),
            );
            t.rebuild_contacts();
        }
        self.faces.clear();
        t.jelly = Some(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_volume_is_conforming_and_reproduces_affine_motion() {
        let mut jelly = Jelly::default();
        let lo = Vec3::new(-0.15, 1.2, 0.02);
        let size = Vec3::new(0.13, 0.16, 0.1);
        let grid = jelly.domain([lo, lo + size].into_iter(), 10000.).unwrap();
        let mut faces = BTreeMap::new();
        for nodes in &jelly.tets {
            for [i, j, k] in [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]] {
                let mut face = [nodes[i], nodes[j], nodes[k]];
                face.sort_unstable();
                *faces.entry(face).or_insert(0) += 1;
            }
            // Sample inside every tetrahedron, including reflected cells.
            let p = nodes.iter().map(|&i| jelly.grid[i as usize]).sum::<Vec3>() * 0.25;
            let bind = grid.embed(p, &jelly.grid, 0.75).unwrap();
            let motion = |v: Vec3| v * Vec3::new(0.5, 1.2, 0.8) + Vec3::X;
            let displacement = (0..4)
                .map(|k| motion(jelly.grid[bind[k] as usize]) * f32::from_bits(bind[k + 4]))
                .sum::<Vec3>();
            assert!(displacement.abs_diff_eq(0.75 * motion(p), 1e-6));
        }
        assert!(faces.values().all(|&n| n == 1 || n == 2));
        let boundary = 4 * (WIDTH - 1) * ((WIDTH - 1) + 2 * (DEPTH - 1));
        assert_eq!(faces.values().filter(|&&n| n == 1).count(), boundary);
        let volume: f32 = jelly.material.iter().map(|m| m[0]).sum();
        assert!((volume - size.element_product()).abs() < 1e-7);
        assert_eq!(jelly.pinned.iter().filter(|&&p| p).count(), WIDTH * WIDTH);
    }
}

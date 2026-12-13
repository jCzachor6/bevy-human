//! Build guides in fitted hm08 space. Simulate logical points once per UV seam.
use super::super::{
    Topology,
    jelly::Jelly,
    topology::{Rows, graph},
};
use super::{HumanHair, Kind};
use bevy::prelude::*;
use human_core::{geometry::RenderGeometry, rig::FittedRig};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::cloth) struct Rods {
    pub segments: Vec<[u32; 2]>,
    pub stretch: Vec<[f32; 4]>,
    pub bends: Vec<[u32; 4]>,
    pub curvature: Vec<[f32; 4]>,
}

#[derive(Default)]
pub(in crate::cloth) struct Guides {
    pub points: Vec<Vec3>,
    pub mass: Vec<f32>,
    pub pinned: Vec<bool>,
    pub rods: Rods,
    pub volume: Option<Box<Jelly>>,
    pub graph: Rows,
    // Either four tetrahedral weights, or the two ends of each of two
    // adjacent guides. Their sum fades the deformation into the scalp.
    pub weights: Vec<[u32; 8]>,
}

impl Guides {
    fn connect(&mut self, a: usize, b: usize, k: f32) {
        let length = self.points[a].distance(self.points[b]);
        if length > 1e-5 {
            self.rods.segments.push([a as u32, b as u32]);
            self.rods.stretch.push([length, k, 0., 0.]);
        }
    }

    fn strand(&mut self, curve: &[Vec3], mass: f32, stretch: f32, bend: f32) -> usize {
        let start = self.points.len();
        for (i, &p) in curve.iter().enumerate() {
            let b = start + i;
            self.points.push(p);
            self.pinned.push(i < 2);
            let t = i as f32 / (curve.len() - 1) as f32;
            self.mass.push(mass * (1. - 0.28 * t));
            if i >= 1 {
                self.connect(b - 1, b, stretch);
            }
            if i >= 2 {
                let l0 = curve[i - 1].distance(curve[i - 2]);
                let l1 = p.distance(curve[i - 1]);
                self.rods
                    .bends
                    .push([(b - 2) as u32, (b - 1) as u32, b as u32, 0]);
                self.rods
                    .curvature
                    .push([bend * l0 * l1 * (1. - 0.4 * t), l0, l1, 0.]);
            }
        }
        start
    }

    fn bind(
        &mut self,
        i: usize,
        base: [usize; 2],
        along: f32,
        across: f32,
        strength: f32,
        steps: usize,
    ) {
        let k = (along as usize).min(steps - 2);
        let t = (along - k as f32).clamp(0., 1.);
        let [a, b] = base.map(|v| (v + k) as u32);
        let [w, x, y, z] = [
            (1. - t) * (1. - across),
            t * (1. - across),
            (1. - t) * across,
            t * across,
        ]
        .map(|w| (w * strength).to_bits());
        self.weights[i] = [a, a + 1, b, b + 1, w, x, y, z];
    }

    fn build_graph(&mut self) {
        let mut edges = BTreeSet::new();
        if let Some(solid) = &self.volume {
            for ids in &solid.tets {
                for (i, &a) in ids.iter().enumerate() {
                    for &b in &ids[i + 1..] {
                        edges.insert([a.min(b), a.max(b)]);
                    }
                }
            }
        }
        edges.extend(self.rods.segments.iter().copied());
        edges.extend(self.rods.bends.iter().map(|b| [b[0], b[2]]));
        self.graph = graph(self.points.len(), &edges.into_iter().collect::<Vec<_>>());
    }

    fn short(&mut self, points: &[Vec3], faces: &[[u32; 3]], stiffness: f32) {
        // short01 has one continuous scalp and separate small textured tufts.
        // Pick the end nearest the scalp as each tuft's fixed root.
        let (lo, hi) = bounds(points);
        let center = (hi + lo) * 0.5;
        let mut adjacency = vec![Vec::new(); points.len()];
        for &[a, b, c] in faces {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                adjacency[i as usize].push(j as usize);
                adjacency[j as usize].push(i as usize);
            }
        }
        let mut seen = vec![false; points.len()];
        for v in 0..points.len() {
            if seen[v] {
                continue;
            }
            let mut ids = vec![v];
            seen[v] = true;
            let mut k = 0;
            while k < ids.len() {
                for &j in &adjacency[ids[k]] {
                    if !seen[j] {
                        seen[j] = true;
                        ids.push(j);
                    }
                }
                k += 1;
            }
            if !(3..=32).contains(&ids.len()) {
                continue;
            }
            let distance = |i: usize| ((points[i] - center) / (hi - lo)).length_squared();
            let &root = ids
                .iter()
                .min_by(|&&i, &&j| distance(i).total_cmp(&distance(j)))
                .unwrap();
            let origin = points[root];
            let span = ids
                .iter()
                .map(|&i| points[i] - origin)
                .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
                .unwrap();
            if span.length() < 0.008 {
                continue;
            }
            let curve = [
                origin,
                origin + span / 3.,
                origin + span * (2. / 3.),
                origin + span,
            ];
            let start = self.strand(&curve, 0.0007, 80. * stiffness, 20. * stiffness);
            for &i in &ids {
                let t = ((points[i] - origin).dot(span) / span.length_squared()).clamp(0., 1.);
                self.bind(i, [start; 2], t * 3., 0., smooth(t), 4);
            }
        }
    }

    fn flowing(&mut self, kind: Kind, points: &[Vec3], height: f32, stiffness: f32) {
        let (lo, hi) = bounds(points);
        let (lanes, steps, offset, mass, stretch, bend) = match kind {
            Kind::Long => (13, 25, 0.56, 0.0011, 125., 21.),
            Kind::Ponytail => (5, 15, 0.23, 0.0013, 145., 25.),
            Kind::Braid => (1, 19, 0.87, 0.0020, 245., 48.),
            _ => unreachable!(),
        };
        let crown = hi.y - height * offset;
        let dy = (crown - lo.y) / (steps - 1) as f32;
        // Fit horizontal cross sections to the rear hair. For the ponytail
        // exclude the skull cap, which overlaps the tie in height.
        let mut slices = Vec::new();
        for i in 0..steps {
            let y = crown - dy * i as f32;
            let mut row: Vec<_> = points
                .iter()
                .filter(|p| (p.y - y).abs() < dy * 0.88)
                .copied()
                .collect();
            let z = row.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
            if kind == Kind::Ponytail {
                row.retain(|p| p.z < z + height * 0.245 && p.x.abs() < height * 0.19);
            }
            if kind == Kind::Braid {
                row.retain(|p| p.z < z + height * 0.32 && p.x.abs() < height * 0.25);
            }
            if kind == Kind::Long {
                row.retain(|p| p.z < z + height * 0.37);
            }
            if row.len() < 2 {
                row = points
                    .iter()
                    .filter(|p| (p.y - y).abs() < dy * 1.6)
                    .copied()
                    .collect();
            }
            let (left, right) = bounds(&row);
            slices.push((left, right, row));
        }
        let mut starts = Vec::new();
        for lane in 0..lanes {
            let u = if lanes == 1 {
                0.5
            } else {
                lane as f32 / (lanes - 1) as f32
            };
            let mut curve = Vec::new();
            for (i, (left, right, row)) in slices.iter().enumerate() {
                let x = left.x.lerp(right.x, u);
                let mut z = (left.z + right.z) * 0.5;
                if kind == Kind::Long {
                    // A smooth depth estimate over the back of the head and shoulders.
                    let mut weight = 0.;
                    let mut depth = 0.;
                    for p in row {
                        let w = (-(p.x - x).powi(2) / (0.10 * height).powi(2)).exp();
                        weight += w;
                        depth += p.z * w;
                    }
                    if weight > 0.0001 {
                        z = depth / weight;
                    }
                }
                curve.push(Vec3::new(x, crown - i as f32 * dy, z));
            }
            for _ in 0..2 {
                let previous = curve.clone();
                for i in 1..steps - 1 {
                    curve[i] = (previous[i - 1] + previous[i] * 2. + previous[i + 1]) * 0.25;
                }
            }
            let start = self.strand(&curve, mass, stretch * stiffness, bend * stiffness);
            if let Some(&prev) = starts.last() {
                for k in 2..steps {
                    self.connect(
                        prev + k,
                        start + k,
                        stiffness * if kind == Kind::Long { 20. } else { 48. },
                    );
                }
            }
            starts.push(start);
        }
        for (i, &p) in points.iter().enumerate() {
            let t = ((crown - p.y) / dy).clamp(0., (steps - 1) as f32);
            let k = (t as usize).min(steps - 2);
            let station = |a: usize| self.points[a + k].lerp(self.points[a + k + 1], t - k as f32);
            let left = station(0);
            let right = station(starts[lanes - 1]);
            let across =
                ((p.x - left.x) / (right.x - left.x).max(0.001)).clamp(0., 1.) * (lanes - 1) as f32;
            let a = (across as usize).min(lanes.saturating_sub(2));
            let b = (a + 1).min(lanes - 1);
            let mut strength = smooth((t - 0.8) / 2.);
            if kind == Kind::Ponytail {
                // Keep the gathered cap and the hair tie attached to Head.
                let band = smooth((left.z + height * 0.2 - p.z) / (height * 0.1))
                    * smooth((height * 0.21 - p.x.abs()) / (height * 0.065));
                strength *= band.lerp(1., smooth((t - 6.) / 2.5));
            }
            self.bind(
                i,
                [starts[a], starts[b]],
                t,
                across - a as f32,
                strength,
                steps,
            );
        }
    }
}

fn bounds(ps: &[Vec3]) -> (Vec3, Vec3) {
    ps.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(lo, hi), &p| (lo.min(p), hi.max(p)),
    )
}

fn smooth(t: f32) -> f32 {
    let v = t.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

// The high bit denotes a skinned sample. Other indices refer directly to the
// post-solve positions of the current tinyNeDO shirt and embedded Jelly skin.
#[derive(Default)]
pub(in crate::cloth) struct Surface {
    pub faces: Vec<[u32; 4]>,
    pub samples: Vec<(bool, usize)>,
    pub stride: usize,
}

impl Surface {
    fn build(
        human: &human_core::build::GeneratedHuman,
        suit: Option<&RenderGeometry>,
        live: Option<&Topology>,
        chest: Vec3,
        scale: f32,
    ) -> Self {
        let mut out = Self::default();
        let body = &human.body;
        let mut ids = BTreeMap::new();
        if let Some(t) = live {
            out.stride = t.rest.len();
            if let Some(j) = &t.jelly {
                let start = t.rest.len() - j.surface.len();
                for (i, &r) in j.surface.iter().enumerate() {
                    ids.insert((false, body.render_to_logical[r]), (start + i) as u32);
                }
            }
        }
        let mut add = |shirt: bool, g: &RenderGeometry, f: [u32; 3]| {
            let points = f.map(|i| (g.positions[i as usize] - chest) / scale);
            // The head and arms have separate colliders. Exclude the sleeves
            // and the lower body from the front/back torso depth field.
            let center = points.into_iter().sum::<Vec3>() / 3.;
            if !(-0.49..=0.15).contains(&center.y) || center.x.abs() > 0.202 {
                return;
            }
            let [a, b, c] = f.map(|i| {
                let v = g.render_to_logical[i as usize];
                *ids.entry((shirt, v)).or_insert_with(|| {
                    out.samples.push((shirt, i as usize));
                    (out.samples.len() - 1) as u32 | 0x80000000
                })
            });
            out.faces.push([a, b, c, 0]);
        };
        for &face in body
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .chain(human.masked_body_indices.as_chunks::<3>().0)
        {
            add(false, body, face);
        }
        if let Some(t) = live.filter(|t| t.shirt > 0) {
            out.faces
                .extend(t.faces.iter().map(|&[a, b, c]| [a, b, c, 0]));
        } else if let Some(g) = suit {
            for &f in g.indices.as_chunks::<3>().0 {
                if f.iter().all(|&r| {
                    g.render_to_logical[r as usize] < super::super::topology::SHIRT as u32
                }) {
                    add(true, g, f);
                }
            }
        }
        out
    }
}

pub(in crate::cloth) struct Fit {
    pub kind: Kind,
    pub settings: HumanHair,
    pub guides: Guides,
    pub logical: Vec<Vec3>,
    pub vertices: Vec<[u32; 8]>,
    pub corners: Vec<[u32; 4]>,
    pub joints: [usize; 9],
    pub scale: f32,
    pub chest: Vec3,
    pub surface: Surface,
}

impl Fit {
    // At the tie the fitted frame follows Head. Lower down the back the
    // torso determines its direction. A head turn must not drive the tips
    // straight through the chest before the solver has taken a step.
    pub fn fall(&self, p: Vec3) -> f32 {
        if !self.kind.flowing() {
            return 0.;
        }
        let height = self.guides.points[1].y - p.y;
        let range = if self.kind == Kind::Ponytail {
            0.25
        } else {
            0.20
        };
        smooth(height / (range * self.scale)) * 0.94
    }

    pub(super) fn new(
        kind: Kind,
        settings: HumanHair,
        g: &RenderGeometry,
        human: &human_core::build::GeneratedHuman,
        rig: &FittedRig,
        suit: Option<&RenderGeometry>,
        live: Option<&Topology>,
    ) -> Result<Self, String> {
        if ![settings.stiffness, settings.damping]
            .into_iter()
            .all(|v| (0.5..=2.).contains(&v))
        {
            return Err("hair multipliers must be in 0.5..=2".into());
        }
        let mut joints = [0; 9];
        for (i, name) in [
            "Head",
            "neck_01",
            "spine_03",
            "upperarm_l",
            "lowerarm_l",
            "hand_l",
            "upperarm_r",
            "lowerarm_r",
            "hand_r",
        ]
        .into_iter()
        .enumerate()
        {
            joints[i] = rig
                .bones
                .iter()
                .position(|b| b.name == name)
                .ok_or_else(|| format!("missing {name}"))?;
        }
        let count = match kind {
            Kind::Long => 3239,
            Kind::Short => 2984,
            Kind::Ponytail => 3718,
            Kind::Braid => 4493,
            Kind::Afro => 2196,
        };
        let map = &g.render_to_logical;
        if map.len() != g.positions.len()
            || map.len() != g.uvs.len()
            || !g.indices.len().is_multiple_of(3)
            || g.indices.iter().any(|&v| v as usize >= map.len())
        {
            return Err("invalid hair geometry".into());
        }
        let mut logical = vec![Vec3::NAN; count];
        for (&idx, &p) in map.iter().zip(&g.positions) {
            *logical
                .get_mut(idx as usize)
                .ok_or("unexpected hair topology")? = p;
        }
        if logical.iter().any(|v| !v.is_finite()) {
            return Err("incomplete hair mesh".into());
        }
        let render_faces = g.indices.as_chunks::<3>().0;
        let faces: Vec<_> = render_faces
            .iter()
            .map(|f| f.map(|r| map[r as usize]))
            .collect();
        let (mut vertices, corners) = super::super::gpu::shading_tables(
            map,
            &faces,
            &Rows::corners(&faces, count),
            render_faces,
            &Rows::corners(render_faces, map.len()),
            |r| g.uvs[r].to_array(),
        );
        let head = rig.rest_globals[joints[0]].w_axis.truncate();
        let chest = rig.rest_globals[joints[2]].w_axis.truncate();
        let scale = (head.distance(chest) / 0.264).clamp(0.55, 1.55);
        let height = ((bounds(&logical).1.y - head.y) * 1.44).clamp(0.15, 0.31);
        let mut guides = Guides {
            weights: vec![[0; 8]; count],
            ..default()
        };
        match kind {
            Kind::Short => guides.short(&logical, &faces, settings.stiffness),
            Kind::Afro => {
                let mut j = Box::new(Jelly::afro(&logical, settings.stiffness)?);
                guides.points = std::mem::take(&mut j.grid);
                guides.mass = std::mem::take(&mut j.mass);
                guides.pinned = std::mem::take(&mut j.pinned);
                guides.weights = std::mem::take(&mut j.embedding);
                guides.volume = Some(j);
            }
            _ => guides.flowing(kind, &logical, height, settings.stiffness),
        }
        if guides.points.is_empty()
            || guides.points.iter().any(|p| !p.is_finite())
            || guides
                .rods
                .curvature
                .iter()
                .any(|c| c[1] < 0.0001 || c[2] < 0.0001)
        {
            return Err("degenerate fitted hair guides".into());
        }
        // An unbound short01 component belongs to the fitted scalp. Keep
        // its original skin weights, including neck motion at the hairline.
        // Each separate tuft has two distinct guide indices even at its root.
        for v in &mut vertices {
            if kind == Kind::Short && guides.weights[v[0] as usize] == [0; 8] {
                v[7] = 0;
            } else if kind == Kind::Afro {
                v[7] = 2;
            }
        }
        guides.build_graph();
        let surface = if kind.flowing() {
            Surface::build(human, suit, live, chest, scale)
        } else {
            Surface::default()
        };
        Ok(Self {
            kind,
            settings,
            guides,
            logical,
            vertices,
            corners,
            joints,
            scale,
            chest,
            surface,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_guides_are_deterministic_and_retain_the_scalp() {
        let points: Vec<_> = (0..72)
            .flat_map(|i| {
                (-4..=4).map(move |x| {
                    Vec3::new(
                        x as f32 * 0.006,
                        1.58 - i as f32 * 0.008,
                        -0.085 - 0.01 * (i as f32 * 0.12).sin(),
                    )
                })
            })
            .collect();
        for (kind, lanes, stride) in [
            (Kind::Long, 13, 25),
            (Kind::Ponytail, 5, 15),
            (Kind::Braid, 1, 19),
        ] {
            let build = |stiffness| {
                let mut g = Guides {
                    weights: vec![[0; 8]; points.len()],
                    ..default()
                };
                g.flowing(kind, &points, 0.22, stiffness);
                g.build_graph();
                g
            };
            let g = build(1.);
            let stiff = build(2.);
            assert_eq!(g.points, stiff.points);
            assert_eq!(g.weights, stiff.weights);
            assert_eq!(g.graph.indices, stiff.graph.indices);
            assert_eq!(g.points.len(), lanes * stride);
            assert_eq!(g.rods.bends.len(), lanes * (stride - 2));
            assert_eq!(g.pinned.iter().filter(|&&b| b).count(), 2 * lanes);
            assert_eq!(g.rods.stretch[0][1] * 2., stiff.rods.stretch[0][1]);
            assert_eq!(g.rods.curvature[0][0] * 2., stiff.rods.curvature[0][0]);
            let sum = |w: &[u32; 8]| w[4..].iter().map(|&x| f32::from_bits(x)).sum::<f32>();
            assert_eq!(sum(&g.weights[0]), 0.);
            assert!((sum(g.weights.last().unwrap()) - 1.).abs() < 1e-5);
            for w in &g.weights {
                assert!((0.0..=1.00001).contains(&sum(w)));
                assert!(w[..4].iter().all(|&id| (id as usize) < g.points.len()));
            }
        }
    }

    #[test]
    fn afro_volume_follows_the_inner_core() {
        let points = [
            Vec3::splat(-0.1),
            Vec3::splat(0.1),
            Vec3::ZERO,
            Vec3::X * 0.1,
        ];
        let volume = Jelly::afro(&points, 1.).unwrap();
        assert_eq!(volume.grid.len(), 180);
        assert_eq!(volume.tets.len(), 500);
        assert!(volume.pinned.contains(&true) && volume.pinned.contains(&false));
        assert!(volume.mass.iter().all(|&m| m > 0.));
        assert!(volume.embedding[2][4..].iter().all(|&w| w == 0));
        for &idx in &[0, 1, 3] {
            let weights = volume.embedding[idx];
            let p = (0..4)
                .map(|k| volume.grid[weights[k] as usize] * f32::from_bits(weights[4 + k]))
                .sum::<Vec3>();
            assert!(p.distance(points[idx]) < 1e-6);
        }
    }
}

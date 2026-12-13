use bevy::prelude::*;
use human_core::{geometry::RenderGeometry, rig::FittedRig};
use std::collections::{BTreeMap, BTreeSet};

/// Logical vertex ranges of male_casualsuit04 in system-20240414-hm08-v3.
pub(super) const SHIRT: usize = 810;
const TROUSERS: usize = 886;

#[derive(Default, Clone)]
pub(super) struct Rows {
    pub offsets: Vec<u32>,
    pub indices: Vec<u32>,
}

impl Rows {
    pub fn from_rows(rows: Vec<Vec<u32>>) -> Self {
        let mut result = Self::default();
        for row in rows {
            result.offsets.push(result.indices.len() as u32);
            result.indices.extend(row);
        }
        result.offsets.push(result.indices.len() as u32);
        result
    }
    pub fn corners<const K: usize>(elements: &[[u32; K]], count: usize) -> Self {
        let mut rows = vec![vec![]; count];
        for (i, &v) in elements.as_flattened().iter().enumerate() {
            rows[v as usize].push(i as u32);
        }
        Self::from_rows(rows)
    }
}

pub(super) fn graph(count: usize, edges: &[[u32; 2]]) -> Rows {
    let mut rows: Vec<_> = (0..count as u32).map(|id| vec![id]).collect();
    for &[a, b] in edges {
        rows[a as usize].push(b);
        rows[b as usize].push(a);
    }
    for row in &mut rows {
        row.sort_unstable();
    }
    Rows::from_rows(rows)
}

pub(super) struct Capsule {
    pub joint: usize,
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}

impl Capsule {
    /// Fit a mediolateral capsule to a horizontal slice of the fitted body.
    fn fit(rig: &FittedRig, body: &[Vec3], name: &str, next: &str) -> Option<Self> {
        let index = |name| rig.bones.iter().position(|b| b.name == name);
        let joint = index(name)?;
        let origin = rig.rest_globals[joint].transform_point3(Vec3::ZERO);
        let upper = rig.rest_globals[index(next)?].transform_point3(Vec3::ZERO);
        let center = origin.lerp(upper, 0.48);
        let half_band = (upper.y - origin.y).abs().max(0.06) * 0.4;
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for &p in body {
            if (p.y - center.y).abs() <= half_band && (p.x - center.x).abs() < 0.24 {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
        let middle = Vec3::new((lo.x + hi.x) * 0.5, center.y, (lo.z + hi.z) * 0.5);
        let radius = ((hi.z - lo.z) * 0.5).min((hi.x - lo.x) * 0.5) * 0.88;
        if radius <= 0.005 {
            return None;
        }
        let axis = Vec3::X * ((hi.x - lo.x) * 0.46 - radius).max(0.0);
        let local = rig.inverse_binds[joint];
        Some(Self {
            joint,
            a: local.transform_point3(middle - axis),
            b: local.transform_point3(middle + axis),
            radius,
        })
    }
}

/// All topology tables use fitted logical vertices. Only the last scatter uses UV splits.
pub(super) struct Topology {
    pub jelly: Option<super::jelly::Jelly>,
    pub shirt: usize,
    pub rest: Vec<Vec3>,
    pub representative: Vec<usize>,
    pub pinned: Vec<bool>,
    pub mass: Vec<f32>,
    pub faces: Vec<[u32; 3]>,
    pub dm: Vec<[f32; 4]>,
    pub area: Vec<f32>,
    pub hinges: Vec<[u32; 4]>,
    pub hinge_mat: Vec<[f32; 2]>,
    pub graph: Rows,
    pub face_rows: Rows,
    pub contact_faces: Vec<[u32; 4]>,
    pub contact_edges: Vec<[u32; 2]>,
    pub moving_edges: u32,
    pub render_map: Vec<u32>,
    pub render_faces: Vec<[u32; 3]>,
    pub render_rows: Rows,
    pub uv: Vec<[f32; 2]>,
    pub capsules: [Capsule; 2],
}

impl Topology {
    pub fn standalone() -> Result<Self, String> {
        Self::build(
            0,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            std::array::from_fn(|_| Capsule {
                joint: 0,
                a: Vec3::ZERO,
                b: Vec3::ZERO,
                radius: 0.,
            }),
        )
    }

    pub fn suit(
        g: &RenderGeometry,
        body: &[Vec3],
        rig: &FittedRig,
        jelly: Option<&super::jelly::Jelly>,
    ) -> Result<Self, String> {
        let count = SHIRT + TROUSERS;
        if g.positions.len() != g.render_to_logical.len()
            || g.positions.len() != g.uvs.len()
            || !g.indices.len().is_multiple_of(3)
        {
            return Err("invalid casual-suit render geometry".into());
        }
        let mut representative = vec![usize::MAX; count];
        for (i, &v) in g.render_to_logical.iter().enumerate() {
            let slot = representative
                .get_mut(v as usize)
                .ok_or("unexpected casual-suit logical index")?;
            *slot = (*slot).min(i);
        }
        if representative.contains(&usize::MAX) {
            return Err("incomplete casual-suit logical mesh".into());
        }
        let render_count = g
            .render_to_logical
            .iter()
            .take_while(|&&v| v < SHIRT as u32)
            .count();
        if render_count == 0
            || g.render_to_logical[render_count..]
                .iter()
                .any(|&v| v < SHIRT as u32)
        {
            return Err("unsupported shirt vertex range".into());
        }
        let mut rest: Vec<_> = representative.iter().map(|&i| g.positions[i]).collect();
        let lo = rest[..SHIRT]
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        let hi = rest[..SHIRT]
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut pinned: Vec<_> = rest
            .iter()
            .enumerate()
            .map(|(i, p)| i >= SHIRT || p.y >= lo + 0.45 * (hi - lo))
            .collect();
        let mut faces = Vec::new();
        let mut render_faces = Vec::new();
        let mut contacts = Vec::new();
        for &r in g.indices.as_chunks::<3>().0 {
            if r.iter().any(|&i| i as usize >= g.positions.len()) {
                return Err("invalid garment triangle index".into());
            }
            let t = r.map(|i| g.render_to_logical[i as usize]);
            let shirt = t[0] < SHIRT as u32;
            if t.iter().any(|&i| (i < SHIRT as u32) != shirt) {
                return Err("shirt and trousers share a triangle".into());
            }
            if shirt {
                faces.push(t);
                render_faces.push(r);
            }
            contacts.push([t[0], t[1], t[2], 0]);
        }
        if let Some(jelly) = jelly {
            jelly.fit_shirt(&mut rest[..SHIRT], &mut pinned[..SHIRT], &faces);
        }
        let capsules = [
            Capsule::fit(rig, body, "pelvis", "spine_01").ok_or("cannot fit pelvis capsule")?,
            Capsule::fit(rig, body, "spine_01", "spine_02")
                .ok_or("cannot fit lower torso capsule")?,
        ];
        Self::build(
            SHIRT,
            rest,
            representative,
            pinned,
            faces,
            contacts,
            render_faces,
            g.render_to_logical[..render_count].to_vec(),
            g.uvs[..render_count].iter().map(|v| v.to_array()).collect(),
            capsules,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build(
        shirt: usize,
        rest: Vec<Vec3>,
        representative: Vec<usize>,
        pinned: Vec<bool>,
        mut faces: Vec<[u32; 3]>,
        mut contact_faces: Vec<[u32; 4]>,
        render_faces: Vec<[u32; 3]>,
        mut render_map: Vec<u32>,
        uv: Vec<[f32; 2]>,
        capsules: [Capsule; 2],
    ) -> Result<Self, String> {
        // The network solves the moving patch with a single ring of Dirichlet
        // boundary vertices. The full fitted mesh remains in the contact and render passes.
        let mut active = vec![false; shirt];
        for face in &faces {
            if face.iter().any(|&v| !pinned[v as usize]) {
                for &v in face {
                    active[v as usize] = true;
                }
            }
        }
        let nodes = active.iter().filter(|&&live| live).count();
        if nodes == 0 && shirt > 0 {
            return Err("shirt has no free triangles".into());
        }
        let mut order: Vec<_> = (0..rest.len()).collect();
        order[..shirt].sort_by_key(|&i| !active[i]);
        let mut id = vec![0u32; rest.len()];
        for (i, &v) in order.iter().enumerate() {
            id[v] = i as u32;
        }
        let rest: Vec<_> = order.iter().map(|&i| rest[i]).collect();
        let pinned: Vec<_> = order.iter().map(|&i| pinned[i]).collect();
        let representative = order.iter().map(|&i| representative[i]).collect();
        for v in faces.as_flattened_mut().iter_mut().chain(&mut render_map) {
            *v = id[*v as usize];
        }
        for face in &mut contact_faces {
            for v in &mut face[..3] {
                *v = id[*v as usize];
            }
        }
        let mut mass = vec![0.0; rest.len()];
        let mut dm = Vec::new();
        let mut area = Vec::new();
        let mut edge_faces = BTreeMap::<[u32; 2], Vec<u32>>::new();
        for &[a, b, c] in &faces {
            let [p, q, r] = [a, b, c].map(|i| rest[i as usize]);
            let ab = q - p;
            let ac = r - p;
            let area2 = ab.cross(ac).length();
            if area2 <= 1e-12 || !area2.is_finite() {
                return Err("degenerate fitted shirt triangle".into());
            }
            let x = ab.length();
            let y = ab.dot(ac) / x;
            let z = area2 / x;
            dm.push([1.0 / x, 0.0, -y / (x * z), 1.0 / z]);
            // Cotton surface density is 0.2 kg/m².
            area.push(area2 * 0.5);
            for i in [a, b, c] {
                mass[i as usize] += 0.2 * area2 / 6.0;
            }
            for (i, j, k) in [(a, b, c), (b, c, a), (c, a, b)] {
                edge_faces.entry([i.min(j), i.max(j)]).or_default().push(k);
            }
        }
        // Match the upstream mesh builder for small triangles in fitted garments.
        let min_mass = (mass[..shirt].iter().sum::<f32>() / shirt.max(1) as f32).max(1e-4) * 0.2;
        for value in &mut mass[..shirt] {
            *value = value.max(min_mass);
        }
        let mut hinges = Vec::new();
        let mut hinge_mat = Vec::new();
        for (&[a, b], opposite) in &edge_faces {
            if let &[c, d] = opposite.as_slice() {
                let [p, q, r, s] = [c, d, a, b].map(|i| rest[i as usize]);
                let n1 = (r - p).cross(s - p).normalize_or_zero();
                let n2 = (s - q).cross(r - q).normalize_or_zero();
                let edge = s - r;
                let angle = edge.normalize_or_zero().dot(n1.cross(n2)).atan2(n1.dot(n2));
                hinges.push([c, d, a, b]);
                let area_sum =
                    0.5 * ((r - p).cross(s - p).length() + (s - q).cross(r - q).length());
                let weight = 1.2e-4 * 3.0 * edge.length_squared() / area_sum.max(1e-8);
                hinge_mat.push([weight, angle]);
            }
        }
        let edges: Vec<_> = edge_faces
            .into_keys()
            .filter(|&[_, b]| b < nodes as u32)
            .collect();
        let mut topology = Self {
            jelly: None,
            shirt,
            graph: graph(nodes, &edges),
            face_rows: Rows::corners(&faces, shirt),
            render_rows: Rows::corners(&render_faces, render_map.len()),
            rest,
            representative,
            pinned,
            mass,
            faces,
            dm,
            area,
            hinges,
            hinge_mat,
            contact_faces,
            contact_edges: vec![],
            moving_edges: 0,
            render_map,
            render_faces,
            uv,
            capsules,
        };
        topology.rebuild_contacts();
        Ok(topology)
    }

    pub(super) fn rebuild_contacts(&mut self) {
        let contact_faces = &mut self.contact_faces;
        let rest = &self.rest;
        let pinned = &self.pinned;
        let mut all_edges = BTreeSet::new();
        for &[a, b, c, _] in contact_faces.iter() {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                all_edges.insert([i.min(j), i.max(j)]);
            }
        }
        let mut contact_edges: Vec<_> = all_edges.into_iter().collect();
        // Sort small spatial blocks in rest space. GPU bounds are refitted to the live pose.
        fn spatial_sort<const K: usize>(items: &mut [[u32; K]], rest: &[Vec3], corners: usize) {
            if items.len() <= 8 {
                return;
            }
            let center = |e: &[u32; K]| {
                e[..corners].iter().map(|&i| rest[i as usize]).sum::<Vec3>() / corners as f32
            };
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = -min;
            for e in items.iter() {
                let p = center(e);
                min = min.min(p);
                max = max.max(p);
            }
            let axis = (max - min).max_position();
            let mid = (items.len() / 2).next_multiple_of(8).min(items.len() - 1);
            items.select_nth_unstable_by(mid, |a, b| center(a)[axis].total_cmp(&center(b)[axis]));
            let (left, right) = items.split_at_mut(mid);
            spatial_sort(left, rest, corners);
            spatial_sort(right, rest, corners);
        }
        // Each edge pair needs at least one free vertex. Place these edges first
        // so that the GPU only has to test (i, j) for i in this prefix and j > i.
        let fixed = |e: &[u32; 2]| pinned[e[0] as usize] && pinned[e[1] as usize];
        contact_edges.sort_by_key(fixed);
        let moving_edges = contact_edges.partition_point(|e| !fixed(e));
        let (moving, kinematic) = contact_edges.split_at_mut(moving_edges);
        spatial_sort(moving, rest, 2);
        spatial_sort(kinematic, rest, 2);
        spatial_sort(contact_faces, rest, 3);
        self.contact_edges = contact_edges;
        self.moving_edges = moving_edges as u32;
    }
}

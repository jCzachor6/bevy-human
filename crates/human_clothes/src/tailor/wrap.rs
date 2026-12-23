//! Wraps: leather that lies on the skin like a glove. A wrap takes a part of the body's own
//! surface, so it moves with the skin exactly.
use super::{
    finish::{Anchor, Shell},
    form::Form,
    pattern::{Bind, Skin, Wrap},
};
use human_core::{Vec2, Vec3, garment::Tile};
use std::collections::BTreeMap;

/// Skin this far inside of a wrap is hidden, in meters.
const DEEP: f32 = 0.008;

/// Lay a wrap on one side of the body.
pub(super) fn lay(wrap: &Wrap, form: &Form, mirrored: bool, shell: &mut Shell) {
    let place = |p: Vec3| {
        let p = if mirrored {
            Vec3::new(-p.x, p.y, p.z)
        } else {
            p
        };
        form.carry(p)
    };
    let (middle, reach) = (place(wrap.middle), wrap.reach);
    let bares: Vec<(Vec3, f32)> = wrap.bares.iter().map(|(p, r)| (place(*p), *r)).collect();
    // How far a point lies inside of the wrap.
    let inside = |p: Vec3| {
        bares
            .iter()
            .map(|(q, r)| p.distance(*q) - r)
            .fold(reach - p.distance(middle), f32::min)
    };
    let normals = form.normals(&form.body);
    let positions = form.positions();
    let depth: BTreeMap<u32, f32> = form
        .body
        .triangles
        .iter()
        .flatten()
        .map(|&i| (i, inside(positions[i as usize])))
        .collect();
    let mut points: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    let mut uvs: BTreeMap<(u32, usize), u32> = BTreeMap::new();
    let mut edges: BTreeMap<(u32, u32), Vec3> = BTreeMap::new();
    for t in &form.body.triangles {
        let d = t.map(|i| depth[&i]);
        if d.iter().all(|d| *d <= 0.) {
            continue;
        }
        // Clip the triangle at the border.
        let mut ring: Vec<(u32, u32)> = Vec::new();
        for k in 0..3 {
            let (a, b) = (k, (k + 1) % 3);
            let mut keep = |p: Vec3, n: Vec3, key: (u32, u32)| {
                let id = *points.entry(key).or_insert_with(|| {
                    let anchor = Anchor {
                        bind: Bind::Body,
                        at: p,
                    };
                    let top = shell.point(p + n * wrap.lift, anchor, 0.);
                    (top, shell.point(p, anchor, 0.))
                });
                ring.push(id);
            };
            let of = |k: usize| (positions[t[k] as usize], normals[t[k] as usize]);
            if d[a] > 0. {
                let (p, n) = of(a);
                keep(p, n, (t[a], t[a]));
            }
            if (d[a] > 0.) != (d[b] > 0.) {
                let f = d[a] / (d[a] - d[b]);
                let ((p, n), (q, m)) = (of(a), of(b));
                let key = (t[a].min(t[b]), t[a].max(t[b]));
                keep(p.lerp(q, f), n.lerp(m, f).normalize_or(n), key);
            }
        }
        if ring.len() < 3 {
            continue;
        }
        let p: Vec<Vec3> = ring.iter().map(|i| shell.points[i.0 as usize]).collect();
        let normal = (p[1] - p[0]).cross(p[2] - p[0]);
        // Leather has no direction, so each triangle takes the image from its flattest side.
        let n = normal.abs();
        let axis = if n.x >= n.y && n.x >= n.z {
            0
        } else if n.y >= n.z {
            1
        } else {
            2
        };
        let mut corner = |id: u32| {
            let uv = *uvs.entry((id, axis)).or_insert_with(|| {
                let p = shell.points[id as usize] - middle;
                let q = match axis {
                    0 => Vec2::new(p.z, p.y),
                    1 => Vec2::new(p.x, p.z),
                    _ => Vec2::new(p.x, p.y),
                };
                // The fraction of V must stay in one tile.
                let q = q + Vec2::splat(0.5);
                shell.uv(match wrap.skin {
                    Skin::Trim(k) => Tile::Trim(k).uv(q),
                    Skin::Plain(k) => Tile::Plain(k).uv(q),
                    Skin::Sheet(at) => Tile::Sheet.uv(at + q),
                })
            });
            [id, uv]
        };
        let corners: Vec<[u32; 2]> = ring.iter().map(|i| corner(i.0)).collect();
        for k in 1..corners.len() - 1 {
            shell.triangle([corners[0], corners[k], corners[k + 1]], normal);
        }
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            // An edge that only one triangle has is the border of the wrap.
            if edges.remove(&(b.0, a.0)).is_none() {
                edges.insert((a.0, b.0), normal);
            }
        }
    }
    // Close the border down to the skin.
    let under: BTreeMap<u32, u32> = points.values().copied().collect();
    for ((a, b), normal) in edges {
        let (p, q) = (shell.points[a as usize], shell.points[b as usize]);
        let out = (q - p).cross(normal);
        let uv = shell.uv(Tile::Plain(0).uv(Vec2::new(0.3, 0.3)));
        let (c, d) = (under[&b], under[&a]);
        shell.quad([[a, uv], [b, uv], [c, uv], [d, uv]], out);
    }
    let deep = depth.iter().filter(|(_, d)| **d > DEEP).map(|(i, _)| *i);
    shell.hidden.extend(deep);
}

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

/// The turned edge of a wrap: its width and its height above the leather, in meters.
const HEM: (f32, f32) = (0.0042, 0.0011);

/// What a vertex of a wrap lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Skin,
    Leather,
    Hem,
}

/// The name of a vertex: the edge of the body that it cuts, how deep inside of the wrap it is,
/// and its layer. Two triangles that meet at an edge find the same vertices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    edge: [u32; 2],
    cut: u8,
    layer: Layer,
}

/// A corner of a clipped triangle.
#[derive(Clone, Copy)]
struct Place {
    key: [u32; 2],
    p: Vec3,
    n: Vec3,
    /// How far it lies inside of the wrap.
    depth: f32,
}

impl Place {
    fn key(&self, layer: Layer) -> Key {
        let [a, b] = self.key;
        let cut = if a == b {
            0
        } else if self.depth <= 0. {
            1
        } else {
            2
        };
        Key {
            edge: [a.min(b), a.max(b)],
            cut,
            layer,
        }
    }
}

/// The part of a polygon that lies deeper than `level`, or the part that does not.
fn clip(ring: &[Place], level: f32, deeper: bool) -> Vec<Place> {
    let keep = |q: &Place| (q.depth > level) == deeper || q.depth == level;
    let mut out: Vec<Place> = Vec::new();
    for (i, a) in ring.iter().enumerate() {
        let b = &ring[(i + 1) % ring.len()];
        if keep(a) {
            out.push(*a);
        }
        if (a.depth - level) * (b.depth - level) < 0. {
            let f = (level - a.depth) / (b.depth - a.depth);
            // A second cut of an edge keeps the names of its first ends.
            let key = match [a.key, b.key] {
                [[i, j], _] | [_, [i, j]] if i != j => [i, j],
                [[i, _], [j, _]] => [i, j],
            };
            out.push(Place {
                key,
                p: a.p.lerp(b.p, f),
                n: a.n.lerp(b.n, f).normalize_or(a.n),
                depth: level,
            });
        }
    }
    out
}

/// Lay a wrap on one side of the body.
pub(super) fn lay(wrap: &Wrap, form: &Form, mirrored: bool, shell: &mut Shell) {
    let place = |p: Vec3| {
        let p = if mirrored {
            Vec3::new(-p.x, p.y, p.z)
        } else {
            p
        };
        form.carry(p, Bind::Body)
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
    let mut points: BTreeMap<Key, u32> = BTreeMap::new();
    let mut uvs: BTreeMap<(u32, usize), u32> = BTreeMap::new();
    let mut edges: BTreeMap<(Key, Key), Vec3> = BTreeMap::new();
    let mut point = |shell: &mut Shell, key: Key, p: Vec3, n: Vec3| -> u32 {
        *points.entry(key).or_insert_with(|| {
            let height = match key.layer {
                Layer::Hem => wrap.lift + HEM.1,
                Layer::Leather => wrap.lift,
                Layer::Skin => 0.,
            };
            let anchor = Anchor {
                bind: Bind::Body,
                at: p,
            };
            shell.point(p + n * height, anchor, 0.)
        })
    };
    let mut corner = |shell: &mut Shell, id: u32, normal: Vec3| -> [u32; 2] {
        // Leather has no direction, so each triangle takes the image from its flattest side.
        let n = normal.abs();
        let axis = if n.x >= n.y && n.x >= n.z {
            0
        } else if n.y >= n.z {
            1
        } else {
            2
        };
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
    for t in &form.body.triangles {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        let normal = (b - a).cross(c - a);
        let ring = t.map(|i| Place {
            key: [i, i],
            p: positions[i as usize],
            n: normals[i as usize],
            depth: depth[&i],
        });
        // The hem along the border, and the leather inside of it.
        let covered = clip(&ring, 0., true);
        let parts = [
            (Layer::Hem, clip(&covered, HEM.0, false)),
            (Layer::Leather, clip(&covered, HEM.0, true)),
        ];
        for (layer, ring) in parts {
            if ring.len() < 3 {
                continue;
            }
            let keys: Vec<Key> = ring.iter().map(|q| q.key(layer)).collect();
            let ids: Vec<[u32; 2]> = ring
                .iter()
                .map(|q| {
                    let id = point(shell, q.key(layer), q.p, q.n);
                    corner(shell, id, normal)
                })
                .collect();
            for k in 1..ids.len() - 1 {
                shell.triangle([ids[0], ids[k], ids[k + 1]], normal);
            }
            for k in 0..ring.len() {
                let (i, j) = (k, (k + 1) % ring.len());
                // An edge that only one triangle has is a border of the layer.
                if edges.remove(&(keys[j], keys[i])).is_none() {
                    edges.insert((keys[i], keys[j]), normal);
                }
            }
            // The places of the borders on the layer under them.
            for q in &ring {
                if q.depth <= 0. {
                    point(shell, q.key(Layer::Skin), q.p, q.n);
                }
            }
        }
    }
    // Close each border: the hem down to the skin, and down to the leather beside it.
    for ((a, b), normal) in edges {
        let under = |key: Key| {
            let on = |layer| points.get(&Key { layer, ..key }).copied();
            on(Layer::Skin).or(on(Layer::Leather))
        };
        let (Some(c), Some(d), Layer::Hem) = (under(b), under(a), a.layer) else {
            continue;
        };
        let (i, j) = (points[&a], points[&b]);
        let out = (shell.points[j as usize] - shell.points[i as usize]).cross(normal);
        let uv = shell.uv(Tile::Plain(0).uv(Vec2::new(0.3, 0.3)));
        shell.quad([[i, uv], [j, uv], [c, uv], [d, uv]], out);
    }
    let deep = depth.iter().filter(|(_, d)| **d > DEEP).map(|(i, _)| *i);
    shell.hidden.extend(deep);
}

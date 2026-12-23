//! Finishes a settled garment: fewer triangles where the cloth is flat, turned edges with a
//! thickness, texture coordinates, and the body that it covers.
use super::{
    Settled,
    cut::Finder,
    field::{Field, normals},
    form::{Form, Surface},
    pattern::{Bind, Hem, Pattern},
    sew::Piece,
    simplify::simplify,
};
use human_core::{
    Vec2, Vec3,
    garment::{TRIM_LENGTH, Tile},
};
use std::collections::BTreeMap;

/// The largest distance between the simple surface and the settled one.
const FLAT: f32 = 0.0009;

/// How a vertex follows the body.
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    pub bind: Bind,
    /// The place on the surface that the vertex keeps its distance to.
    pub at: Vec3,
}

/// The mesh of a finished garment.
#[derive(Default)]
pub struct Shell {
    pub points: Vec<Vec3>,
    pub(super) anchors: Vec<Anchor>,
    /// How free each point is in the game.
    pub swing: Vec<f32>,
    pub uvs: Vec<Vec2>,
    /// The point and the texture coordinate of each corner.
    pub triangles: Vec<[[u32; 2]; 3]>,
    /// The vertices of the model that the garment hides.
    pub hidden: Vec<u32>,
}

impl Shell {
    pub(super) fn point(&mut self, p: Vec3, anchor: Anchor, swing: f32) -> u32 {
        self.points.push(p);
        self.anchors.push(anchor);
        self.swing.push(swing);
        self.points.len() as u32 - 1
    }

    pub(super) fn uv(&mut self, uv: Vec2) -> u32 {
        self.uvs.push(uv);
        self.uvs.len() as u32 - 1
    }

    /// Two triangles between two rows, turned so that they face `out`.
    pub(super) fn quad(&mut self, corners: [[u32; 2]; 4], out: Vec3) {
        let [a, b, c, d] = corners;
        let p = corners.map(|c| self.points[c[0] as usize]);
        let normal = (p[2] - p[0]).cross(p[3] - p[1]);
        for t in [[a, b, c], [a, c, d]] {
            if t[0][0] == t[1][0] || t[1][0] == t[2][0] || t[0][0] == t[2][0] {
                continue;
            }
            let [x, y, z] = t;
            self.triangles
                .push(if normal.dot(out) < 0. { [x, z, y] } else { t });
        }
    }
}

/// The surface that carries a point of a panel.
pub(super) fn surface(form: &Form, bind: Bind, p: Vec3) -> &Surface {
    match bind {
        Bind::Tights => &form.tights,
        Bind::Skirt => &form.skirt,
        Bind::Fall if p.y < 0.1 => &form.skirt,
        Bind::Fall => &form.tights,
        Bind::Body => &form.body,
    }
}

/// The trim over a place of a panel, and the way along its edge and into the cloth.
fn trim(pattern: &Pattern, hems: &[(&Hem, Vec<f32>)], panel: usize, place: Vec2) -> Option<Vec3> {
    let panel = &pattern.panels[panel];
    hems.iter()
        .position(|(hem, _)| {
            hem.band > 0. && {
                let (f, d) = panel.over(hem.span.side, place);
                let (from, to) = (
                    hem.span.from.min(hem.span.to),
                    hem.span.from.max(hem.span.to),
                );
                d < hem.band && (from - 1e-3..=to + 1e-3).contains(&f)
            }
        })
        .map(|k| {
            let (f, d) = panel.over(hems[k].0.span.side, place);
            Vec3::new(k as f32, f, d)
        })
}

/// The way along a side of a panel at 129 places, in millimeters.
fn ruler(pattern: &Pattern, hem: &Hem) -> Vec<f32> {
    let panel = &pattern.panels[hem.span.panel];
    let mut sum = 0.;
    let mut last = panel.sheet(hem.span.side.place(0.));
    (0..=128)
        .map(|i| {
            let p = panel.sheet(hem.span.side.place(i as f32 / 128.));
            sum += p.distance(last);
            last = p;
            sum
        })
        .collect()
}

fn read(ruler: &[f32], f: f32) -> f32 {
    let x = f.clamp(0., 1.) * (ruler.len() - 1) as f32;
    let i = (x as usize).min(ruler.len() - 2);
    ruler[i] + (ruler[i + 1] - ruler[i]) * (x - i as f32)
}

/// The other half of a garment lies one sheet further, where the tiles of the material differ.
fn further(piece: &Piece) -> f32 {
    f32::from(u8::from(piece.mirrored))
}

pub fn finish(pattern: &Pattern, settled: &Settled, form: &Form) -> Shell {
    let sewn = &settled.sewn;
    let corner_points: Vec<Vec3> = sewn
        .points
        .iter()
        .map(|&i| settled.points[i as usize])
        .collect();
    let mut fixed = vec![false; corner_points.len()];
    for piece in &sewn.pieces {
        fixed[piece.first..piece.first + piece.blank.flat.fixed].fill(true);
    }
    let mut corners = settled.corners.clone();
    simplify(
        &corner_points,
        &mut corners,
        &fixed,
        pattern.triangles,
        FLAT,
        pattern.spacing * 0.001 * 4.,
    );
    let normal = normals(&settled.points, &settled.triangles);
    let anchors = anchors(pattern, settled, form);
    let mut swing = vec![0f32; sewn.count];
    for piece in &sewn.pieces {
        for (i, node) in piece.blank.nodes.iter().enumerate() {
            let id = sewn.points[piece.first + i] as usize;
            swing[id] = swing[id].max(node.swing.clamp(0., 1.));
        }
    }
    // A point that a seam joins to a held part is held too.
    for piece in &sewn.pieces {
        for (i, node) in piece.blank.nodes.iter().enumerate() {
            let id = sewn.points[piece.first + i] as usize;
            swing[id] = swing[id].min(node.swing.clamp(0., 1.));
        }
    }
    let mut shell = Shell::default();
    let mut names = vec![u32::MAX; sewn.count];
    let mut name = |shell: &mut Shell, corner: u32| {
        let id = sewn.points[corner as usize] as usize;
        if names[id] == u32::MAX {
            names[id] = shell.point(settled.points[id], anchors[id], swing[id]);
        }
        names[id]
    };
    let owner = |corner: u32| -> &Piece {
        let k = sewn.pieces.partition_point(|p| p.first <= corner as usize);
        &sewn.pieces[k - 1]
    };
    let mut hems: Vec<Vec<(&Hem, Vec<f32>)>> = vec![Vec::new(); pattern.panels.len()];
    for hem in &pattern.hems {
        hems[hem.span.panel].push((hem, ruler(pattern, hem)));
    }
    let mut uvs: BTreeMap<(u32, i32), u32> = BTreeMap::new();
    for t in &corners {
        let piece = owner(t[0]);
        let places = t.map(|c| piece.blank.places[c as usize - piece.first]);
        let middle = (places[0] + places[1] + places[2]) / 3.;
        let over = trim(pattern, &hems[piece.panel], piece.panel, middle);
        let region = over.map_or(-1, |o| o.x as i32);
        let mut out = [[0; 2]; 3];
        for k in 0..3 {
            let point = name(&mut shell, t[k]);
            let uv = *uvs.entry((t[k], region)).or_insert_with(|| {
                let uv = if region >= 0 {
                    let (hem, ruler) = &hems[piece.panel][region as usize];
                    let (f, d) = pattern.panels[piece.panel].over(hem.span.side, places[k]);
                    let along = read(ruler, f) * 0.001 + further(piece) * 7. * TRIM_LENGTH;
                    Tile::Trim(hem.strip as u32).uv(Vec2::new(along, d * 0.001))
                } else {
                    let q = piece.blank.flat.points[t[k] as usize - piece.first];
                    Tile::Sheet.uv(q / pattern.size) + Vec2::X * further(piece)
                };
                shell.uv(uv)
            });
            out[k] = [point, uv];
        }
        shell.triangles.push(out);
    }
    for (panel, hems) in hems.iter().enumerate() {
        for (hem, _) in hems {
            for piece in sewn.pieces.iter().filter(|p| p.panel == panel) {
                turn(pattern, settled, piece, hem, &normal, &mut name, &mut shell);
            }
        }
    }
    shell.hidden = hidden(pattern, settled, form);
    shell
}

/// Turn an open edge to the inside: a round fold, and a strip behind the cloth.
fn turn(
    pattern: &Pattern,
    settled: &Settled,
    piece: &Piece,
    hem: &Hem,
    normal: &[Vec3],
    name: &mut impl FnMut(&mut Shell, u32) -> u32,
    shell: &mut Shell,
) {
    let panel = &pattern.panels[piece.panel];
    let (from, to) = (
        hem.span.from.min(hem.span.to) - 1e-3,
        hem.span.from.max(hem.span.to) + 1e-3,
    );
    let side = hem.span.side;
    let mut ids: Vec<u32> = Vec::new();
    for segment in &piece.blank.sides[side as usize] {
        if segment.from >= from && segment.to <= to {
            for &id in &segment.ids {
                if ids.last() != Some(&id) {
                    ids.push(id);
                }
            }
        }
    }
    let flat = &piece.blank.flat;
    let finder = Finder::over(&flat.points, &flat.triangles);
    let at = |corner: u32| settled.sewn.points[piece.first + corner as usize] as usize;
    let depth = hem.turn.max(hem.thickness * 2.);
    // The rows of the fold: the angle around it, and the distance on the sheet.
    let half = hem.thickness * 0.5;
    let bows: &[(f32, f32)] = if hem.thickness > 0.0025 {
        &[(0.5, 0.866), (-0.5, 0.866), (-1., 0.)]
    } else {
        &[(0., 1.), (-1., 0.)]
    };
    let mut rows: Vec<Vec<[u32; 2]>> = Vec::new();
    let mut outs: Vec<(Vec3, Vec3)> = Vec::new();
    for &id in &ids {
        let i = at(id);
        let (p, n) = (settled.points[i], normal[i]);
        let place = piece.blank.places[id as usize];
        let (f, _) = panel.over(side, place);
        let inner = |d: f32| {
            let q = panel.sheet(panel.inset(side, f, d * 1000.));
            let (t, w, _) = finder.find(q);
            let ids = flat.triangles[t].map(at);
            let mix = |v: &[Vec3]| -> Vec3 { ids.iter().zip(w).map(|(&i, w)| v[i] * w).sum() };
            (mix(&settled.points), mix(normal).normalize_or(n), q)
        };
        let (deep, deep_normal, deep_sheet) = inner(depth);
        let into = deep - p;
        let out = -(into - n * n.dot(into)).normalize_or_zero();
        let base = name(shell, piece.first as u32 + id);
        let (anchor, swing) = (shell.anchors[base as usize], shell.swing[base as usize]);
        let sheet = |shell: &mut Shell, q: Vec2| {
            shell.uv(Tile::Sheet.uv(q / pattern.size) + Vec2::X * further(piece))
        };
        let edge = panel.sheet(place);
        let mut row = vec![[base, sheet(shell, edge)]];
        for (k, (cos, sin)) in bows.iter().enumerate() {
            let q = p - n * half + (n * *cos + out * *sin) * half;
            let id = shell.point(q, anchor, swing);
            // The fold uses the cloth beside the edge.
            let near = inner(half * (k + 1) as f32).2;
            let uv = sheet(shell, near);
            row.push([id, uv]);
        }
        let end = shell.point(deep - deep_normal * (hem.thickness * 0.55), anchor, swing);
        let uv = sheet(shell, deep_sheet);
        row.push([end, uv]);
        rows.push(row);
        outs.push((n, out));
    }
    for i in 1..rows.len() {
        let (n, out) = outs[i];
        for k in 1..rows[i].len() {
            let facing = match k {
                1 => n * 0.5 + out,
                _ if k < rows[i].len() - 1 => out - n * 0.5,
                _ => -n,
            };
            let quad = [
                rows[i - 1][k - 1],
                rows[i][k - 1],
                rows[i][k],
                rows[i - 1][k],
            ];
            shell.quad(quad, facing);
        }
    }
}

/// The places on the body that the points follow. Neighbors follow near places, also where the
/// cloth hangs far from the body.
fn anchors(pattern: &Pattern, settled: &Settled, form: &Form) -> Vec<Anchor> {
    let sewn = &settled.sewn;
    let mut binds = vec![None; sewn.count];
    for piece in &sewn.pieces {
        for i in 0..piece.blank.places.len() {
            let id = sewn.points[piece.first + i] as usize;
            binds[id].get_or_insert(pattern.panels[piece.panel].bind);
        }
    }
    let binds: Vec<Bind> = binds
        .into_iter()
        .map(|b| b.unwrap_or(Bind::Tights))
        .collect();
    let near = |i: usize, p: Vec3| surface(form, binds[i], p).nearest(&form.positions, p).2;
    let mut at: Vec<Vec3> = (0..sewn.count)
        .map(|i| near(i, settled.points[i]))
        .collect();
    let far: Vec<f32> = at
        .iter()
        .zip(&settled.points)
        .map(|(a, p)| ((a.distance(*p) - 0.012) / 0.04).clamp(0., 1.))
        .collect();
    if far.iter().any(|f| *f > 0.) {
        for _ in 0..24 {
            let mut sums = vec![(Vec3::ZERO, 0f32); at.len()];
            for t in &settled.triangles {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    if binds[a] == binds[b] {
                        sums[a].0 += at[b];
                        sums[a].1 += 1.;
                        sums[b].0 += at[a];
                        sums[b].1 += 1.;
                    }
                }
            }
            for i in 0..at.len() {
                if far[i] > 0. && sums[i].1 > 0. {
                    at[i] = at[i].lerp(sums[i].0 / sums[i].1, 0.7 * far[i]);
                }
            }
        }
        for i in 0..at.len() {
            if far[i] > 0. {
                at[i] = near(i, at[i]);
            }
        }
    }
    binds
        .into_iter()
        .zip(at)
        .map(|(bind, at)| Anchor { bind, at })
        .collect()
}

/// The vertices of the body and of its helpers that lie under the cloth, away from its edges.
/// A garment under this one follows the helpers, so it is hidden there too.
fn hidden(pattern: &Pattern, settled: &Settled, form: &Form) -> Vec<u32> {
    let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for t in &settled.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let open: Vec<Vec3> = edges
        .iter()
        .filter(|(_, n)| **n == 1)
        .map(|((a, _), _)| settled.points[*a as usize])
        .collect();
    // March along the outward direction through a field of the cloth.
    let mut field = Field::empty(&settled.points, 0.008, 0.02);
    field.add_cloth(
        &super::field::Solid {
            positions: &settled.points,
            triangles: &settled.triangles,
        },
        0.,
    );
    let mut out = Vec::new();
    for surface in [&form.body, &form.tights, &form.skirt] {
        let normals = form.normals(surface);
        let mut ids: Vec<u32> = surface.triangles.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let p = form.positions[id as usize];
            let n = normals[id as usize];
            let mut d = 0.;
            let covered = loop {
                let near = field.sample(p + n * d).0;
                if near < 0.0045 {
                    break true;
                }
                d += near.clamp(0.002, 0.02);
                if d > pattern.cover {
                    break false;
                }
            };
            if covered
                && open
                    .iter()
                    .all(|q| q.distance_squared(p + n * d) > pattern.margin * pattern.margin)
            {
                out.push(id);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

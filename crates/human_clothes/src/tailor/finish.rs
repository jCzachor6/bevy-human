//! Finishes a settled garment: fewer triangles where the cloth is flat, turned edges with a
//! thickness, texture coordinates, and the body that it covers.
use super::{
    Settled, UNDER,
    cut::{Finder, fill},
    field::{Field, Solid, normals},
    form::{Form, Surface},
    fray, parts,
    pattern::{Bind, Hem, Pattern, Sole},
    pile,
    sew::Piece,
    simplify::simplify,
    wrap,
};
use human_core::{
    Vec2, Vec3,
    garment::{TRIM_LENGTH, Tile},
};
use std::collections::{BTreeMap, BTreeSet};

/// The largest distance between the simple surface and the settled one.
const FLAT: f32 = 0.0009;

/// What is under a panel that swings elsewhere stays visible this near to an open edge of its held
/// part, in meters.
const MARGIN: f32 = 0.026;

/// A layer of a garment that lies this far outside of another one covers its edges, in meters.
const LAYER: f32 = 0.0015;

/// Cloth with a larger free weight than this moves in the game. It can uncover what is under it.
const HELD: f32 = 0.05;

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
        // A mix of weights can leave the range by a rounding error.
        self.swing.push(swing.clamp(0., 1.));
        self.points.len() as u32 - 1
    }

    pub(super) fn uv(&mut self, uv: Vec2) -> u32 {
        self.uvs.push(uv);
        self.uvs.len() as u32 - 1
    }

    /// Remove triangles without an area, which have no normal, and then the points and the
    /// texture coordinates that no triangle uses.
    fn compact(&mut self) {
        let points = &self.points;
        self.triangles.retain(|t| {
            let [a, b, c] = t.map(|corner| points[corner[0] as usize]);
            (b - a).cross(c - a).length() > 1e-10
        });
        let mut names = [
            vec![u32::MAX; self.points.len()],
            vec![u32::MAX; self.uvs.len()],
        ];
        for [point, uv] in self.triangles.iter().flatten() {
            names[0][*point as usize] = 0;
            names[1][*uv as usize] = 0;
        }
        for list in &mut names {
            let used = list.iter_mut().filter(|name| **name == 0);
            for (k, name) in used.enumerate() {
                *name = k as u32;
            }
        }
        fn keep<T>(list: &mut Vec<T>, names: &[u32]) {
            let mut i = 0;
            list.retain(|_| {
                i += 1;
                names[i - 1] != u32::MAX
            });
        }
        keep(&mut self.points, &names[0]);
        keep(&mut self.anchors, &names[0]);
        keep(&mut self.swing, &names[0]);
        keep(&mut self.uvs, &names[1]);
        for corner in self.triangles.iter_mut().flatten() {
            *corner = [names[0][corner[0] as usize], names[1][corner[1] as usize]];
        }
    }

    /// A triangle, turned so that it faces `out`.
    pub(super) fn triangle(&mut self, t: [[u32; 2]; 3], out: Vec3) {
        let [a, b, c] = t.map(|c| self.points[c[0] as usize]);
        let turned = (b - a).cross(c - a).dot(out) < 0.;
        self.triangles
            .push(if turned { [t[0], t[2], t[1]] } else { t });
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
        Bind::Trunk if p.y < 0.1 => &form.back,
        Bind::Trunk => &form.trunk,
        Bind::Sleeve => &form.sleeve,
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
    for sole in &pattern.soles {
        for piece in sewn.pieces.iter().filter(|p| p.panel == sole.panel) {
            stand(piece, sole, form, &mut name, &mut shell);
        }
    }
    let cloth = parts::Cloth::new(pattern, settled, &normal, &anchors, &swing);
    let ground = parts::Ground {
        form,
        field: settled.ground.as_ref().unwrap_or(&form.field),
    };
    parts::add(pattern, &cloth, &ground, &mut shell);
    if !pattern.piles.is_empty() {
        // The straps on the fur lie on the cloth of this garment.
        let mut field = ground.field.clone();
        let own = Solid {
            positions: &settled.points,
            triangles: &settled.triangles,
        };
        field.add_layer(&own, UNDER);
        let on = parts::Ground {
            form,
            field: &field,
        };
        let mut presses = Vec::new();
        for strap in &pattern.presses {
            presses.push(on.press(strap, false));
            if strap.mirrored {
                presses.push(on.press(strap, true));
            }
        }
        for fur in &pattern.piles {
            pile::grow(fur, &presses, &cloth, &mut shell);
        }
    }
    for edge in &pattern.frays {
        fray::loosen(edge, &pattern.panels[edge.span.panel], &cloth, &mut shell);
    }
    for leather in &pattern.wraps {
        wrap::lay(leather, form, false, &mut shell);
        if leather.mirrored {
            wrap::lay(leather, form, true, &mut shell);
        }
    }
    if !settled.triangles.is_empty() {
        shell.hidden.extend(hidden(pattern, settled, form, &swing));
    }
    shell.hidden.sort_unstable();
    shell.hidden.dedup();
    show_lone(&form.skin, &mut shell.hidden);
    shell.compact();
    shell
}

/// Put a sole under a closed edge: its side from the edge to the floor, and its bottom with an
/// arch in front of the heel.
fn stand(
    piece: &Piece,
    sole: &Sole,
    form: &Form,
    name: &mut impl FnMut(&mut Shell, u32) -> u32,
    shell: &mut Shell,
) {
    let mut ids: Vec<u32> = Vec::new();
    for segment in &piece.blank.sides[sole.side as usize] {
        for &id in &segment.ids {
            if ids.last() != Some(&id) {
                ids.push(id);
            }
        }
    }
    // The seam joins the last vertex to the first one.
    ids.pop();
    let n = ids.len();
    if n < 3 {
        return;
    }
    let base: Vec<u32> = ids
        .iter()
        .map(|id| name(shell, piece.first as u32 + id))
        .collect();
    let mut edge: Vec<Vec3> = base.iter().map(|&i| shell.points[i as usize]).collect();
    // The sole is cut in one line, also where the upper is not even.
    for _ in 0..6 {
        let old = edge.clone();
        for i in 0..n {
            edge[i] = (old[(i + n - 1) % n] + old[i] * 2. + old[(i + 1) % n]) / 4.;
        }
    }
    let floor = form
        .body
        .triangles
        .iter()
        .flatten()
        .map(|i| form.positions[*i as usize].y)
        .fold(f32::INFINITY, f32::min);
    let middle = edge.iter().sum::<Vec3>() / n as f32;
    let heel = form
        .carry(Vec3::new(middle.x, floor, sole.heel), Bind::Tights)
        .z;
    let front = edge.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max);
    // The arch rises behind the ball of the foot and ends with a step at the heel.
    let bottom = |z: f32| {
        let f = ((z - heel) / ((front - heel) * 0.42)).clamp(0., 1.);
        let rise = (1. - f) * (1. - f) * (1. + 2. * f);
        floor + if z > heel { sole.arch * rise } else { 0. }
    };
    let flat = |p: Vec3| Vec2::new(p.x, p.z);
    let area: f32 = (0..n)
        .map(|i| flat(edge[i]).perp_dot(flat(edge[(i + 1) % n])))
        .sum();
    let outs: Vec<Vec3> = (0..n)
        .map(|i| {
            let d = flat(edge[(i + 1) % n]) - flat(edge[(i + n - 1) % n]);
            let out = -d.perp().normalize_or_zero() * area.signum();
            Vec3::new(out.x, 0., out.y)
        })
        .collect();
    // From the edge over the welt down to the floor.
    let mut rows: Vec<[[u32; 2]; 5]> = Vec::new();
    let mut along = 0.;
    for step in 0..=n {
        let i = step % n;
        if step > 0 {
            along += edge[i].distance(edge[(i + n - 1) % n]);
        }
        let (p, out) = (edge[i], outs[i]);
        let low = bottom(p.z + out.z * sole.welt);
        let places = [
            p,
            p + out * (sole.welt - 0.0006) + Vec3::Y * 0.001,
            p + out * sole.welt,
            Vec3::new(p.x, low + 0.0008, p.z) + out * sole.welt,
            Vec3::new(p.x, low, p.z) + out * (sole.welt - 0.0008),
        ];
        let (anchor, swing) = (
            shell.anchors[base[i] as usize],
            shell.swing[base[i] as usize],
        );
        let mut down = 0.;
        let row = std::array::from_fn(|k| {
            if k > 0 {
                down += places[k].distance(places[k - 1]);
            }
            let id = match k {
                0 => base[i],
                _ if step == n => rows[0][k][0],
                _ => shell.point(places[k], anchor, swing),
            };
            [
                id,
                shell.uv(Tile::Trim(sole.strip).uv(Vec2::new(along, down))),
            ]
        });
        rows.push(row);
    }
    for i in 1..rows.len() {
        for k in 1..5 {
            let facing = match k {
                1 => Vec3::Y,
                4 => outs[i % n] - Vec3::Y,
                _ => outs[i % n],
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
    // The bottom, with a step at the heel.
    let border: Vec<Vec2> = (0..n)
        .map(|i| flat(shell.points[rows[i][4][0] as usize]) * 1000.)
        .collect();
    let line = |z: f32| -> Vec<Vec2> {
        let mut xs: Vec<f32> = (0..n)
            .filter_map(|i| {
                let (a, b) = (border[i], border[(i + 1) % n]);
                ((a.y > z) != (b.y > z)).then(|| a.x + (b.x - a.x) * (z - a.y) / (b.y - a.y))
            })
            .collect();
        xs.sort_by(f32::total_cmp);
        let (Some(&a), Some(&b)) = (xs.first(), xs.last()) else {
            return Vec::new();
        };
        (1..8)
            .map(|k| Vec2::new(a + (b - a) * k as f32 / 8., z))
            .collect()
    };
    // The foot inside of the sole is hidden. It is as low as the floor.
    let top = edge.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    let inside = |p: Vec2| {
        let crosses = |i: &usize| {
            let (a, b) = (border[*i], border[(i + 1) % n]);
            (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y)
        };
        (0..n).filter(crosses).count() % 2 == 1
    };
    for surface in [&form.body, &form.tights] {
        shell
            .hidden
            .extend(surface.triangles.iter().flatten().filter(|id| {
                let p = form.positions[**id as usize];
                p.y < top && inside(flat(p) * 1000.)
            }));
    }
    let lines = [line(heel * 1000. - 0.4), line(heel * 1000. + 0.8)];
    let mesh = fill(&border, &lines, 14.);
    let surface = &form.tights;
    let names: Vec<[u32; 2]> = mesh
        .points
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let uv = Tile::Plain(sole.fabric).uv(*q * 0.001 + Vec2::splat(0.4));
            let id = if i < n {
                rows[i][4][0]
            } else {
                let p = Vec3::new(q.x * 0.001, bottom(q.y * 0.001), q.y * 0.001);
                let at = surface.nearest(&form.positions, p).2;
                let bind = Bind::Tights;
                shell.point(p, Anchor { bind, at }, 0.)
            };
            [id, shell.uv(uv)]
        })
        .collect();
    for t in &mesh.triangles {
        shell.triangle(t.map(|i| names[i as usize]), -Vec3::Y);
    }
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

/// The vertices of the body and of its helpers that lie under held cloth, away from its edges.
/// A garment under this one follows the helpers, so it is hidden there too. Cloth that moves
/// hides nothing, because a turn lifts it. No garment covers the head, but its jaw looks down at
/// a dress that is wide enough to cover the legs from afar.
fn hidden(pattern: &Pattern, settled: &Settled, form: &Form, swing: &[f32]) -> Vec<u32> {
    let held: Vec<[u32; 3]> = settled
        .triangles
        .iter()
        .copied()
        .filter(|t| t.iter().all(|i| swing[*i as usize] <= HELD))
        .collect();
    if held.is_empty() {
        return Vec::new();
    }
    let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for t in &settled.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut margins = vec![0f32; settled.points.len()];
    for piece in &settled.sewn.pieces {
        // The wide margin of a panel that swings is for its free edge.
        let panel = &pattern.panels[piece.panel];
        let swings = panel.nodes.iter().any(|node| node.swing > HELD);
        let margin = panel.margin.min(if swings { MARGIN } else { f32::MAX });
        for i in 0..piece.blank.places.len() {
            let id = settled.sewn.points[piece.first + i] as usize;
            margins[id] = margins[id].max(margin);
        }
    }
    let open: Vec<(Vec3, f32)> = edges
        .iter()
        .filter(|(_, n)| **n == 1)
        .map(|((a, _), _)| (settled.points[*a as usize], margins[*a as usize].powi(2)))
        .collect();
    let mut openings: Vec<(Vec3, f32)> = Vec::new();
    for opening in &pattern.openings {
        let span = &opening.span;
        let (from, to) = (span.from.min(span.to) - 1e-3, span.from.max(span.to) + 1e-3);
        for piece in settled.sewn.pieces.iter().filter(|p| p.panel == span.panel) {
            for segment in &piece.blank.sides[span.side as usize] {
                if segment.from < from || segment.to > to {
                    continue;
                }
                openings.extend(segment.ids.iter().map(|id| {
                    let point = settled.sewn.points[piece.first + *id as usize];
                    (settled.points[point as usize], opening.margin.powi(2))
                }));
            }
        }
    }
    // March along the outward direction through a field of the cloth.
    let mut field = Field::empty(&settled.points, 0.008, 0.02);
    field.add_cloth(
        &Solid {
            positions: &settled.points,
            triangles: &held,
        },
        0.,
    );
    let march = |p: Vec3, direction: Vec3, start: f32, end: f32| -> Option<f32> {
        let mut d = start;
        loop {
            let near = field.sample(p + direction * d).0;
            if near < 0.0045 {
                return Some(d);
            }
            d += near.clamp(0.002, 0.02);
            if d > end {
                return None;
            }
        }
    };
    // An edge is near this place of the cloth, so that one can look under it. An edge farther out
    // belongs to a layer over the one that covers the skin.
    let shown = |hit: Vec3, out: Vec3| {
        let near = |q: &Vec3, margin: &f32| q.distance_squared(hit) <= *margin;
        let edge = |(q, margin): &(Vec3, f32)| near(q, margin) && (*q - hit).dot(out) < LAYER;
        open.iter().any(edge) || openings.iter().any(|(q, margin)| near(q, margin))
    };
    let mut out = Vec::new();
    // The skirt helper only stands for the cloth that follows it. It can lie on both sides of
    // this garment.
    for (surface, start) in [(&form.body, 0.), (&form.tights, 0.), (&form.skirt, -0.08)] {
        let normals = form.normals(surface);
        let mut ids: Vec<u32> = surface.triangles.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| !form.on_head(*id));
        for id in ids {
            let p = form.positions[id as usize];
            let n = normals[id as usize];
            if march(p, n, start, pattern.cover).is_some_and(|d| !shown(p + n * d, n)) {
                out.push(id);
            }
        }
    }
    out
}

/// Show each polygon of the skin that would be hidden without one beside it. That is a hole in
/// the skin and not cover: its corners look past their neighbors at cloth farther away.
fn show_lone(skin: &[Vec<u32>], hidden: &mut Vec<u32>) {
    fn sides(polygon: &[u32]) -> impl Iterator<Item = (u32, u32)> {
        let next = polygon.iter().cycle().skip(1);
        let sides = polygon.iter().zip(next);
        sides.map(|(a, b)| (*a.min(b), *a.max(b)))
    }
    loop {
        let covered = |p: &&Vec<u32>| p.iter().all(|id| hidden.binary_search(id).is_ok());
        let covered: Vec<&Vec<u32>> = skin.iter().filter(covered).collect();
        let mut shared: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for side in covered.iter().flat_map(|p| sides(p)) {
            *shared.entry(side).or_default() += 1;
        }
        let (patches, lone): (Vec<_>, Vec<_>) = covered
            .into_iter()
            .partition(|p| sides(p).any(|side| shared[&side] > 1));
        let Some(first) = lone.first() else {
            return;
        };
        let kept: BTreeSet<u32> = patches.into_iter().flatten().copied().collect();
        let corners = lone.iter().copied().flatten().copied();
        let mut show: BTreeSet<u32> = corners.filter(|id| !kept.contains(id)).collect();
        if show.is_empty() {
            // Each corner belongs to a patch too.
            show.extend(first.iter());
        }
        hidden.retain(|id| !show.contains(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_polygon_that_would_be_hidden_alone_stays_visible() {
        // Four rows of five polygons between five rows of six vertices.
        let polygon = |x: u32, y: u32| {
            let at = |x: u32, y: u32| y * 6 + x;
            vec![at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)]
        };
        let skin: Vec<Vec<u32>> = (0..20).map(|i| polygon(i % 5, i / 5)).collect();
        let hide = |places: &[(u32, u32)]| -> Vec<u32> {
            let mut ids: Vec<u32> = places.iter().flat_map(|(x, y)| polygon(*x, *y)).collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        let patch = hide(&[(0, 0), (1, 0)]);
        let shown = |places: &[(u32, u32)]| {
            let mut hidden = hide(places);
            show_lone(&skin, &mut hidden);
            hidden
        };
        assert_eq!(shown(&[(0, 0), (1, 0)]), patch);
        assert_eq!(shown(&[(0, 0), (1, 0), (4, 3)]), patch);
        // This one touches the patch with a corner, which stays hidden with the patch.
        assert_eq!(shown(&[(0, 0), (1, 0), (2, 1)]), patch);
        // A vertex without a hidden polygon hides nothing of the skin, but parts of a garment.
        let mut single = vec![29];
        show_lone(&skin, &mut single);
        assert_eq!(single, [29]);
    }

    #[test]
    fn a_lone_polygon_between_patches_does_not_stay_hidden() {
        // Each corner of the first polygon belongs to another patch of two, and no patch lasts
        // without that corner.
        let mut skin = vec![vec![0, 1, 2, 3]];
        for corner in 0..4 {
            let first = 10 * (corner + 1);
            skin.push(vec![corner, first, first + 1, first + 2]);
            skin.push(vec![first + 1, first + 2, first + 3, first + 4]);
        }
        let mut hidden: Vec<u32> = skin.iter().flatten().copied().collect();
        hidden.sort_unstable();
        hidden.dedup();
        show_lone(&skin, &mut hidden);
        let gone = |p: &Vec<u32>| p.iter().all(|id| hidden.contains(id));
        assert!(!skin.iter().any(gone));
    }

    #[test]
    fn a_finished_garment_has_no_empty_triangle_and_no_unused_point() {
        let mut shell = Shell::default();
        let anchor = Anchor {
            bind: Bind::Body,
            at: Vec3::ZERO,
        };
        let places = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::splat(9.),
            Vec3::Y,
            Vec3::X * 2.,
            Vec3::X * 3.,
        ];
        let corners = places.map(|p| [shell.point(p, anchor, p.x), shell.uv(p.truncate())]);
        shell.triangle([corners[0], corners[1], corners[3]], Vec3::Z);
        // These three points lie on one line.
        shell.triangle([corners[1], corners[4], corners[5]], Vec3::Z);
        shell.compact();
        assert_eq!(shell.triangles, [[[0, 0], [1, 1], [2, 2]]]);
        assert_eq!(shell.points, [Vec3::ZERO, Vec3::X, Vec3::Y]);
        assert_eq!(shell.swing, [0., 1., 0.]);
        assert_eq!((shell.anchors.len(), shell.uvs.len()), (3, 3));
    }
}

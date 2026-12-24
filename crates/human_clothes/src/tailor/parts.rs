//! Small parts of a garment: straps, cords, eyelets, rivets, buckles, keys, bags and vials.
//!
//! A program describes a part as shapes in millimeters: a profile that turns around an axis, a
//! wire, a strip along a path, a plate or a cushion. It places the part on the sheet, so that it
//! sits on the cloth wherever the cloth has settled, or beside the standard body, so that it
//! lies on whatever the garment is worn over. All vertices of a part follow one place of the
//! body, so it keeps its shape.
use super::{
    Settled,
    cut::{Finder, fill},
    field::Field,
    finish::{Anchor, Shell, surface},
    form::Form,
    pattern::{Bind, Fixture, Hold, Pattern, Shape, ShapeKind, Skin, Strap},
    sew::Piece,
};
use human_core::{
    Vec2, Vec3,
    garment::{TRIM_WIDTH, Tile},
};
use std::f32::consts::TAU;

/// The largest distance between the stations of a strap, in meters.
const STATION: f32 = 0.008;

/// A closed strap whose places differ less than this in height is a belt, in meters.
const LEVEL: f32 = 0.08;

/// A strap comes from this far outside of its place, in meters.
const FAR: f32 = 0.08;

/// Finds places of the sheet on the settled cloth.
pub(super) struct Cloth<'a> {
    settled: &'a Settled,
    normals: &'a [Vec3],
    anchors: &'a [Anchor],
    swing: &'a [f32],
    size: Vec2,
    pieces: Vec<(&'a Piece, Finder)>,
}

/// A place for a part: the point, the outward direction, the right and the down direction, and
/// how the place follows the body.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub at: Vec3,
    pub out: Vec3,
    pub right: Vec3,
    pub down: Vec3,
    pub anchor: Anchor,
    pub swing: f32,
}

impl<'a> Cloth<'a> {
    pub fn new(
        pattern: &Pattern,
        settled: &'a Settled,
        normals: &'a [Vec3],
        anchors: &'a [Anchor],
        swing: &'a [f32],
    ) -> Self {
        let pieces = settled
            .sewn
            .pieces
            .iter()
            .map(|p| {
                (
                    p,
                    Finder::over(&p.blank.flat.points, &p.blank.flat.triangles),
                )
            })
            .collect();
        Self {
            settled,
            normals,
            anchors,
            swing,
            size: pattern.size,
            pieces,
        }
    }

    /// The corners of the area of a panel on the sheet for each of its copies, and how far the
    /// copy lies to the right.
    pub fn areas(&self, panel: usize) -> Vec<(Vec2, Vec2, f32)> {
        self.pieces
            .iter()
            .filter(|(p, _)| p.panel == panel)
            .map(|(p, _)| {
                let points = &p.blank.flat.points;
                let low = points.iter().copied().reduce(Vec2::min).unwrap_or_default();
                let high = points.iter().copied().reduce(Vec2::max).unwrap_or_default();
                (low, high, if p.mirrored { self.size.x } else { 0. })
            })
            .collect()
    }

    /// The place of a point that lies inside of a panel.
    pub fn inside(&self, panel: usize, q: Vec2, further: f32) -> Option<Spot> {
        let (_, finder) = self
            .pieces
            .iter()
            .find(|(p, _)| p.panel == panel && p.mirrored == (further > 0.))?;
        (finder.find(q).2 < 1e-3)
            .then(|| self.spot(q + Vec2::X * further))
            .flatten()
    }

    /// The place on the cloth of a point on the sheet. The other half of a mirrored panel lies
    /// one sheet further to the right. A point beside all panels takes the nearest place.
    pub fn spot(&self, q: Vec2) -> Option<Spot> {
        let mirrored = q.x >= self.size.x;
        let q = if mirrored {
            q - Vec2::X * self.size.x
        } else {
            q
        };
        let ((piece, _), (t, w, _)) = self
            .pieces
            .iter()
            .filter(|(p, _)| p.mirrored == mirrored)
            .map(|p| (p, p.1.find(q)))
            .min_by(|a, b| a.1.2.total_cmp(&b.1.2))?;
        let local = piece.blank.flat.triangles[t];
        let ids = local.map(|v| self.settled.sewn.points[piece.first + v as usize] as usize);
        let mix =
            |f: &dyn Fn(usize) -> Vec3| -> Vec3 { ids.iter().zip(w).map(|(&i, w)| f(i) * w).sum() };
        let out = mix(&|i| self.normals[i]).normalize_or(Vec3::Z);
        // The directions of the sheet on the cloth.
        let s = local.map(|v| piece.blank.flat.points[v as usize]);
        let p = ids.map(|i| self.settled.points[i]);
        let (e, f) = (s[1] - s[0], s[2] - s[0]);
        let (u, v) = (p[1] - p[0], p[2] - p[0]);
        let det = e.perp_dot(f);
        let flat = |d: Vec3| (d - out * d.dot(out)).normalize_or(Vec3::X);
        let right = flat((u * f.y - v * e.y) / det);
        let down = flat((v * e.x - u * f.x) / det);
        let near = (0..3)
            .max_by(|&a, &b| w[a].total_cmp(&w[b]))
            .unwrap_or_default();
        Some(Spot {
            at: mix(&|i| self.settled.points[i]),
            out,
            right,
            down: flat(down - right * down.dot(right)),
            anchor: Anchor {
                bind: self.anchors[ids[near]].bind,
                at: mix(&|i| self.anchors[i].at),
            },
            swing: ids.iter().zip(w).map(|(&i, w)| self.swing[i] * w).sum(),
        })
    }
}

/// The texture coordinate of a place on a part: meters along and around it.
fn skin(skin: Skin, along: f32, around: f32, share: f32) -> Vec2 {
    match skin {
        // A trim goes around once, whatever the size of the part is.
        Skin::Trim(k) => Tile::Trim(k).uv(Vec2::new(along, share * TRIM_WIDTH)),
        Skin::Plain(k) => Tile::Plain(k).uv(Vec2::new(along, 0.3 + around)),
        Skin::Sheet(_) => Vec2::ZERO,
    }
}

/// A smooth curve through points, with this many steps between two of them. The last value is
/// the place between the points.
fn smooth(points: &[(Vec3, f32)], steps: usize, closed: bool) -> Vec<(Vec3, f32, f32)> {
    let n = points.len();
    let at = |i: isize| -> (Vec3, f32) {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else if i < 0 {
            let (a, b) = (points[0], points[1.min(n - 1)]);
            (a.0 * 2. - b.0, a.1)
        } else if i as usize >= n {
            let (a, b) = (points[n - 1], points[n.saturating_sub(2)]);
            (a.0 * 2. - b.0, a.1)
        } else {
            points[i as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::new();
    for i in 0..spans as isize {
        let [a, b, c, d] = [i - 1, i, i + 1, i + 2].map(at);
        for k in 0..steps {
            let f = k as f32 / steps as f32;
            let (f2, f3) = (f * f, f * f * f);
            let p = (b.0 * 2.
                + (c.0 - a.0) * f
                + (a.0 * 2. - b.0 * 5. + c.0 * 4. - d.0) * f2
                + (b.0 * 3. - a.0 - c.0 * 3. + d.0) * f3)
                * 0.5;
            out.push((p, b.1 + (c.1 - b.1) * f, i as f32 + f));
        }
    }
    if !closed {
        out.push((points[n - 1].0, points[n - 1].1, (n - 1) as f32));
    }
    out
}

/// The direction of a path at one of its points.
fn direction(path: &[Vec3], i: usize, closed: bool) -> Vec3 {
    let n = path.len();
    let (prev, next) = if closed {
        ((i + n - 1) % n, (i + 1) % n)
    } else {
        (i.saturating_sub(1), (i + 1).min(n - 1))
    };
    (path[next] - path[prev]).normalize_or(Vec3::Y)
}

/// A place along a cord or a strap.
#[derive(Clone, Copy)]
struct Station {
    at: Vec3,
    /// Half of the width.
    half: f32,
    out: Vec3,
    anchor: Anchor,
    swing: f32,
}

/// A wire or a cord along its stations. `press` is the height of its section as a part of its
/// width.
fn tube(
    shell: &mut Shell,
    path: &[Station],
    closed: bool,
    sides: usize,
    press: Option<f32>,
    cover: Skin,
) {
    let n = path.len();
    let line: Vec<Vec3> = path.iter().map(|s| s.at).collect();
    let first = direction(&line, 0, closed);
    let mut axis = if press.is_some() && path[0].out.cross(first).length() > 0.1 {
        path[0].out
    } else {
        first.any_orthonormal_vector()
    };
    let mut rows: Vec<Vec<[u32; 2]>> = Vec::new();
    let mut length = 0.;
    // The seam of a closed wire has its own texture coordinates.
    for step in 0..n + usize::from(closed) {
        let i = step % n;
        let station = path[i];
        if step > 0 {
            length += station.at.distance(path[(i + n - 1) % n].at);
        }
        let d = direction(&line, i, closed);
        if press.is_some() {
            axis = station.out;
        }
        axis = (axis - d * axis.dot(d)).normalize_or(d.any_orthonormal_vector());
        let side = axis.cross(d);
        let height = press.unwrap_or(1.);
        let row = (0..=sides)
            .map(|k| {
                let share = k as f32 / sides as f32;
                let id = if step == n || k == sides {
                    u32::MAX
                } else {
                    let (sin, cos) = (share * TAU).sin_cos();
                    let p = station.at + (axis * (cos * height) + side * sin) * station.half;
                    shell.point(p, station.anchor, station.swing)
                };
                let uv = shell.uv(skin(cover, length, share * TAU * station.half, share));
                [id, uv]
            })
            .collect::<Vec<_>>();
        rows.push(row);
    }
    // Close the seams with the points of the first row and the first side.
    for r in 0..rows.len() {
        for k in 0..=sides {
            if rows[r][k][0] == u32::MAX {
                rows[r][k][0] = rows[r % n][k % sides][0];
            }
        }
    }
    for r in 1..rows.len() {
        for k in 1..=sides {
            let quad = [
                rows[r - 1][k - 1],
                rows[r][k - 1],
                rows[r][k],
                rows[r - 1][k],
            ];
            let middle = (path[r - 1].at + path[r % n].at) * 0.5;
            let p = quad.map(|q| shell.points[q[0] as usize]);
            shell.quad(quad, (p[0] + p[1] + p[2] + p[3]) * 0.25 - middle);
        }
    }
    if !closed {
        for (r, sign) in [(0, -1.), (n - 1, 1.)] {
            let station = path[r];
            let d = direction(&line, r, false) * sign;
            let tip = station.at + d * station.half * 0.45;
            let center = shell.point(tip, station.anchor, station.swing);
            let uv = rows[r][0][1];
            for k in 1..=sides {
                shell.triangle([[center, uv], rows[r][k - 1], rows[r][k]], d);
            }
        }
    }
}

/// A flat strap along its stations. `ground` gives the point under a place beside the middle
/// line; the strap lies on it.
fn strip(
    shell: &mut Shell,
    path: &[Station],
    closed: bool,
    thickness: f32,
    uv: &dyn Fn(f32, f32, f32) -> Vec2,
    ground: &dyn Fn(usize, f32, Vec3) -> Vec3,
) {
    let n = path.len();
    let line: Vec<Vec3> = path.iter().map(|s| s.at).collect();
    let mut rows: Vec<[[u32; 2]; 7]> = Vec::new();
    let mut length = 0.;
    for step in 0..n + usize::from(closed) {
        let i = step % n;
        let station = path[i];
        if step > 0 {
            length += station.at.distance(path[(i + n - 1) % n].at);
        }
        let side = direction(&line, i, closed)
            .cross(station.out)
            .normalize_or(Vec3::X);
        // Across the strap: the place, the height, and the part of the image.
        let half = station.half;
        let edge = (0.0009f32).min(half * 0.3);
        let section = [
            (-half, -0.0006, 0.),
            (-half, thickness * 0.65, 0.03),
            (-half + edge, thickness, 0.06),
            (0., thickness * 1.04, 0.5),
            (half - edge, thickness, 0.94),
            (half, thickness * 0.65, 0.97),
            (half, -0.0006, 1.),
        ];
        let row = std::array::from_fn(|k| {
            let (x, height, share) = section[k];
            let uv = shell.uv(uv(length, x, share));
            let id = if step == n {
                rows[0][k][0]
            } else {
                let p = ground(i, x, station.at + side * x) + station.out * height;
                shell.point(p, station.anchor, station.swing)
            };
            [id, uv]
        });
        rows.push(row);
    }
    for i in 1..rows.len() {
        for k in 1..7 {
            let quad = [
                rows[i - 1][k - 1],
                rows[i][k - 1],
                rows[i][k],
                rows[i - 1][k],
            ];
            let p = quad.map(|q| shell.points[q[0] as usize]);
            let middle = shell.points[rows[i][3][0] as usize];
            let facing = match k {
                1 | 6 => (p[2] + p[3]) * 0.5 - middle,
                _ => path[i % n].out,
            };
            shell.quad(quad, facing);
        }
    }
    if !closed && rows.len() > 1 {
        let last = rows.len() - 1;
        for (row, inner) in [(0, 1), (last, last - 1)] {
            let r = rows[row];
            let at = |row: usize| shell.points[rows[row][3][0] as usize];
            let away = at(row) - at(inner);
            shell.quad([r[0], r[1], r[5], r[6]], away);
            shell.quad([r[1], r[2], r[4], r[5]], away);
            shell.triangle([r[2], r[3], r[4]], away);
        }
    }
}

/// How a part stands in the world: millimeters of the part to meters.
#[derive(Clone, Copy)]
struct Stand {
    center: Vec3,
    right: Vec3,
    up: Vec3,
    out: Vec3,
    scale: f32,
    anchor: Anchor,
    swing: f32,
}

impl Stand {
    fn at(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.center + (self.right * x + self.up * y + self.out * z) * self.scale
    }

    fn turn(&self, d: Vec3) -> Vec3 {
        self.right * d.x + self.up * d.y + self.out * d.z
    }

    fn point(&self, shell: &mut Shell, p: Vec3) -> u32 {
        shell.point(self.at(p.x, p.y, p.z), self.anchor, self.swing)
    }
}

impl Shape {
    /// Add the shape to a garment.
    fn build(&self, shell: &mut Shell, stand: &Stand, size: Vec2) {
        match self.kind {
            ShapeKind::Wire | ShapeKind::Ring => {
                let closed = self.kind == ShapeKind::Ring;
                let points: Vec<_> = self
                    .points
                    .iter()
                    .map(|p| (Vec3::new(p[0], p[1], p[2]), p[3]))
                    .collect();
                let steps = if points.len() >= 12 { 1 } else { 4 };
                let path: Vec<Station> = smooth(&points, steps, closed)
                    .into_iter()
                    .map(|(p, r, _)| Station {
                        at: stand.at(p.x, p.y, p.z),
                        half: r * stand.scale,
                        out: stand.out,
                        anchor: stand.anchor,
                        swing: stand.swing,
                    })
                    .collect();
                let press = (self.press < 1.).then_some(self.press);
                tube(shell, &path, closed, self.sides, press, self.skin);
            }
            ShapeKind::Strip => {
                let points: Vec<_> = self
                    .points
                    .iter()
                    .map(|p| (Vec3::new(p[0], p[1], p[2]), p[3]))
                    .collect();
                // The strip bends around the axis that its path does not use.
                let flat = |k: usize| {
                    points
                        .iter()
                        .all(|(p, _)| (p[k] - points[0].0[k]).abs() < 1e-3)
                };
                let across = if flat(0) { Vec3::X } else { Vec3::Y };
                let steps = if points.len() >= 12 { 1 } else { 4 };
                let line = smooth(&points, steps, false);
                let places: Vec<Vec3> = line.iter().map(|(p, ..)| *p).collect();
                let path: Vec<Station> = line
                    .iter()
                    .enumerate()
                    .map(|(i, (p, half, _))| Station {
                        at: stand.at(p.x, p.y, p.z),
                        half: half * stand.scale,
                        // For a path that starts at the back and comes over the top to the
                        // front, this is the outside.
                        out: stand
                            .turn(direction(&places, i, false).cross(across))
                            .normalize_or(stand.out),
                        anchor: stand.anchor,
                        swing: stand.swing,
                    })
                    .collect();
                let thickness = self.press * stand.scale;
                let uv = |along: f32, x: f32, share: f32| match self.skin {
                    Skin::Sheet(center) => {
                        let p = Vec2::new(x, along) / stand.scale;
                        Tile::Sheet.uv((center + p) / size)
                    }
                    other => skin(other, along, x, share),
                };
                strip(shell, &path, false, thickness, &uv, &|_, _, p| p);
            }
            ShapeKind::Lathe => self.lathe(shell, stand, size),
            ShapeKind::Plate => self.plate(shell, stand, size),
            ShapeKind::Cushion => self.cushion(shell, stand, size),
        }
    }

    /// Turn a profile around the axis of the part. Each point has a radius and a height.
    fn lathe(&self, shell: &mut Shell, stand: &Stand, size: Vec2) {
        let sides = self.sides;
        let mut rows: Vec<Vec<[u32; 2]>> = Vec::new();
        let mut length = 0.;
        for (i, p) in self.points.iter().enumerate() {
            if i > 0 {
                let q = &self.points[i - 1];
                length += Vec2::new(p[0] - q[0], p[1] - q[1]).length() * stand.scale;
            }
            let tip = p[0] <= 1e-3;
            let mut row: Vec<[u32; 2]> = Vec::new();
            for k in 0..=sides {
                let share = k as f32 / sides as f32;
                let (sin, cos) = (share * TAU).sin_cos();
                let (x, y) = (p[0] * cos, p[0] * sin);
                let id = if k > 0 && (tip || k == sides) {
                    row[0][0]
                } else {
                    stand.point(shell, Vec3::new(x, y, p[1]))
                };
                let uv = match self.skin {
                    Skin::Sheet(center) => Tile::Sheet.uv((center + Vec2::new(x, -y)) / size),
                    other => skin(other, share * TAU * p[0].max(1.) * stand.scale, length, 0.5),
                };
                row.push([id, shell.uv(uv)]);
            }
            rows.push(row);
        }
        for r in 1..rows.len() {
            // The outside lies to the left of the profile.
            let (a, b) = (&self.points[r - 1], &self.points[r]);
            let (dr, dh) = (b[0] - a[0], b[1] - a[1]);
            for k in 1..=sides {
                let quad = [
                    rows[r - 1][k - 1],
                    rows[r][k - 1],
                    rows[r][k],
                    rows[r - 1][k],
                ];
                let (sin, cos) = ((k as f32 - 0.5) / sides as f32 * TAU).sin_cos();
                shell.quad(quad, stand.turn(Vec3::new(-cos * dh, -sin * dh, dr)));
            }
        }
    }

    fn flat_uv(&self, p: Vec2, size: Vec2, scale: f32) -> Vec2 {
        let p = Vec2::new(p.x, -p.y);
        match self.skin {
            Skin::Sheet(center) => Tile::Sheet.uv((center + p) / size),
            Skin::Trim(k) => Tile::Trim(k).uv(p * scale + Vec2::splat(TRIM_WIDTH * 0.5)),
            Skin::Plain(k) => Tile::Plain(k).uv(p * scale + Vec2::splat(0.3)),
        }
    }

    /// The border of a plate or a cushion, counterclockwise.
    fn border(&self) -> Vec<Vec2> {
        let mut border: Vec<Vec2> = self.points.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let n = border.len();
        let area: f32 = (0..n)
            .map(|i| border[i].perp_dot(border[(i + 1) % n]))
            .sum();
        if area < 0. {
            border.reverse();
        }
        border
    }

    /// A flat plate with a beveled border. Its thickness is the third value of the first point.
    fn plate(&self, shell: &mut Shell, stand: &Stand, size: Vec2) {
        let border = self.border();
        let thickness = self.points[0][2].max(0.2);
        let bevel = (thickness * 0.35).min(0.8);
        let flat = fill(&border, &[], self.press.max(1.));
        // Each vertex of the border moves in along the mean of its two edges.
        let n = border.len();
        let inward: Vec<Vec2> = (0..n)
            .map(|i| {
                let (a, b, c) = (border[(i + n - 1) % n], border[i], border[(i + 1) % n]);
                let d = (b - a).normalize_or_zero() + (c - b).normalize_or_zero();
                d.normalize_or_zero().perp()
            })
            .collect();
        let mut rims: Vec<Vec<[u32; 2]>> = Vec::new();
        for sign in [1f32, -1.] {
            let facing = stand.out * sign;
            let corner = |shell: &mut Shell, p: Vec2, z: f32| {
                let id = stand.point(shell, p.extend(z * sign));
                [id, shell.uv(self.flat_uv(p, size, stand.scale))]
            };
            let ids: Vec<[u32; 2]> = flat
                .points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let p = if i < n { *p + inward[i] * bevel } else { *p };
                    corner(shell, p, thickness * 0.5)
                })
                .collect();
            let rim: Vec<[u32; 2]> = border
                .iter()
                .map(|p| corner(shell, *p, thickness * 0.5 - bevel))
                .collect();
            for t in &flat.triangles {
                shell.triangle(t.map(|i| ids[i as usize]), facing);
            }
            for i in 0..n {
                let j = (i + 1) % n;
                let away = stand.turn(-(inward[i] + inward[j]).extend(0.));
                shell.quad([ids[i], rim[i], rim[j], ids[j]], away + facing);
            }
            rims.push(rim);
        }
        for i in 0..n {
            let j = (i + 1) % n;
            let away = stand.turn(-(inward[i] + inward[j]).extend(0.));
            shell.quad([rims[0][i], rims[1][i], rims[1][j], rims[0][j]], away);
        }
    }

    /// A plate that bulges like a filled bag. The third and the fourth value of the first point
    /// are its thickness and the width of its round border, and `sides` is the thickness of its
    /// back in percent.
    fn cushion(&self, shell: &mut Shell, stand: &Stand, size: Vec2) {
        let border = self.border();
        let [_, _, thickness, round] = self.points[0];
        let back = self.sides as f32 * 0.01;
        let flat = fill(&border, &[], self.press.max(2.));
        let n = border.len();
        let depth = |p: Vec2| {
            let mut best = f32::INFINITY;
            for i in 0..n {
                let (a, b) = (border[i], border[(i + 1) % n]);
                let d = b - a;
                let f = ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0., 1.);
                best = best.min(p.distance(a + d * f));
            }
            let f = 1. - (best / round.max(1.)).min(1.);
            (1. - f * f).max(0.).sqrt()
        };
        let mut depths: Vec<f32> = flat.points.iter().map(|p| depth(*p)).collect();
        // The distance to the border has creases where two sides are equally near. A filled bag
        // is round there.
        for _ in 0..10 {
            let mut sums = vec![(0f32, 0f32); depths.len()];
            for t in &flat.triangles {
                for k in 0..3 {
                    let (i, j) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    sums[i].0 += depths[j];
                    sums[i].1 += 1.;
                    sums[j].0 += depths[i];
                    sums[j].1 += 1.;
                }
            }
            for i in n..depths.len() {
                depths[i] = (depths[i] + sums[i].0 / sums[i].1) * 0.5;
            }
        }
        // Each side has its own border: where the bag is thin, one normal for both sides would
        // vanish.
        for (height, facing) in [(thickness, stand.out), (-thickness * back, -stand.out)] {
            let names: Vec<[u32; 2]> = flat
                .points
                .iter()
                .zip(&depths)
                .map(|(p, depth)| {
                    let id = stand.point(shell, p.extend(height * depth));
                    [id, shell.uv(self.flat_uv(*p, size, stand.scale))]
                })
                .collect();
            for t in &flat.triangles {
                shell.triangle(t.map(|i| names[i as usize]), facing);
            }
        }
    }
}

impl Strap {
    /// A strap that is as thick as wide is a cord.
    fn round(&self) -> bool {
        self.thickness >= self.width
    }

    /// The height of its middle line above the layer under it.
    fn height(&self) -> f32 {
        self.lift + if self.round() { self.width * 0.5 } else { 0. }
    }
}

/// A strap that presses down what is under it.
pub(super) struct Press {
    path: Vec<Vec3>,
    /// Half of the width.
    half: f32,
    closed: bool,
}

impl Press {
    /// Whether the strap lies over a place of the cloth, seen along the direction `out`.
    pub fn over(&self, p: Vec3, out: Vec3) -> bool {
        let flat = |v: Vec3| v - out * v.dot(out);
        let n = self.path.len();
        (0..if self.closed { n } else { n - 1 }).any(|i| {
            let (a, b) = (self.path[i], self.path[(i + 1) % n]);
            // The strap on the other side of the body is not over this place.
            if a.distance_squared(p) > (self.half + 0.04).powi(2) {
                return false;
            }
            let (along, to) = (flat(b - a), flat(p - a));
            let f = (to.dot(along) / along.length_squared().max(1e-12)).clamp(0., 1.);
            to.distance(along * f) < self.half
        })
    }
}

/// The layers that a garment is worn over: the body and the cloth under it.
pub(super) struct Ground<'a> {
    pub form: &'a Form,
    pub field: &'a Field,
}

impl Ground<'_> {
    fn anchor(&self, bind: Bind, p: Vec3) -> Anchor {
        let near = surface(self.form, bind, p).nearest(&self.form.positions, p);
        Anchor { bind, at: near.2 }
    }

    /// Bring a point from outside to this distance from the outermost layer under it. The layers
    /// are open sheets, so a point that starts between two of them would stay there.
    fn land(&self, p: Vec3, distance: f32) -> Vec3 {
        let (_, away) = self.form.field.sample(p);
        let away = away.normalize_or(Vec3::new(p.x, 0., p.z).normalize_or(Vec3::Z));
        // Not so far that another part of the body is nearer: above the shoulder is the head.
        let from_body = |d: f32| self.form.field.sample(p + away * d).0;
        let mut d = 0.;
        while d < FAR && from_body(d + 0.005) > from_body(d) {
            d += 0.005;
        }
        loop {
            let q = p + away * d;
            let near = self.field.sample(q).0;
            if near < distance + 0.0005 || d < -FAR {
                return self.field.settle(q, distance);
            }
            d -= (near - distance).clamp(0.0005, 0.01);
        }
    }

    /// The way of a strap beside the body: pull it tight, and keep it off everything under it.
    fn pull(&self, strap: &Strap, mirrored: bool) -> Vec<Station> {
        let points: Vec<(Vec3, f32)> = strap
            .points
            .iter()
            .map(|p| {
                let x = if mirrored { -p[0] } else { p[0] };
                let at = Vec3::new(x, p[1], p[2]) * 0.001;
                let at = self.form.carry(at, strap.bind);
                (at, p[3])
            })
            .collect();
        let lift = strap.height();
        let mut line: Vec<(Vec3, f32, f32)> = smooth(&points, 16, strap.closed);
        let even = |line: &[(Vec3, f32, f32)]| -> Vec<(Vec3, f32, f32)> {
            // Stations at equal distances.
            let n = line.len();
            let last = if strap.closed { n } else { n - 1 };
            let mut sums = vec![0f32];
            for i in 0..last {
                sums.push(sums[i] + line[i].0.distance(line[(i + 1) % n].0));
            }
            let total = sums[last];
            let station = (strap.width * 1.2).clamp(0.002, STATION);
            let count = ((total / station).round() as usize).max(3);
            let count_points = if strap.closed { count } else { count + 1 };
            let mut k = 0;
            (0..count_points)
                .map(|i| {
                    let d = total * i as f32 / count as f32;
                    while k + 1 < last && sums[k + 1] < d {
                        k += 1;
                    }
                    let f = ((d - sums[k]) / (sums[k + 1] - sums[k]).max(1e-9)).clamp(0., 1.);
                    let (a, b) = (line[k], line[(k + 1) % n]);
                    let end = if k + 1 == n { a.2 + 1. } else { b.2 };
                    (
                        a.0.lerp(b.0, f),
                        a.1 + (b.1 - a.1) * f,
                        a.2 + (end - a.2) * f,
                    )
                })
                .collect()
        };
        line = even(&line);
        let clear = |p: Vec3| {
            if self.field.sample(p).0 < lift {
                self.field.settle(p, lift)
            } else {
                p
            }
        };
        for p in &mut line {
            p.0 = if strap.cling {
                self.land(p.0, lift)
            } else {
                clear(p.0)
            };
        }
        // A belt stays at its height. Pulled tight, it would slide to the narrowest place.
        let heights = line.iter().map(|p| p.0.y);
        let (low, high) = heights.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), y| {
            (low.min(y), high.max(y))
        });
        let level = strap.closed && high - low < LEVEL;
        for round in 0..strap.taut {
            let old: Vec<Vec3> = line.iter().map(|p| p.0).collect();
            let n = old.len();
            for i in 0..n {
                if !strap.closed && (i == 0 || i == n - 1) {
                    continue;
                }
                let middle = (old[(i + n - 1) % n] + old[(i + 1) % n]) * 0.5;
                line[i].0 = clear(old[i].lerp(middle, 0.8));
                if level {
                    line[i].0.y = old[i].y;
                }
            }
            if round % 16 == 15 {
                line = even(&line);
            }
        }
        let n = line.len();
        let mut outs: Vec<Vec3> = line
            .iter()
            .map(|p| {
                let (_, out) = self.field.sample(p.0);
                out.normalize_or(Vec3::new(p.0.x, 0., p.0.z).normalize_or(Vec3::Z))
            })
            .collect();
        // A strap is stiff across its width: over an edge it turns slowly.
        for _ in 0..12 {
            let old = outs.clone();
            for i in 0..n {
                let (a, b) = if strap.closed {
                    ((i + n - 1) % n, (i + 1) % n)
                } else {
                    (i.saturating_sub(1), (i + 1).min(n - 1))
                };
                outs[i] = (old[a] + old[i] * 2. + old[b]).normalize_or(old[i]);
            }
        }
        let places: Vec<Vec3> = line.iter().map(|p| p.0).collect();
        line.iter()
            .enumerate()
            .map(|(i, &(at, scale, _))| {
                let d = direction(&places, i, strap.closed);
                let f = i as f32 / (n - 1).max(1) as f32;
                Station {
                    at,
                    half: strap.width * 0.5 * scale,
                    out: (outs[i] - d * outs[i].dot(d)).normalize_or(outs[i]),
                    anchor: self.anchor(strap.bind, at),
                    swing: strap.swing[0] + (strap.swing[1] - strap.swing[0]) * f,
                }
            })
            .collect()
    }

    /// How far the left edge, the middle and the right edge of a strap lie above its path, so that
    /// the strap stays off the layer under it. The strap is stiff: it changes slowly along its way.
    fn rise(&self, path: &[Station], closed: bool, lift: f32) -> Vec<[f32; 3]> {
        let line: Vec<Vec3> = path.iter().map(|s| s.at).collect();
        let mut rise: Vec<[f32; 3]> = path
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let side = direction(&line, i, closed)
                    .cross(s.out)
                    .normalize_or(Vec3::X);
                [-s.half, 0., s.half].map(|x| {
                    let d = self.field.sample(s.at + side * x).0;
                    (lift - d).clamp(0., 0.012)
                })
            })
            .collect();
        let n = rise.len();
        let near = |i: usize, step: isize| -> usize {
            let k = i as isize + step;
            if closed {
                k.rem_euclid(n as isize) as usize
            } else {
                k.clamp(0, n as isize - 1) as usize
            }
        };
        // The highest place nearby, and then the mean.
        for round in 0..4 {
            let old = rise.clone();
            for i in 0..n {
                rise[i] = std::array::from_fn(|k| {
                    let values = [-1, 0, 1].map(|step| old[near(i, step)][k]);
                    if round < 2 {
                        values.into_iter().fold(0., f32::max)
                    } else {
                        values.iter().sum::<f32>() / 3.
                    }
                });
            }
        }
        rise
    }

    /// Add a strap beside the body.
    fn strap(&self, shell: &mut Shell, strap: &Strap, mirrored: bool) -> Vec<Station> {
        let path = self.pull(strap, mirrored);
        let lift = strap.height();
        if strap.round() {
            tube(shell, &path, strap.closed, strap.sides, None, strap.skin);
        } else {
            let rise = self.rise(&path, strap.closed, lift);
            let lay = |i: usize, x: f32, p: Vec3| {
                let [left, middle, right] = rise[i];
                let f = x / path[i].half.max(1e-6);
                let side = if f < 0. { left } else { right };
                p + path[i].out * (middle + (side - middle) * f.abs())
            };
            let uv = |along, x, share| skin(strap.skin, along, x, share);
            strip(shell, &path, strap.closed, strap.thickness, &uv, &lay);
        }
        path
    }

    /// The way of a strap that belongs to another garment and lies on this one.
    pub fn press(&self, strap: &Strap, mirrored: bool) -> Press {
        Press {
            path: self.pull(strap, mirrored).iter().map(|s| s.at).collect(),
            half: strap.width * 0.5,
            closed: strap.closed,
        }
    }

    /// The angle that a hanging thing leans out below, so that it lies on what is under it.
    fn lean(&self, at: Vec3, out: Vec3, down: Vec3) -> f32 {
        const STEP: f32 = 0.003;
        (1..=4)
            .map(|k| {
                let low = k as f32 * 0.03;
                let far = (0..40)
                    .map(|i| i as f32 * STEP)
                    .find(|far| self.field.sample(at + down * low + out * *far).0 > 0.)
                    .unwrap_or(40. * STEP);
                (far / low).atan()
            })
            .fold(0f32, f32::max)
            .min(0.8)
    }

    /// The place of a fixture, from its point beside the standard body.
    fn spot(&self, fixture: &Fixture, mirrored: bool, straps: &[Vec<Station>]) -> Spot {
        let mut place = fixture.at * 0.001;
        if mirrored {
            place.x = -place.x;
        }
        let start = self.form.carry(place, fixture.bind);
        let level = |out: Vec3| Vec3::new(out.x, 0., out.z).normalize_or(Vec3::Z);
        let mut swing = fixture.swing;
        let mut along = None;
        let (at, out) = match fixture.hold {
            Hold::Ground | Hold::Upright => {
                let at = self.field.settle(start, 0.);
                let (_, out) = self.field.sample(self.field.settle(start, 0.004));
                (at, out.normalize_or(Vec3::Z))
            }
            Hold::Strap(k) | Hold::Hanging(k) => {
                let path = &straps[k];
                let near = |i: &usize| path[*i].at.distance_squared(start);
                let i = (0..path.len())
                    .min_by(|a, b| near(a).total_cmp(&near(b)))
                    .unwrap_or_default();
                let line: Vec<Vec3> = path.iter().map(|s| s.at).collect();
                along = Some(direction(&line, i, false));
                swing = swing.max(path[i].swing);
                (path[i].at, path[i].out)
            }
        };
        let out = match fixture.hold {
            Hold::Upright | Hold::Hanging(_) => level(out),
            _ => out,
        };
        let right = match (fixture.hold, along) {
            (Hold::Strap(_), Some(d)) => d,
            _ => Vec3::Y.cross(out).normalize_or(Vec3::X),
        };
        // The up direction of the part is `out` x `right`; the mirror image turns only `right`.
        let mut down = -out.cross(right);
        let mut out = out;
        if matches!(fixture.hold, Hold::Upright | Hold::Hanging(_)) {
            let (sin, cos) = self.lean(at, out, down).sin_cos();
            (out, down) = (out * cos - down * sin, down * cos + out * sin);
        }
        Spot {
            at,
            out,
            right: if mirrored { -right } else { right },
            down,
            anchor: self.anchor(fixture.bind, at),
            swing,
        }
    }
}

/// Add all small parts of a pattern.
pub(super) fn add(pattern: &Pattern, cloth: &Cloth<'_>, ground: &Ground<'_>, shell: &mut Shell) {
    for ribbon in &pattern.ribbons {
        // Points on the sheet about 9 mm apart.
        let points: Vec<(Vec3, f32)> = ribbon
            .points
            .iter()
            .map(|p| (p.at.extend(p.lift), p.radius))
            .collect();
        let mut line: Vec<(Vec3, f32)> = Vec::new();
        let sheet = |p: Vec3| p.truncate();
        for (p, scale, _) in smooth(&points, 12, false) {
            let far = |q: &(Vec3, f32)| sheet(q.0).distance(sheet(p)) > 9.;
            if line.last().is_none_or(far) {
                line.push((p, scale));
            }
        }
        let end = points[points.len() - 1];
        if line
            .last()
            .is_some_and(|q| sheet(q.0).distance(sheet(end.0)) > 2.)
        {
            line.push(end);
        }
        let spots: Vec<Spot> = line.iter().filter_map(|p| cloth.spot(sheet(p.0))).collect();
        if spots.len() < 2 || spots.len() != line.len() {
            continue;
        }
        let mut path: Vec<Station> = spots
            .iter()
            .zip(&line)
            .map(|(spot, (p, scale))| Station {
                at: spot.at + spot.out * p.z * 0.001,
                half: ribbon.width * 0.0005 * scale,
                out: spot.out,
                anchor: spot.anchor,
                swing: spot.swing,
            })
            .collect();
        // A strap that starts and ends at the same place of a seam goes around.
        let n = path.len();
        let closed = n > 4 && path[0].at.distance(path[n - 1].at) < 0.008;
        if closed {
            path.pop();
        }
        // A strap is stiffer than the cloth: it spans small folds.
        let n = path.len();
        for _ in 0..12 {
            let old = path.clone();
            for i in 0..n {
                if !closed && (i == 0 || i == n - 1) {
                    continue;
                }
                let (prev, next) = (old[(i + n - 1) % n], old[(i + 1) % n]);
                let middle = (prev.at + next.at) * 0.5;
                let at = old[i].at.lerp(middle, 0.5);
                let height = (at - spots[i].at).dot(spots[i].out);
                let low = (line[i].0.z * 0.001 - height).max(0.);
                path[i].at = at + spots[i].out * low;
                let out = prev.out + old[i].out * 2. + next.out;
                path[i].out = out.normalize_or(old[i].out);
            }
        }
        let flat: Vec<Vec3> = line.iter().map(|(p, _)| sheet(*p).extend(0.)).collect();
        let lay = |i: usize, x: f32, p: Vec3| {
            let d = direction(&flat, i, false).truncate();
            // The sheet has Y down: its right side is on the other side of the path.
            let q = sheet(line[i].0) + Vec2::new(-d.y, d.x) * x * 1000.;
            let Some(under) = cloth.spot(q) else { return p };
            let low = (under.at - p).dot(path[i].out) + line[i].0.z * 0.001;
            p + path[i].out * low.clamp(-0.001, 0.006)
        };
        let thickness = ribbon.thickness * 0.001;
        let uv = |along, x, share| skin(ribbon.skin, along, x, share);
        strip(shell, &path, closed, thickness, &uv, &lay);
    }
    for cord in &pattern.cords {
        let spots: Vec<(Spot, f32, f32)> = cord
            .points
            .iter()
            .filter_map(|p| Some((cloth.spot(p.at)?, p.lift * 0.001, p.radius * 0.001)))
            .collect();
        let n = spots.len();
        if n < 2 {
            continue;
        }
        let path: Vec<(Vec3, f32)> = spots
            .iter()
            .map(|(s, lift, radius)| (s.at + s.out * *lift, *radius))
            .collect();
        let mut stations: Vec<Station> = smooth(&path, cord.steps, cord.closed)
            .into_iter()
            .map(|(at, half, place)| {
                let (k, f) = (place as usize, place.fract());
                let (a, b) = (&spots[k % n].0, &spots[(k + 1) % n].0);
                let b = if k + 1 >= n && !cord.closed { a } else { b };
                Station {
                    at,
                    half,
                    out: a.out,
                    anchor: Anchor {
                        bind: if f < 0.5 {
                            a.anchor.bind
                        } else {
                            b.anchor.bind
                        },
                        at: a.anchor.at.lerp(b.anchor.at, f),
                    },
                    swing: a.swing + (b.swing - a.swing) * f,
                }
            })
            .collect();
        // Between two far points a cord goes around the body, not through it.
        for _ in 0..6 {
            let old = stations.clone();
            for i in 1..stations.len() - 1 {
                let clear = old[i].half + 0.0015;
                if ground.field.sample(old[i].at).0 < clear {
                    stations[i].at = ground.field.settle(old[i].at, clear);
                } else {
                    let middle = (old[i - 1].at + old[i + 1].at) * 0.5;
                    let near = ground.field.sample(middle).0 < clear * 2.;
                    stations[i].at = old[i].at.lerp(middle, if near { 0.3 } else { 0. });
                }
            }
        }
        tube(shell, &stations, cord.closed, cord.sides, None, cord.skin);
    }
    let mut straps = Vec::new();
    for strap in &pattern.straps {
        straps.push(ground.strap(shell, strap, false));
        if strap.mirrored {
            ground.strap(shell, strap, true);
        }
    }
    let mut build = |spot: Spot, group: usize, turn: f32, lift: f32, scale: f32, tilt: f32| {
        // The part has X to the right, Y up and Z away from the cloth.
        let (sin, cos) = turn.to_radians().sin_cos();
        let right = spot.right * cos - spot.down * sin;
        let up = -spot.right * sin - spot.down * cos;
        let (sin, cos) = tilt.to_radians().sin_cos();
        let stand = Stand {
            center: spot.at + spot.out * lift * 0.001,
            right,
            up: up * cos + spot.out * sin,
            out: spot.out * cos - up * sin,
            scale: scale * 0.001,
            anchor: spot.anchor,
            swing: spot.swing,
        };
        for shape in pattern.shapes.iter().filter(|s| s.group == group) {
            shape.build(shell, &stand, pattern.size);
        }
    };
    for part in &pattern.parts {
        if let Some(spot) = cloth.spot(part.at) {
            build(
                spot, part.group, part.turn, part.lift, part.scale, part.tilt,
            );
        }
    }
    for fixture in &pattern.fixtures {
        for mirrored in [false, true] {
            if mirrored && !fixture.mirrored {
                continue;
            }
            let spot = ground.spot(fixture, mirrored, &straps);
            let [turn, lift, scale, tilt] = fixture.fit;
            build(spot, fixture.group, turn, lift, scale, tilt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHOR: Anchor = Anchor {
        bind: Bind::Body,
        at: Vec3::ZERO,
    };

    /// A part at the origin, one meter for a unit.
    fn build(kind: ShapeKind, sides: usize, press: f32, points: Vec<[f32; 4]>) -> Shell {
        let shape = Shape {
            group: 1,
            kind,
            skin: Skin::Plain(1),
            sides,
            press,
            points,
        };
        let stand = Stand {
            center: Vec3::ZERO,
            right: Vec3::X,
            up: Vec3::Y,
            out: Vec3::Z,
            scale: 1.,
            anchor: ANCHOR,
            swing: 0.,
        };
        let mut shell = Shell::default();
        shape.build(&mut shell, &stand, Vec2::ONE);
        shell
    }

    /// Six times the volume that the triangles enclose. It is positive when they face outward.
    fn volume(shell: &Shell) -> f32 {
        let at = |corner: [u32; 2]| shell.points[corner[0] as usize];
        let part = |t: &[[u32; 2]; 3]| at(t[0]).dot(at(t[1]).cross(at(t[2])));
        shell.triangles.iter().map(part).sum()
    }

    #[test]
    fn each_solid_part_faces_outward() {
        let square = |high: f32, round: f32| {
            vec![
                [-10., -10., high, round],
                [10., -10., 0., 0.],
                [10., 10., 0., 0.],
                [-10., 10., 0., 0.],
            ]
        };
        let plate = build(ShapeKind::Plate, 0, 5., square(2., 0.));
        let bevel = 6. * 20. * 20. * 2.;
        assert!(
            (volume(&plate) / bevel - 1.).abs() < 0.1,
            "{}",
            volume(&plate)
        );
        // Points around the border in the other direction give the same plate.
        let mut turned = square(2., 0.);
        turned[1..].reverse();
        let other = build(ShapeKind::Plate, 0, 5., turned);
        assert!((volume(&other) - volume(&plate)).abs() < 1.);
        assert!(volume(&build(ShapeKind::Cushion, 30, 4., square(6., 5.))) > 0.);
        let wire = vec![[0., 0., 0., 2.], [0., 30., 0., 2.]];
        let cylinder = 6. * std::f32::consts::PI * 4. * 30.;
        let volume_of_wire = volume(&build(ShapeKind::Wire, 12, 1., wire));
        assert!(
            (volume_of_wire / cylinder - 1.).abs() < 0.15,
            "{volume_of_wire}"
        );
        let dome = vec![
            [0., 4., 0., 0.],
            [4., 2., 0., 0.],
            [5., 0., 0., 0.],
            [0., 0., 0., 0.],
        ];
        assert!(volume(&build(ShapeKind::Lathe, 12, 1., dome)) > 0.);
    }

    #[test]
    fn a_smooth_curve_goes_through_its_points() {
        let points: Vec<(Vec3, f32)> = [(0., 0.), (1., 2.), (3., 1.), (4., 4.)]
            .iter()
            .map(|(x, y)| (Vec3::new(*x, *y, 0.), *x))
            .collect();
        for closed in [false, true] {
            let curve = smooth(&points, 5, closed);
            for (k, (p, radius)) in points.iter().enumerate() {
                let (q, r, place) = curve[k * 5];
                assert!(q.distance(*p) < 1e-5 && (r - radius).abs() < 1e-5);
                assert_eq!(place, k as f32);
            }
            assert_eq!(curve.len(), if closed { 20 } else { 16 });
        }
    }
}

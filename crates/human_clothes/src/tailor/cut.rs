//! Cuts a panel of the pattern into triangles of an even size.
//!
//! The nodes of a panel form a grid. Between them each value follows a smooth curve, so a
//! place in a panel has the coordinates `s` (along a row, from 0 to 1) and `t` (from the
//! first row to the last one).
use human_core::Vec2;

/// Interpolates the nodes of a grid with Catmull-Rom curves.
pub(super) struct Cage<'a, T> {
    pub rows: usize,
    pub cols: usize,
    pub nodes: &'a [T],
    /// The rows and the columns where the curves have a corner.
    pub creases: [&'a [usize]; 2],
}

fn weights(f: f32) -> [f32; 4] {
    let (f2, f3) = (f * f, f * f * f);
    [
        0.5 * (-f3 + 2. * f2 - f),
        0.5 * (3. * f3 - 5. * f2 + 2.),
        0.5 * (-3. * f3 + 4. * f2 + f),
        0.5 * (f3 - f2),
    ]
}

/// The four nodes around a place on an axis with `n` nodes, and their weights. Beyond an end
/// or a crease the curve continues straight, which moves its weight to the last two nodes.
fn stencil(n: usize, at: f32, creases: &[usize]) -> ([usize; 4], [f32; 4]) {
    if n == 1 {
        return ([0; 4], [1., 0., 0., 0.]);
    }
    let x = at.clamp(0., 1.) * (n - 1) as f32;
    let i = (x as usize).min(n - 2);
    let mut w = weights(x - i as f32);
    let mut id = [i.saturating_sub(1), i, i + 1, (i + 2).min(n - 1)];
    if i == 0 || creases.contains(&i) {
        // The node before the first one mirrors the second one.
        w[1] += 2. * w[0];
        w[2] -= w[0];
        w[0] = 0.;
        id[0] = i;
    }
    if i + 2 > n - 1 || creases.contains(&(i + 1)) {
        w[2] += 2. * w[3];
        w[1] -= w[3];
        w[3] = 0.;
        id[3] = i + 1;
    }
    (id, w)
}

impl<T> Cage<'_, T>
where
    T: Copy + Default + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>,
{
    pub fn at(&self, s: f32, t: f32) -> T {
        let (cols, u) = stencil(self.cols, s, self.creases[1]);
        let (rows, v) = stencil(self.rows, t, self.creases[0]);
        let mut sum = T::default();
        for (r, v) in rows.into_iter().zip(v) {
            for (c, u) in cols.into_iter().zip(u) {
                if u * v != 0. {
                    sum = sum + self.nodes[r * self.cols + c] * (u * v);
                }
            }
        }
        sum
    }
}

/// The sides of a panel. The first row is the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    /// The place in the panel at a part of the side, from left to right or from top to bottom.
    pub fn place(self, f: f32) -> Vec2 {
        match self {
            Self::Top => Vec2::new(f, 0.),
            Self::Right => Vec2::new(1., f),
            Self::Bottom => Vec2::new(f, 1.),
            Self::Left => Vec2::new(0., f),
        }
    }
}

/// `count + 1` places from `a` to `b` in even steps of the length that `point` measures.
pub(super) fn even(count: usize, mut point: impl FnMut(f32) -> Vec2) -> Vec<f32> {
    const FINE: usize = 160;
    let mut length = vec![0f32; FINE + 1];
    let mut last = point(0.);
    for i in 1..=FINE {
        let p = point(i as f32 / FINE as f32);
        length[i] = length[i - 1] + p.distance(last);
        last = p;
    }
    let total = length[FINE];
    let mut k = 0;
    (0..=count)
        .map(|i| {
            if i == 0 || total <= 0. {
                return i as f32 / count as f32;
            }
            if i == count {
                return 1.;
            }
            let want = total * i as f32 / count as f32;
            while k + 1 < FINE && length[k + 1] < want {
                k += 1;
            }
            let part = (want - length[k]) / (length[k + 1] - length[k]).max(1e-9);
            (k as f32 + part.clamp(0., 1.)) / FINE as f32
        })
        .collect()
}

/// A flat mesh. The first points are the border, in order.
pub(super) struct Flat {
    /// Places on the sheet.
    pub points: Vec<Vec2>,
    pub triangles: Vec<[u32; 3]>,
    /// The points of the border and of the lines, which come first.
    pub fixed: usize,
}

fn cross(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let (ax, ay) = (f64::from(a.x), f64::from(a.y));
    (f64::from(b.x) - ax) * (f64::from(c.y) - ay) - (f64::from(b.y) - ay) * (f64::from(c.x) - ax)
}

/// True when `p` lies inside the circle through a counterclockwise triangle.
fn in_circle(a: Vec2, b: Vec2, c: Vec2, p: Vec2) -> bool {
    let d = |q: Vec2| {
        let (x, y) = (
            f64::from(q.x) - f64::from(p.x),
            f64::from(q.y) - f64::from(p.y),
        );
        (x, y, x * x + y * y)
    };
    let ((ax, ay, a2), (bx, by, b2), (cx, cy, c2)) = (d(a), d(b), d(c));
    let det = ax * (by * c2 - cy * b2) - ay * (bx * c2 - cx * b2) + a2 * (bx * cy - cx * by);
    det > 1e-12
}

/// The Delaunay triangles of points in the plane, all counterclockwise (`x` to `y`).
fn delaunay(points: &[Vec2]) -> Vec<[u32; 3]> {
    const NONE: u32 = u32::MAX;
    let n = points.len();
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for p in points {
        min = min.min(*p);
        max = max.max(*p);
    }
    let middle = (min + max) * 0.5;
    let reach = (max - min).max_element().max(1e-3) * 20.;
    let mut all = points.to_vec();
    all.push(middle + Vec2::new(-reach, -reach));
    all.push(middle + Vec2::new(reach, -reach));
    all.push(middle + Vec2::new(0., reach));
    // Insert the points in rows of a coarse grid, back and forth: the next point is near.
    let step = ((max - min).max_element() / (n as f32).sqrt() * 3.).max(1e-6);
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.sort_by_key(|&i| {
        let q = (points[i as usize] - min) / step;
        let (row, col) = (q.y as i64, (q.x * 1024.) as i64);
        (row, if row % 2 == 0 { col } else { -col }, i)
    });
    // `near[t][k]` is the triangle across the side opposite to the corner `k`.
    let mut triangles = vec![[n as u32, n as u32 + 1, n as u32 + 2]];
    let mut near = vec![[NONE; 3]];
    let mut alive = vec![true];
    let mut last = 0usize;
    let mut bad: Vec<usize> = Vec::new();
    let mut mark = vec![0u32; 1];
    let mut turn = 0u32;
    for id in order {
        let p = all[id as usize];
        // Walk to the triangle that holds the point.
        let mut t = last;
        let mut steps = 0;
        'walk: loop {
            for k in 0..3 {
                let a = all[triangles[t][(k + 1) % 3] as usize];
                let b = all[triangles[t][(k + 2) % 3] as usize];
                if cross(a, b, p) < 0. && near[t][k] != NONE {
                    t = near[t][k] as usize;
                    steps += 1;
                    if steps > triangles.len() + 8 {
                        break 'walk;
                    }
                    continue 'walk;
                }
            }
            break;
        }
        // Collect the triangles whose circle holds the point.
        turn += 1;
        bad.clear();
        bad.push(t);
        mark[t] = turn;
        let mut i = 0;
        let mut border: Vec<(u32, u32, u32)> = Vec::new();
        while i < bad.len() {
            let t = bad[i];
            i += 1;
            for k in 0..3 {
                let other = near[t][k];
                let (a, b) = (triangles[t][(k + 1) % 3], triangles[t][(k + 2) % 3]);
                if other != NONE {
                    let o = other as usize;
                    if mark[o] == turn {
                        continue;
                    }
                    let [x, y, z] = triangles[o].map(|v| all[v as usize]);
                    if in_circle(x, y, z, p) {
                        mark[o] = turn;
                        bad.push(o);
                        continue;
                    }
                }
                border.push((a, b, other));
            }
        }
        // A triangle that joined later removes its side from the border.
        border.retain(|&(_, _, o)| o == NONE || mark[o as usize] != turn);
        for &t in &bad {
            alive[t] = false;
        }
        // Fan the point to the border.
        let first = triangles.len();
        for (j, &(a, b, other)) in border.iter().enumerate() {
            triangles.push([id, a, b]);
            near.push([other, NONE, NONE]);
            alive.push(true);
            mark.push(0);
            if other != NONE {
                let o = other as usize;
                for k in 0..3 {
                    if triangles[o][(k + 1) % 3] == b && triangles[o][(k + 2) % 3] == a {
                        near[o][k] = (first + j) as u32;
                    }
                }
            }
        }
        for j in 0..border.len() {
            let (a, b, _) = border[j];
            for (k, &(c, d, _)) in border.iter().enumerate() {
                if c == b {
                    near[first + j][1] = (first + k) as u32;
                }
                if d == a {
                    near[first + j][2] = (first + k) as u32;
                }
            }
        }
        last = first;
    }
    triangles
        .into_iter()
        .zip(alive)
        .filter(|(t, alive)| *alive && t.iter().all(|&v| (v as usize) < n))
        .map(|(t, _)| t)
        .collect()
}

fn inside(polygon: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    let mut b = polygon[polygon.len() - 1];
    for &a in polygon {
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
        b = a;
    }
    odd
}

/// Fill a border with points about `spacing` apart and connect them. `lines` are open rows of
/// places inside the panel that must appear as edges.
pub(super) fn fill(border: &[Vec2], lines: &[Vec<Vec2>], spacing: f32) -> Flat {
    let mut points = border.to_vec();
    let mut fixed: Vec<(Vec2, Vec2)> = (0..border.len())
        .map(|i| (border[i], border[(i + 1) % border.len()]))
        .collect();
    for line in lines {
        fixed.extend(line.windows(2).map(|w| (w[0], w[1])));
        // The ends of a line lie on the border and are in it already.
        for p in line {
            if points.iter().all(|q| q.distance_squared(*p) > 1e-6) {
                points.push(*p);
            }
        }
    }
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for p in border {
        min = min.min(*p);
        max = max.max(*p);
    }
    // Fixed edges by cell, to test the distance of a new point.
    let cell = spacing * 2.;
    let size = ((max - min) / cell).ceil() + Vec2::splat(1.);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); w * h];
    for (i, (a, b)) in fixed.iter().enumerate() {
        let low = ((a.min(*b) - Vec2::splat(spacing) - min) / cell).max(Vec2::ZERO);
        let high = (a.max(*b) + Vec2::splat(spacing) - min) / cell;
        for y in low.y as usize..=(high.y as usize).min(h - 1) {
            for x in low.x as usize..=(high.x as usize).min(w - 1) {
                cells[y * w + x].push(i as u32);
            }
        }
    }
    let first = points.len();
    let rise = spacing * 0.866;
    let count = ((max.y - min.y) / rise).ceil() as usize;
    let across = ((max.x - min.x) / spacing).ceil() as usize + 1;
    for row in 0..=count {
        let shift = if row % 2 == 0 { 0. } else { 0.5 };
        for col in 0..=across {
            let p = min + Vec2::new((col as f32 + shift) * spacing, (row as f32 + 0.37) * rise);
            if p.x >= max.x || p.y >= max.y || !inside(border, p) {
                continue;
            }
            let c = (p - min) / cell;
            let near = cells[(c.y as usize).min(h - 1) * w + (c.x as usize).min(w - 1)]
                .iter()
                .any(|&i| {
                    let (a, b) = fixed[i as usize];
                    let d = b - a;
                    let f = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
                    p.distance_squared(a + d * f) < (spacing * 0.62).powi(2)
                });
            if !near {
                points.push(p);
            }
        }
    }
    // Two rounds of smoothing even out the band beside the border.
    let mut triangles = Vec::new();
    for round in 0..3 {
        triangles = delaunay(&points);
        triangles.retain(|t| {
            let c = t.iter().map(|&i| points[i as usize]).sum::<Vec2>() / 3.;
            inside(border, c)
        });
        if round == 2 {
            break;
        }
        let mut sums = vec![(Vec2::ZERO, 0f32); points.len()];
        for t in &triangles {
            for k in 0..3 {
                let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                sums[a].0 += points[b];
                sums[a].1 += 1.;
                sums[b].0 += points[a];
                sums[b].1 += 1.;
            }
        }
        for i in first..points.len() {
            let (sum, count) = sums[i];
            if count > 0. {
                points[i] = points[i].lerp(sum / count, 0.8);
            }
        }
    }
    Flat {
        points,
        triangles,
        fixed: first,
    }
}

/// Finds the triangle of a flat mesh under a point.
pub(super) struct Finder {
    /// The place in the panel of each vertex, for a mesh of a panel.
    places: Vec<Vec2>,
    points: Vec<Vec2>,
    triangles: Vec<[u32; 3]>,
    min: Vec2,
    cell: f32,
    width: usize,
    cells: Vec<Vec<u32>>,
}

impl Finder {
    /// The mesh of a panel, from its sheet.
    pub fn new(rows: usize, cols: usize, mut at: impl FnMut(f32, f32) -> Vec2) -> Self {
        let (h, w) = ((rows.max(2) - 1) * 8, (cols.max(2) - 1) * 8);
        let mut places = Vec::new();
        let mut points = Vec::new();
        for r in 0..=h {
            for c in 0..=w {
                let (s, t) = (c as f32 / w as f32, r as f32 / h as f32);
                places.push(Vec2::new(s, t));
                points.push(at(s, t));
            }
        }
        let mut triangles = Vec::new();
        for r in 0..h {
            for c in 0..w {
                let i = (r * (w + 1) + c) as u32;
                let j = i + w as u32 + 1;
                triangles.extend([[i, i + 1, j], [i + 1, j + 1, j]]);
            }
        }
        Self {
            places,
            ..Self::over(&points, &triangles)
        }
    }

    pub fn over(points: &[Vec2], triangles: &[[u32; 3]]) -> Self {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for p in points {
            min = min.min(*p);
            max = max.max(*p);
        }
        let cell = ((max - min).max_element() / 60.).max(1e-3);
        let size = (max - min) / cell;
        let width = size.x as usize + 1;
        let mut cells = vec![Vec::new(); width * (size.y as usize + 1)];
        for (i, t) in triangles.iter().enumerate() {
            let [a, b, c] = t.map(|v| (points[v as usize] - min) / cell);
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            for y in low.y as usize..=high.y as usize {
                for x in low.x as usize..=high.x as usize {
                    cells[y * width + x].push(i as u32);
                }
            }
        }
        Self {
            places: Vec::new(),
            points: points.to_vec(),
            triangles: triangles.to_vec(),
            min,
            cell,
            width,
            cells,
        }
    }

    /// The nearest triangle, the weights of its corners there, and the distance to it.
    pub fn find(&self, p: Vec2) -> (usize, [f32; 3], f32) {
        let q = ((p - self.min) / self.cell).max(Vec2::ZERO);
        let height = self.cells.len() / self.width;
        let (x, y) = (
            (q.x as usize).min(self.width - 1) as isize,
            (q.y as usize).min(height - 1) as isize,
        );
        let mut best = (0, [1., 0., 0.], f32::INFINITY);
        for ring in 0..self.width.max(height) as isize {
            for dy in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs().max(dy.abs()) != ring {
                        continue;
                    }
                    let (cx, cy) = (x + dx, y + dy);
                    if cx < 0 || cy < 0 || cx >= self.width as isize || cy >= height as isize {
                        continue;
                    }
                    for &t in &self.cells[cy as usize * self.width + cx as usize] {
                        let [a, b, c] =
                            self.triangles[t as usize].map(|v| self.points[v as usize].extend(0.));
                        let (near, w) = super::field::closest(p.extend(0.), a, b, c);
                        let d = near.truncate().distance(p);
                        if d < best.2 {
                            best = (t as usize, w, d);
                        }
                    }
                }
            }
            if best.2 < ring as f32 * self.cell {
                break;
            }
        }
        best
    }

    /// The place in the panel, and how far outside of it the point is (0 inside).
    pub fn place(&self, p: Vec2) -> (Vec2, f32) {
        let (t, w, d) = self.find(p);
        let place = self.triangles[t]
            .iter()
            .zip(w)
            .map(|(&v, w)| self.places[v as usize] * w)
            .sum();
        (place, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(points: &[Vec2], triangles: &[[u32; 3]]) -> f64 {
        triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| points[i as usize]);
                cross(a, b, c) * 0.5
            })
            .sum()
    }

    #[test]
    fn a_cage_passes_through_its_nodes_and_continues_straight() {
        let nodes: Vec<Vec2> = (0..12)
            .map(|i| Vec2::new((i % 4) as f32 * 2., (i / 4) as f32 * 3.))
            .collect();
        let cage = Cage {
            rows: 3,
            cols: 4,
            nodes: &nodes,
            creases: [&[1], &[]],
        };
        assert!(cage.at(1. / 3., 0.5).distance(Vec2::new(2., 3.)) < 1e-5);
        assert!(cage.at(0.1, 0.9).distance(Vec2::new(0.6, 5.4)) < 1e-4);
        assert!(cage.at(1., 1.).distance(Vec2::new(6., 6.)) < 1e-5);
    }

    #[test]
    fn a_concave_panel_is_filled_with_even_triangles() {
        // A square of 200 mm with a round bite, like an armhole.
        let mut border = Vec::new();
        for i in 0..20 {
            border.push(Vec2::new(i as f32 * 10., 0.));
        }
        for i in 0..=16 {
            let a = std::f32::consts::PI * (i as f32 / 16. - 0.5);
            border.push(Vec2::new(200. - 60. * a.cos(), 100. + 100. * a.sin()));
        }
        for i in 0..20 {
            border.push(Vec2::new(200. - (i as f32 + 0.9) * 10., 200.));
        }
        for i in 1..20 {
            border.push(Vec2::new(0., 200. - i as f32 * 10.));
        }
        let line: Vec<Vec2> = (0..=10).map(|i| Vec2::new(i as f32 * 10., 60.)).collect();
        let flat = fill(&border, &[line], 10.);
        let polygon: f64 = (0..border.len())
            .map(|i| {
                let (a, b) = (border[i], border[(i + 1) % border.len()]);
                (f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)) * 0.5
            })
            .sum();
        assert!((area(&flat.points, &flat.triangles) - polygon).abs() < polygon * 1e-3);
        let edges: std::collections::BTreeSet<_> = flat
            .triangles
            .iter()
            .flat_map(|t| (0..3).map(|k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))))
            .collect();
        for i in 0..border.len() as u32 {
            let j = (i + 1) % border.len() as u32;
            assert!(edges.contains(&(i.min(j), i.max(j))), "border edge {i}");
        }
        let mut worst = 0f32;
        for (a, b) in edges {
            worst = worst.max(flat.points[a as usize].distance(flat.points[b as usize]));
        }
        assert!(worst < 21., "{worst}");
    }

    #[test]
    fn the_finder_inverts_the_sheet_of_a_panel() {
        let at = |s: f32, t: f32| Vec2::new((s - 0.5) * (100. + 200. * t), 300. * t);
        let finder = Finder::new(4, 3, at);
        for (s, t) in [(0.1, 0.2), (0.83, 0.71), (0.5, 1.0)] {
            let (place, outside) = finder.place(at(s, t));
            assert!(outside < 1e-3);
            assert!(place.distance(Vec2::new(s, t)) < 0.01, "{place}");
        }
        assert!(finder.place(Vec2::new(0., -20.)).1 > 19.);
    }
}

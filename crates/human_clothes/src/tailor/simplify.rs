//! Takes vertices out of a settled cloth where it is flat, and keeps them in the folds.
//!
//! A vertex moves onto one of its neighbors, so every vertex that stays keeps its place, its
//! binding and its texture coordinates. Vertices at a border or a seam stay.
use human_core::Vec3;

/// The sum of squared distances to planes.
#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn plane(n: Vec3, p: Vec3, weight: f64) -> Self {
        let (a, b, c) = (f64::from(n.x), f64::from(n.y), f64::from(n.z));
        let d = -(a * f64::from(p.x) + b * f64::from(p.y) + c * f64::from(p.z));
        Self(
            [
                a * a,
                a * b,
                a * c,
                a * d,
                b * b,
                b * c,
                b * d,
                c * c,
                c * d,
                d * d,
            ]
            .map(|v| v * weight),
        )
    }

    fn add(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(other.0) {
            *a += b;
        }
    }

    fn error(&self, p: Vec3) -> f64 {
        let (x, y, z) = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
        let q = &self.0;
        (q[0] * x * x
            + 2. * q[1] * x * y
            + 2. * q[2] * x * z
            + 2. * q[3] * x
            + q[4] * y * y
            + 2. * q[5] * y * z
            + 2. * q[6] * y
            + q[7] * z * z
            + 2. * q[8] * z
            + q[9])
            .max(0.)
    }
}

/// Reduce `triangles` to about `target` of them. `fixed` vertices stay. `error` is the
/// largest distance to the first surface, in the mean over the triangles around a vertex.
/// `longest` limits the edges, so that the cloth can still bend.
pub(super) fn simplify(
    points: &[Vec3],
    triangles: &mut Vec<[u32; 3]>,
    fixed: &[bool],
    target: usize,
    error: f32,
    longest: f32,
) {
    let n = points.len();
    let mut quadrics = vec![Quadric::default(); n];
    let mut areas = vec![0f64; n];
    for t in triangles.iter() {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let normal = (b - a).cross(c - a);
        let area = f64::from(normal.length()) * 0.5;
        let q = Quadric::plane(normal.normalize_or_zero(), a, area);
        for i in t {
            quadrics[*i as usize].add(&q);
            areas[*i as usize] += area;
        }
    }
    let limit = f64::from(error * error);
    for _ in 0..40 {
        if triangles.len() <= target {
            break;
        }
        let mut around: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (k, t) in triangles.iter().enumerate() {
            for i in t {
                around[*i as usize].push(k as u32);
            }
        }
        // The best neighbor for each vertex that can leave.
        let mut moves: Vec<(f64, u32, u32)> = Vec::new();
        for i in 0..n {
            if fixed[i] || around[i].is_empty() {
                continue;
            }
            let mut near: Vec<u32> = around[i]
                .iter()
                .flat_map(|&t| triangles[t as usize])
                .filter(|&j| j as usize != i)
                .collect();
            near.sort_unstable();
            near.dedup();
            let mut best: Option<(f64, u32)> = None;
            for &j in &near {
                let to = points[j as usize];
                let mut q = quadrics[i];
                q.add(&quadrics[j as usize]);
                let cost = q.error(to) / (areas[i] + areas[j as usize]).max(1e-12);
                if cost > limit || best.is_some_and(|(b, _)| cost >= b) {
                    continue;
                }
                // The triangles that stay must keep their side and their shape.
                let good = around[i].iter().all(|&t| {
                    let ids = triangles[t as usize];
                    if ids.contains(&j) {
                        return true;
                    }
                    let old = ids.map(|v| points[v as usize]);
                    let new = ids.map(|v| {
                        if v as usize == i {
                            to
                        } else {
                            points[v as usize]
                        }
                    });
                    let normal = |p: [Vec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]);
                    let (a, b) = (normal(old), normal(new));
                    let edges = [0, 1, 2].map(|k: usize| new[k].distance(new[(k + 1) % 3]));
                    let long = edges.into_iter().fold(0f32, f32::max);
                    long < longest
                        && a.normalize_or_zero().dot(b.normalize_or_zero()) > 0.8
                        && b.length() > long * long * 0.12
                });
                // Both vertices have exactly two common neighbors on a closed surface.
                let common = around[j as usize]
                    .iter()
                    .flat_map(|&t| triangles[t as usize])
                    .filter(|&v| v != j && v as usize != i && near.binary_search(&v).is_ok())
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                if good && common == 2 {
                    best = Some((cost, j));
                }
            }
            if let Some((cost, j)) = best {
                let length = f64::from(points[i].distance_squared(points[j as usize]));
                moves.push((cost + length * 1e-5, i as u32, j));
            }
        }
        if moves.is_empty() {
            break;
        }
        moves.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut busy = vec![false; n];
        let mut to: Vec<u32> = (0..n as u32).collect();
        let mut left = triangles.len();
        for (_, i, j) in moves {
            if left <= target {
                break;
            }
            let ring = around[i as usize]
                .iter()
                .chain(&around[j as usize])
                .flat_map(|&t| triangles[t as usize]);
            if ring.clone().any(|v| busy[v as usize]) {
                continue;
            }
            ring.for_each(|v| busy[v as usize] = true);
            to[i as usize] = j;
            let q = quadrics[i as usize];
            quadrics[j as usize].add(&q);
            areas[j as usize] += areas[i as usize];
            left -= 2;
        }
        for t in triangles.iter_mut() {
            *t = t.map(|i| to[i as usize]);
        }
        triangles.retain(|[a, b, c]| a != b && b != c && a != c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_sheet_loses_most_vertices_and_a_fold_keeps_its_height() {
        let n = 40usize;
        let id = |r: usize, c: usize| (r * (n + 1) + c) as u32;
        let mut points = Vec::new();
        let mut fixed = Vec::new();
        for r in 0..=n {
            for c in 0..=n {
                let x = c as f32 * 0.008;
                // One fold of 12 mm in a flat sheet.
                let z = 0.012 * (-((x - 0.16) / 0.016).powi(2)).exp();
                points.push(Vec3::new(x, r as f32 * 0.008, z));
                fixed.push(r == 0 || c == 0 || r == n || c == n);
            }
        }
        let mut triangles = Vec::new();
        for r in 0..n {
            for c in 0..n {
                triangles.push([id(r, c), id(r, c + 1), id(r + 1, c)]);
                triangles.push([id(r, c + 1), id(r + 1, c + 1), id(r + 1, c)]);
            }
        }
        let area = |t: &[[u32; 3]]| -> f32 {
            t.iter()
                .map(|t| {
                    let [a, b, c] = t.map(|i| points[i as usize]);
                    (b - a).cross(c - a).length() * 0.5
                })
                .sum()
        };
        let (before, first) = (triangles.len(), area(&triangles));
        simplify(&points, &mut triangles, &fixed, before / 3, 0.0004, 0.05);
        assert!(triangles.len() < before / 2, "{}", triangles.len());
        assert!((area(&triangles) / first - 1.).abs() < 0.01);
        let used: std::collections::BTreeSet<u32> = triangles.iter().flatten().copied().collect();
        let top = used
            .iter()
            .map(|i| points[*i as usize].z)
            .fold(0f32, f32::max);
        assert!(top > 0.0115, "{top}");
        for (i, fixed) in fixed.iter().enumerate() {
            assert!(!fixed || used.contains(&(i as u32)), "{i}");
        }
    }
}

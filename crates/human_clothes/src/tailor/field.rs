//! The distance to the body on a grid. The cloth collides with it, and the tailor lays a
//! panel on the body with its gradient.
use human_core::Vec3;

/// Exact distances reach this far from a surface. Farther cells take the distance of a
/// neighbor and one more step.
const BAND: f32 = 0.030;
const FAR: f32 = 1.0e3;

/// A signed distance in meters: negative inside the body.
#[derive(Clone)]
pub(super) struct Field {
    min: Vec3,
    cell: f32,
    size: [usize; 3],
    values: Vec<f32>,
}

/// A closed or open surface that the field measures.
pub(super) struct Solid<'a> {
    pub positions: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
}

/// The nearest point of a triangle and its barycentric weights.
pub(super) fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0. && d2 <= 0. {
        return (a, [1., 0., 0.]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0. && d4 <= d3 {
        return (b, [0., 1., 0.]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1. - v, v, 0.]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0. && d5 <= d6 {
        return (c, [0., 0., 1.]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1. - w, 0., w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 - d3 >= 0. && d5 - d6 >= 0. {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0., 1. - w, w]);
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-20 {
        return (a, [1., 0., 0.]);
    }
    let (v, w) = (vb / sum, vc / sum);
    (a + ab * v + ac * w, [1. - v - w, v, w])
}

/// Smooth normals of a triangle surface. A vertex without an area has the normal zero.
pub(super) fn normals(positions: &[Vec3], triangles: &[[u32; 3]]) -> Vec<Vec3> {
    let mut sums = vec![Vec3::ZERO; positions.len()];
    for t in triangles {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        let n = (b - a).cross(c - a);
        for i in t {
            sums[*i as usize] += n;
        }
    }
    sums.into_iter().map(Vec3::normalize_or_zero).collect()
}

impl Field {
    /// The union of closed surfaces, with this much room around them.
    pub fn new(solids: &[Solid<'_>], cell: f32, room: f32) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for solid in solids {
            for t in solid.triangles.iter().flatten() {
                min = min.min(solid.positions[*t as usize]);
                max = max.max(solid.positions[*t as usize]);
            }
        }
        min -= Vec3::splat(room);
        let size = ((max + Vec3::splat(room) - min) / cell).ceil();
        let size = [
            size.x as usize + 1,
            size.y as usize + 1,
            size.z as usize + 1,
        ];
        let mut field = Self {
            min,
            cell,
            size,
            values: Vec::new(),
        };
        for solid in solids {
            let mut distances = field.band(solid, true);
            field.spread(&mut distances);
            if field.values.is_empty() {
                field.values = distances;
            } else {
                for (v, d) in field.values.iter_mut().zip(distances) {
                    *v = v.min(d);
                }
            }
        }
        field
    }

    /// A field without a surface, with this much room around some points.
    pub fn empty(points: &[Vec3], cell: f32, room: f32) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for p in points {
            min = min.min(*p);
            max = max.max(*p);
        }
        min -= Vec3::splat(room);
        let size = ((max + Vec3::splat(room) - min) / cell).ceil();
        let size = size.to_array().map(|v| v as usize + 1);
        Self {
            min,
            cell,
            size,
            values: vec![FAR; size.iter().product()],
        }
    }

    /// Add an open sheet of cloth with a thickness: other cloth stays off both its sides.
    pub fn add_cloth(&mut self, cloth: &Solid<'_>, thickness: f32) {
        let distances = self.band(cloth, false);
        for (v, d) in self.values.iter_mut().zip(distances) {
            *v = v.min(d - thickness);
        }
    }

    /// Add a limb: a cone with round ends between two balls.
    pub fn add_limb(&mut self, a: (Vec3, f32), b: (Vec3, f32)) {
        let [nx, ny, nz] = self.size;
        let d = b.0 - a.0;
        let length = d.length_squared().max(1e-9);
        for y in 0..ny {
            for z in 0..nz {
                for x in 0..nx {
                    let p = self.min + Vec3::new(x as f32, y as f32, z as f32) * self.cell;
                    let f = ((p - a.0).dot(d) / length).clamp(0., 1.);
                    let distance = p.distance(a.0 + d * f) - (a.1 + (b.1 - a.1) * f);
                    let v = &mut self.values[(y * nz + z) * nx + x];
                    *v = v.min(distance);
                }
            }
        }
    }

    /// Exact distances near the surface, and `FAR` elsewhere. The slabs of the grid are
    /// independent, so the number of threads does not change a value.
    fn band(&self, solid: &Solid<'_>, signed: bool) -> Vec<f32> {
        let [nx, ny, nz] = self.size;
        let smooth = normals(solid.positions, solid.triangles);
        let mut values = vec![FAR; nx * ny * nz];
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let rows = ny.div_ceil(threads);
        let slab = nx * nz;
        std::thread::scope(|scope| {
            for (k, chunk) in values.chunks_mut(rows * slab).enumerate() {
                let smooth = &smooth;
                scope.spawn(move || {
                    let first = k * rows;
                    let count = chunk.len() / slab;
                    for t in solid.triangles {
                        let [a, b, c] = t.map(|i| solid.positions[i as usize]);
                        let low = (a.min(b).min(c) - Vec3::splat(BAND) - self.min) / self.cell;
                        let high = (a.max(b).max(c) + Vec3::splat(BAND) - self.min) / self.cell;
                        let y0 = (low.y.ceil().max(0.) as usize).max(first);
                        let y1 = (high.y.floor().max(0.) as usize).min(first + count - 1);
                        let x0 = low.x.ceil().max(0.) as usize;
                        let x1 = (high.x.floor().max(0.) as usize).min(nx - 1);
                        let z0 = low.z.ceil().max(0.) as usize;
                        let z1 = (high.z.floor().max(0.) as usize).min(nz - 1);
                        for y in y0..=y1.max(y0) {
                            if y > y1 {
                                break;
                            }
                            for z in z0..=z1 {
                                for x in x0..=x1 {
                                    let p = self.min
                                        + Vec3::new(x as f32, y as f32, z as f32) * self.cell;
                                    let (q, w) = closest(p, a, b, c);
                                    let d = p.distance(q);
                                    let v = &mut chunk[((y - first) * nz + z) * nx + x];
                                    // The first of two equal distances stays, whatever the
                                    // order of the slabs is.
                                    if d >= v.abs() || d > BAND {
                                        continue;
                                    }
                                    let inside = signed && {
                                        let n: Vec3 = t
                                            .iter()
                                            .zip(w)
                                            .map(|(i, w)| smooth[*i as usize] * w)
                                            .sum();
                                        (p - q).dot(n) < 0.
                                    };
                                    *v = if inside { -d } else { d };
                                }
                            }
                        }
                    }
                });
            }
        });
        values
    }

    /// Give the cells beyond the band the distance of their nearest known neighbor.
    fn spread(&self, values: &mut [f32]) {
        let [nx, ny, nz] = self.size;
        let index = |x: usize, y: usize, z: usize| (y * nz + z) * nx + x;
        let step = self.cell;
        for _ in 0..2 {
            for pass in 0..8 {
                let order = |n: usize, back: bool, i: usize| if back { n - 1 - i } else { i };
                let (bx, by, bz) = (pass & 1 != 0, pass & 2 != 0, pass & 4 != 0);
                for iy in 0..ny {
                    let y = order(ny, by, iy);
                    for iz in 0..nz {
                        let z = order(nz, bz, iz);
                        for ix in 0..nx {
                            let x = order(nx, bx, ix);
                            let i = index(x, y, z);
                            if values[i].abs() <= BAND {
                                continue;
                            }
                            let mut best = values[i];
                            let mut look = |j: usize| {
                                let v = values[j];
                                if v.abs() < FAR {
                                    let next = v + step.copysign(v);
                                    if next.abs() < best.abs() {
                                        best = next;
                                    }
                                }
                            };
                            if ix > 0 {
                                look(index(if bx { x + 1 } else { x - 1 }, y, z));
                            }
                            if iy > 0 {
                                look(index(x, if by { y + 1 } else { y - 1 }, z));
                            }
                            if iz > 0 {
                                look(index(x, y, if bz { z + 1 } else { z - 1 }));
                            }
                            values[i] = best;
                        }
                    }
                }
            }
        }
    }

    /// The distance and its gradient. Outside the grid the distance is large and flat.
    pub fn sample(&self, p: Vec3) -> (f32, Vec3) {
        let q = (p - self.min) / self.cell;
        let [nx, ny, nz] = self.size;
        if q.min_element() < 0.
            || q.x >= (nx - 1) as f32
            || q.y >= (ny - 1) as f32
            || q.z >= (nz - 1) as f32
        {
            return (FAR, Vec3::ZERO);
        }
        let base = q.floor();
        let f = q - base;
        let i = (base.y as usize * nz + base.z as usize) * nx + base.x as usize;
        let v = |x: usize, y: usize, z: usize| self.values[i + (y * nz + z) * nx + x];
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let (a00, a10) = (v(0, 0, 0), v(1, 0, 0));
        let (a01, a11) = (v(0, 0, 1), v(1, 0, 1));
        let (b00, b10) = (v(0, 1, 0), v(1, 1, 0));
        let (b01, b11) = (v(0, 1, 1), v(1, 1, 1));
        let (a0, a1) = (mix(a00, a10, f.x), mix(a01, a11, f.x));
        let (b0, b1) = (mix(b00, b10, f.x), mix(b01, b11, f.x));
        let (a, b) = (mix(a0, a1, f.z), mix(b0, b1, f.z));
        let value = mix(a, b, f.y);
        let dx = mix(
            mix(a10 - a00, a11 - a01, f.z),
            mix(b10 - b00, b11 - b01, f.z),
            f.y,
        );
        let gradient = Vec3::new(dx, b - a, mix(a1 - a0, b1 - b0, f.y));
        (value, gradient.normalize_or_zero())
    }

    /// Move a point along the gradient until it has this distance to the body.
    pub fn settle(&self, mut p: Vec3, distance: f32) -> Vec3 {
        for _ in 0..12 {
            let (d, n) = self.sample(p);
            if d >= FAR || n == Vec3::ZERO {
                break;
            }
            let step = distance - d;
            p += n * step.clamp(-0.03, 0.03);
            if step.abs() < 1e-4 {
                break;
            }
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of 0.2 m with outward triangles.
    fn cube() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions = (0..8)
            .map(|k| {
                let sign = |bit| if k & bit == 0 { -0.1 } else { 0.1 };
                Vec3::new(sign(1), sign(2), sign(4))
            })
            .collect();
        let quads: [[u32; 4]; 6] = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let triangles = quads
            .iter()
            .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
            .collect();
        (positions, triangles)
    }

    #[test]
    fn a_point_moves_to_its_distance_from_inside_and_outside() {
        let (positions, triangles) = cube();
        let solid = Solid {
            positions: &positions,
            triangles: &triangles,
        };
        let field = Field::new(&[solid], 0.01, 0.1);
        assert!(field.sample(Vec3::ZERO).0 < -0.08);
        assert!((field.sample(Vec3::new(0.12, 0.0, 0.0)).0 - 0.02).abs() < 1e-3);
        for start in [Vec3::new(0.05, 0.01, 0.0), Vec3::new(0.17, 0.02, 0.01)] {
            let p = field.settle(start, 0.012);
            assert!((p.x - 0.112).abs() < 1e-3, "{p}");
        }
        assert_eq!(field.sample(Vec3::splat(9.0)), (FAR, Vec3::ZERO));
    }

    #[test]
    fn cloth_keeps_other_cloth_off_both_sides() {
        let (positions, triangles) = cube();
        let solid = Solid {
            positions: &positions,
            triangles: &triangles,
        };
        let mut field = Field::new(&[solid], 0.01, 0.2);
        let sheet = [
            Vec3::new(0.18, -0.1, -0.1),
            Vec3::new(0.18, 0.1, -0.1),
            Vec3::new(0.18, 0.0, 0.1),
        ];
        let cloth = Solid {
            positions: &sheet,
            triangles: &[[0, 1, 2]],
        };
        field.add_cloth(&cloth, 0.004);
        for x in [0.17, 0.19] {
            let (d, n) = field.sample(Vec3::new(x, 0.0, 0.0));
            assert!((d - 0.006).abs() < 1e-3, "{d}");
            assert_eq!(n.x.signum(), (x - 0.18f32).signum());
        }
    }
}

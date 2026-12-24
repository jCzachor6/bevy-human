//! The distance to the body on a grid. The cloth collides with it, and the tailor lays a
//! panel on the body with its gradient.
use human_core::Vec3;

/// Exact distances reach this far from a surface. Farther cells take theirs from their neighbors.
const BAND: f32 = 0.030;
const FAR: f32 = 1.0e3;

/// Beside the open edge of a sheet nothing is behind it: there the way to the sheet leans against
/// its normal by less than this.
const EDGE: f32 = 0.35;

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

/// The distance of a cell whose neighbors on the three axes have these distances, when the
/// distance grows by `step` from cell to cell.
fn beyond(mut near: [f32; 3], step: f32) -> f32 {
    near.sort_by(f32::total_cmp);
    let [a, b, c] = near;
    let one = a + step;
    if one <= b {
        return one;
    }
    let two = (a + b + (2. * step * step - (a - b).powi(2)).max(0.).sqrt()) / 2.;
    if two <= c {
        return two;
    }
    let sum = a + b + c;
    let rest = sum * sum - 3. * (a * a + b * b + c * c - step * step);
    (sum + rest.max(0.).sqrt()) / 3.
}

impl Field {
    /// The union of closed surfaces, with this much room around them on each axis.
    pub fn new(solids: &[Solid<'_>], cell: f32, room: Vec3) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for solid in solids {
            for t in solid.triangles.iter().flatten() {
                min = min.min(solid.positions[*t as usize]);
                max = max.max(solid.positions[*t as usize]);
            }
        }
        min -= room;
        let size = ((max + room - min) / cell).ceil();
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
            let mut distances = field.band(solid, Some(0.));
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
        self.add(cloth, thickness, None);
    }

    /// Add a garment that other cloth lies over. What is behind the sheet counts as inside, so
    /// cloth that starts between two of its folds comes out in front of them.
    pub fn add_layer(&mut self, cloth: &Solid<'_>, thickness: f32) {
        self.add(cloth, thickness, Some(EDGE));
    }

    fn add(&mut self, cloth: &Solid<'_>, thickness: f32, inside: Option<f32>) {
        let distances = self.band(cloth, inside);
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

    /// Exact distances near the surface, and `FAR` elsewhere. They are negative behind it, when
    /// the way there leans against its normal by more than `inside`. The slabs of the grid are
    /// independent, so the number of threads does not change a value.
    fn band(&self, solid: &Solid<'_>, inside: Option<f32>) -> Vec<f32> {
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
                                    let behind = inside.is_some_and(|least| {
                                        let n: Vec3 = t
                                            .iter()
                                            .zip(w)
                                            .map(|(i, w)| smooth[*i as usize] * w)
                                            .sum();
                                        (p - q).dot(n) < -least * d
                                    });
                                    *v = if behind { -d } else { d };
                                }
                            }
                        }
                    }
                });
            }
        });
        values
    }

    /// Carry the distance on to the cells beyond the band. The slope of a distance is one
    /// everywhere, so three neighbors give the distance of a cell. Eight sweeps in different
    /// orders reach each cell from the side of its nearest surface.
    fn spread(&self, values: &mut [f32]) {
        let [nx, ny, nz] = self.size;
        let step = self.cell;
        for pass in 0..8 {
            let order = |n: usize, back: bool, i: usize| if back { n - 1 - i } else { i };
            for iy in 0..ny {
                let y = order(ny, pass & 2 != 0, iy);
                for iz in 0..nz {
                    let z = order(nz, pass & 4 != 0, iz);
                    for ix in 0..nx {
                        let x = order(nx, pass & 1 != 0, ix);
                        let i = (y * nz + z) * nx + x;
                        if values[i].abs() <= BAND {
                            continue;
                        }
                        // The nearer neighbor on each axis.
                        let near = |at: usize, n: usize, stride: usize| {
                            let low = if at > 0 { values[i - stride] } else { FAR };
                            let high = if at + 1 < n { values[i + stride] } else { FAR };
                            if low.abs() <= high.abs() { low } else { high }
                        };
                        let sides = [near(x, nx, 1), near(z, nz, nx), near(y, ny, nx * nz)];
                        let first = sides
                            .into_iter()
                            .fold(FAR, |a, b| if b.abs() < a.abs() { b } else { a });
                        let next = beyond(sides.map(f32::abs), step);
                        if next < values[i].abs() {
                            values[i] = next.copysign(first);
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
        let field = Field::new(&[solid], 0.01, Vec3::splat(0.1));
        assert!(field.sample(Vec3::ZERO).0 < -0.08);
        assert!((field.sample(Vec3::new(0.12, 0.0, 0.0)).0 - 0.02).abs() < 1e-3);
        for start in [Vec3::new(0.05, 0.01, 0.0), Vec3::new(0.17, 0.02, 0.01)] {
            let p = field.settle(start, 0.012);
            assert!((p.x - 0.112).abs() < 1e-3, "{p}");
        }
        assert_eq!(field.sample(Vec3::splat(9.0)), (FAR, Vec3::ZERO));
    }

    #[test]
    fn a_far_point_knows_its_distance_and_the_way_to_the_surface() {
        let (positions, triangles) = cube();
        let solid = Solid {
            positions: &positions,
            triangles: &triangles,
        };
        let field = Field::new(&[solid], 0.01, Vec3::splat(0.1));
        // Beside an edge of the box, far beyond the exact band.
        let (distance, away) = field.sample(Vec3::new(0.16, 0.16, 0.003));
        assert!((distance - 0.06 * 2f32.sqrt()).abs() < 6e-3, "{distance}");
        assert!(away.dot(Vec3::new(1., 1., 0.).normalize()) > 0.99, "{away}");
    }

    #[test]
    fn what_is_behind_a_layer_comes_out_in_front_of_it() {
        let (positions, triangles) = cube();
        let solid = Solid {
            positions: &positions,
            triangles: &triangles,
        };
        let mut field = Field::new(&[solid], 0.01, Vec3::splat(0.1));
        // A sheet in front of the box that looks along X. It ends at a height of 0.05 m.
        let sheet = [(-0.1, -0.1), (0.05, -0.1), (0.05, 0.1), (-0.1, 0.1)];
        let sheet = sheet.map(|(y, z)| Vec3::new(0.14, y, z));
        let layer = Solid {
            positions: &sheet,
            triangles: &[[0, 1, 2], [0, 2, 3]],
        };
        field.add_layer(&layer, 0.004);
        let p = field.settle(Vec3::new(0.125, -0.02, 0.), 0.006);
        assert!((p.x - 0.15).abs() < 1e-3, "{p}");
        // Above the edge the way to the box is open.
        assert!(field.sample(Vec3::new(0.14, 0.075, 0.)).0 > 0.015);
    }

    #[test]
    fn cloth_keeps_other_cloth_off_both_sides() {
        let (positions, triangles) = cube();
        let solid = Solid {
            positions: &positions,
            triangles: &triangles,
        };
        let mut field = Field::new(&[solid], 0.01, Vec3::splat(0.2));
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

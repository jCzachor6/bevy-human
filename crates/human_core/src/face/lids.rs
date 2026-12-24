//! The lids of one eye as the body draws them.
//!
//! The drawn skin is a smooth surface through the logical vertices (see [`crate::refine`]).
//! Between two rings of a lid it lies above the polygons, so a line that follows the polygons
//! would be under the skin. Around an eye the polygons are a regular grid of rings. There the
//! smooth surface is a bicubic B-spline, and this module gives any place of it.
use crate::{Vec3, refine::SETTLE};

/// The rings of a lid at its free margin and at the roots of the lashes. The rings before them go
/// into the socket: where the lid meets the eye follows from its shape.
pub(super) const SHELF: f32 = 2.0;
pub(super) const ROOTS: f32 = 3.0;

/// The weights of the four control points around a place between the second and the third.
fn values(t: f32) -> [f32; 4] {
    let s = 1.0 - t;
    [
        s * s * s,
        4.0 - 3.0 * t * t * (1.0 + s),
        4.0 - 3.0 * s * s * (1.0 + t),
        t * t * t,
    ]
    .map(|w| w / 6.0)
}

/// The slopes of [`values`].
fn slopes(t: f32) -> [f32; 4] {
    let s = 1.0 - t;
    [-s * s, t * (3.0 * t - 4.0), s * (4.0 - 3.0 * s), t * t].map(|w| 0.5 * w)
}

/// The smooth skin around one eye, in a frame at the center of its ball.
pub(super) struct Skin {
    center: Vec3,
    /// The control points of each ring.
    control: Vec<Vec<Vec3>>,
    /// 1 or -1: which way around the ring the front of the skin looks out of the face.
    front: f32,
}

impl Skin {
    pub fn new(rings: &[Vec<usize>], positions: &[Vec3], center: Vec3) -> Self {
        let own: Vec<Vec<Vec3>> = rings
            .iter()
            .map(|ring| ring.iter().map(|i| positions[*i] - center).collect())
            .collect();
        let mut skin = Self {
            center,
            control: own.clone(),
            front: 1.0,
        };
        // The same steps as for the drawn body.
        for _ in 0..SETTLE {
            let reached: Vec<Vec<Vec3>> = own
                .iter()
                .enumerate()
                .map(|(r, ring)| {
                    (0..ring.len())
                        .map(|c| skin.sum((r as f32, values), (c as f32, values)))
                        .collect()
                })
                .collect();
            for ((control, own), reached) in skin.control.iter_mut().zip(&own).zip(reached) {
                for ((point, own), reached) in control.iter_mut().zip(own).zip(reached) {
                    *point += *own - reached;
                }
            }
        }
        // The skin past the lids looks away from the ball.
        let (point, normal) = skin.at(rings.len() as f32 - 2.0, 0.0);
        skin.front = (point - center).dot(normal).signum();
        skin
    }

    /// The number of places in a ring.
    pub fn around(&self) -> usize {
        self.control[0].len()
    }

    /// A control point. A ring is closed, and past the first and the last ring the skin goes
    /// straight on.
    fn point(&self, ring: isize, place: isize) -> Vec3 {
        let last = self.control.len() as isize - 1;
        let at = |ring: isize| {
            let ring = &self.control[ring as usize];
            ring[place.rem_euclid(ring.len() as isize) as usize]
        };
        match ring {
            r if r < 0 => 2.0 * at(0) - at(1),
            r if r > last => 2.0 * at(last) - at(last - 1),
            r => at(r),
        }
    }

    fn sum(
        &self,
        (ring, across): (f32, fn(f32) -> [f32; 4]),
        (place, along): (f32, fn(f32) -> [f32; 4]),
    ) -> Vec3 {
        let (r, p) = (ring.floor(), place.floor());
        let along = along(place - p);
        across(ring - r)
            .into_iter()
            .enumerate()
            .map(|(i, a)| {
                let row =
                    |j: usize| self.point(r as isize + i as isize - 1, p as isize + j as isize - 1);
                a * (0..4).map(|j| row(j) * along[j]).sum::<Vec3>()
            })
            .sum()
    }

    /// A place of the skin and its normal, by its ring and its place in the ring.
    pub fn at(&self, ring: f32, place: f32) -> (Vec3, Vec3) {
        let point = self.sum((ring, values), (place, values));
        let across = self.sum((ring, slopes), (place, values));
        let along = self.sum((ring, values), (place, slopes));
        let normal = across.cross(along).normalize_or(Vec3::Z) * self.front;
        (self.center + point, normal)
    }
}

/// One lid. Its columns run from the nose to the temple.
pub(super) struct Lid<'a> {
    skin: &'a Skin,
    /// The logical vertices of the roots of the lashes, one for each column.
    roots: Vec<usize>,
    /// The place of the first column in the rings, and the step to the next one.
    first: f32,
    step: f32,
    /// The share of the length of the lash line at each column.
    shares: Vec<f32>,
}

/// A place between two columns of a lid.
#[derive(Clone, Copy)]
pub(super) struct Place {
    column: usize,
    t: f32,
}

impl<'a> Lid<'a> {
    pub fn new(skin: &'a Skin, rings: &[Vec<usize>], columns: &[usize]) -> Self {
        let mut shares = vec![0.0];
        let root = |column: usize| skin.at(ROOTS, column as f32).0;
        for pair in columns.windows(2) {
            shares.push(shares[shares.len() - 1] + root(pair[0]).distance(root(pair[1])));
        }
        let length = shares[shares.len() - 1].max(1e-9);
        shares.iter_mut().for_each(|s| *s /= length);
        let up = columns[1] == (columns[0] + 1) % skin.around();
        Self {
            skin,
            roots: columns.iter().map(|c| rings[ROOTS as usize][*c]).collect(),
            first: columns[0] as f32,
            step: if up { 1.0 } else { -1.0 },
            shares,
        }
    }

    pub fn at(&self, u: f32) -> Place {
        let last = self.shares.len() - 1;
        let column = self.shares.partition_point(|s| *s < u).clamp(1, last) - 1;
        let [a, b] = [self.shares[column], self.shares[column + 1]];
        Place {
            column,
            t: ((u - a) / (b - a).max(1e-9)).clamp(0.0, 1.0),
        }
    }

    /// The logical vertices of the roots at both sides of a place, and their shares.
    pub fn roots(&self, place: Place) -> ([usize; 2], [f32; 2]) {
        let ids = [place.column, place.column + 1].map(|c| self.roots[c]);
        (ids, [1.0 - place.t, place.t])
    }

    /// The drawn skin at a place of a ring, and its normal.
    pub fn skin(&self, ring: f32, place: Place) -> (Vec3, Vec3) {
        let along = place.column as f32 + place.t;
        self.skin.at(ring, self.first + self.step * along)
    }

    pub fn point(&self, ring: f32, place: Place) -> Vec3 {
        self.skin(ring, place).0
    }

    /// The ring at a distance from the roots of the lashes over the skin, away from the eye. Lids
    /// without a crease have their rings much closer together than others.
    pub fn above(&self, place: Place, distance: f32) -> f32 {
        const STEP: f32 = 0.125;
        let (mut ring, mut left) = (ROOTS, distance);
        let mut last = self.point(ring, place);
        for _ in 0..40 {
            let next = self.point(ring + STEP, place);
            let length = next.distance(last);
            if length >= left {
                return ring + STEP * left / length.max(1e-9);
            }
            (ring, left, last) = (ring + STEP, left - length, next);
        }
        ring
    }

    /// Where the lid meets a ball: the first place inside of the margin that lies on it, and 1. A
    /// lid that keeps off the ball gives its nearest place, and how near that is, from 1 to 0.
    pub fn contact(&self, place: Place, center: Vec3, radius: f32) -> (Vec3, f32) {
        /// Deeper than the ring 0.8 the skin turns back into the socket, also below the mounds of
        /// skin at both corners, where the lid itself keeps off the ball.
        const STEPS: usize = 10;
        const STEP: f32 = 0.12;
        /// The film of tears lies on the ball, in its radii.
        const FILM: f32 = 1.015;
        let height = |p: Vec3| p.distance(center) / radius;
        let mut last = self.point(SHELF, place);
        let mut nearest = last;
        for i in 1..=STEPS {
            let next = self.point(SHELF - i as f32 * STEP, place);
            let [outer, inner] = [last, next].map(height);
            if inner <= FILM {
                let t = (outer - FILM) / (outer - inner).max(1e-6);
                return (last.lerp(next, t.clamp(0.0, 1.0)), 1.0);
            }
            if inner < height(nearest) {
                nearest = next;
            }
            last = next;
        }
        let off = (height(nearest) - FILM) / 0.02;
        (nearest, (1.0 - off).clamp(0.0, 1.0))
    }

    /// The direction to the temple along the margin.
    pub fn along(&self, u: f32) -> Vec3 {
        let [a, b] = [u - 0.05, u + 0.05].map(|u| self.point(SHELF, self.at(u.clamp(0.0, 1.0))));
        (b - a).normalize_or(Vec3::X)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AssetId, ContentDigest, Vec2,
        geometry::{BaseModel, Corner, Polygon},
        refine::Subdivision,
    };

    /// Rings of twelve places around a hole in a bumpy ball.
    fn rings() -> (Vec<Vec<usize>>, Vec<Vec3>) {
        const PLACES: usize = 12;
        let rings: Vec<Vec<usize>> = (0..11)
            .map(|r| (0..PLACES).map(|c| r * PLACES + c).collect())
            .collect();
        let positions = (0..11 * PLACES)
            .map(|i| {
                let (r, c) = ((i / PLACES) as f32, (i % PLACES) as f32);
                let turn = c / PLACES as f32 * std::f32::consts::TAU;
                let angle = 0.35 + 0.07 * r;
                let height = 1.0 + 0.04 * (1.7 * r).sin() + 0.02 * (2.0 * turn).cos();
                let ray = Vec3::new(
                    turn.cos() * angle.sin(),
                    turn.sin() * angle.sin(),
                    angle.cos(),
                );
                Vec3::new(0.03, 1.5, 0.1) + ray * (0.013 * height)
            })
            .collect();
        (rings, positions)
    }

    /// The lashes stand on the surface that the body draws, and not on its polygons.
    #[test]
    fn the_skin_of_the_lids_is_the_drawn_surface() {
        let (rings, positions) = rings();
        let places = rings[0].len();
        let polygons = (0..rings.len() - 1)
            .flat_map(|r| (0..places).map(move |c| (r, c)))
            .map(|(r, c)| {
                let next = (c + 1) % places;
                let corners = [
                    rings[r][c],
                    rings[r + 1][c],
                    rings[r + 1][next],
                    rings[r][next],
                ];
                Polygon {
                    corners: corners
                        .map(|vertex| Corner {
                            logical_vertex: vertex as u32,
                            uv: 0,
                        })
                        .to_vec(),
                    group: "body".into(),
                }
            })
            .collect();
        let model = BaseModel {
            id: AssetId::new("test.pack/models/rings").unwrap(),
            digest: ContentDigest([0; 32]),
            logical_positions: positions.clone(),
            uvs: vec![Vec2::ZERO],
            polygons,
            groups: Default::default(),
            visible_body_vertices: Vec::new(),
        };
        let refined = Subdivision::new(&model, &[]).level(1).unwrap().unwrap();
        let drawn = refined.surface(&positions).unwrap();
        let center = Vec3::new(0.03, 1.5, 0.1);
        let skin = Skin::new(&rings, &positions, center);
        // The refined mesh has a vertex at each half of a ring and of a place.
        let mut off: f32 = 0.0;
        let mut bulge: f32 = 0.0;
        for r in 4..14 {
            for c in 0..2 * places {
                let (ring, place) = (r as f32 * 0.5, c as f32 * 0.5);
                let (point, normal) = skin.at(ring, place);
                let near = (0..drawn.positions.len())
                    .min_by(|a, b| {
                        let far = |i: &usize| drawn.positions[*i].distance(point);
                        far(a).total_cmp(&far(b))
                    })
                    .unwrap();
                off = off.max(drawn.positions[near].distance(point));
                assert!(normal.dot(drawn.normals[near]) > 0.999, "{ring} {place}");
                assert!(normal.dot(point - center) > 0.0);
                let flat = |place: usize| {
                    let [a, b] = [ring.floor(), ring.ceil()].map(|r| rings[r as usize][place]);
                    positions[a].midpoint(positions[b])
                };
                if r % 2 == 1 && c % 2 == 0 {
                    bulge = bulge.max(flat(c / 2).distance(point));
                }
            }
        }
        assert!(off < 2e-6, "{off}");
        assert!(bulge > 1e-5, "the polygons lie elsewhere: {bulge}");

        // A distance over the skin of a lid is a length in meters.
        let columns: Vec<usize> = (2..8).collect();
        let lid = Lid::new(&skin, &rings, &columns);
        let place = lid.at(0.4);
        let up = lid.point(lid.above(place, 1e-3), place);
        assert!((up.distance(lid.point(ROOTS, place)) - 1e-3).abs() < 2e-5);
        // Both ways around a ring give the same skin.
        let back: Vec<usize> = columns.iter().rev().copied().collect();
        let other = Lid::new(&skin, &rings, &back);
        let [a, b] = [lid.point(ROOTS, place), other.point(ROOTS, other.at(0.6))];
        assert!(a.distance(b) < 2e-5);
    }
}

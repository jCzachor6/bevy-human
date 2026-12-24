//! Rest clearance against the unmasked body or fitted proxy. Three small depth buffers
//! give the clearance around the skull, and in front of and behind the neck, the shoulders
//! and the chest. All use the fitted head width as the unit.
use crate::{ScalpLandmarks, chart::barycentric, error};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3, geometry::RenderGeometry, hair::ScalpChart};

/// The height below which the map of the head says nothing, in head widths from its center.
pub(crate) const SKULL_LOW: f32 = -0.75;
/// How far the clearance can lift a root off the skin, in meters, and how much more for each
/// meter from there.
const LEAST: f32 = 0.0012;
const RISE: f32 = 0.8;

struct Depth {
    data: Vec<f32>,
    side: usize,
    origin: Vec2,
    scale: f32,
}

impl Depth {
    fn new(origin: Vec2, extent: f32, side: usize) -> Self {
        Self {
            data: vec![0.0; side * side],
            side,
            origin,
            scale: (side - 1) as f32 / extent,
        }
    }
    fn rasterize(&mut self, xy: [Vec2; 3], depths: [f32; 3]) {
        let p = xy.map(|v| (v - self.origin) * self.scale);
        let lo = p[0].min(p[1]).min(p[2]).ceil().max(Vec2::ZERO);
        let hi = p[0]
            .max(p[1])
            .max(p[2])
            .floor()
            .min(Vec2::splat((self.side - 1) as f32));
        if lo.x > hi.x || lo.y > hi.y {
            return;
        }
        for y in lo.y as usize..=hi.y as usize {
            for x in lo.x as usize..=hi.x as usize {
                if let Some([a, b, c]) = barycentric(p, Vec2::new(x as f32, y as f32)) {
                    let d = a * depths[0] + b * depths[1] + c * depths[2];
                    let value = &mut self.data[y * self.side + x];
                    *value = value.max(d);
                }
            }
        }
    }
    /// Round the facets of a coarse body. The result is a smooth surface just above it: hair
    /// that lies on a facet would show the edges of the triangles.
    fn round(&mut self) {
        let side = self.side;
        let blurred = |map: &[f32]| {
            let pass = |map: &[f32], step: usize| {
                let at = |i: usize| map[i];
                (0..map.len())
                    .map(|i| {
                        // Empty cells and the border keep their value and give none.
                        let near = [i.checked_sub(step), Some(i), Some(i + step)];
                        let near = near.map(|j| j.filter(|&j| j < map.len()).map_or(0.0, at));
                        if near.contains(&0.0) {
                            return at(i);
                        }
                        0.25 * near[0] + 0.5 * near[1] + 0.25 * near[2]
                    })
                    .collect::<Vec<_>>()
            };
            let mut map = map.to_vec();
            for _ in 0..3 {
                map = pass(&pass(&map, 1), side);
            }
            map
        };
        let smooth = blurred(&self.data);
        // How far the body stands out of the smooth surface around each cell.
        let over = self.data.iter().zip(&smooth).map(|(d, s)| (d - s).max(0.0));
        let over = over.collect::<Vec<_>>();
        let most = (0..over.len()).map(|i| {
            let (x, y) = (i % side, i / side);
            let mut most = 0.0f32;
            for row in y.saturating_sub(2)..=(y + 2).min(side - 1) {
                for column in x.saturating_sub(2)..=(x + 2).min(side - 1) {
                    most = most.max(over[row * side + column]);
                }
            }
            // An empty cell must not stop the blur.
            most.max(1e-9)
        });
        let most = blurred(&most.collect::<Vec<_>>());
        for ((d, s), o) in self.data.iter_mut().zip(smooth).zip(most) {
            if *d > 0.0 {
                *d = d.max(s + o);
            }
        }
    }

    fn sample(&self, uv: Vec2) -> f32 {
        let p = (uv - self.origin) * self.scale;
        if p.min_element() < 0.0 || p.max_element() >= (self.side - 1) as f32 {
            return 0.0;
        }
        let i = p.y as usize * self.side + p.x as usize;
        let f = p.fract();
        let row = |j| self.data[j] * (1. - f.x) + self.data[j + 1] * f.x;
        row(i) * (1. - f.y) + row(i + self.side) * f.y
    }
}

/// The side of the body on which a lock hangs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Front,
    Back,
}

impl Side {
    /// The depth of a position on this side: how far it lies out of the body.
    fn out(self, z: f32) -> f32 {
        match self {
            Self::Front => z,
            Self::Back => -z,
        }
    }
}

pub(crate) struct Contact {
    skull: Depth,
    front: Depth,
    back: Depth,
    pub center: Vec3,
    pub width: f32,
}

impl Contact {
    pub fn new(head: ScalpLandmarks, skin: &RenderGeometry) -> HumanResult<Self> {
        let mut skull = Depth::new(Vec2::splat(-2.8), 5.6, 192);
        let body = || Depth::new(Vec2::new(-2.1, -3.4), 4.2, 224);
        let (mut front, mut back) = (body(), body());
        let center = head.center();
        let width = head.head_width();
        if skin.indices.is_empty()
            || !skin.indices.len().is_multiple_of(3)
            || skin
                .indices
                .iter()
                .any(|&i| i as usize >= skin.positions.len())
            || !skin.positions.iter().all(|p| p.is_finite())
        {
            return Err(error(
                ErrorCode::HumanGeometry,
                "invalid body triangles for hair contact",
            ));
        }
        for tri in skin.indices.as_chunks::<3>().0 {
            let p = tri.map(|i| (skin.positions[i as usize] - center) / width);
            if p.iter().all(|v| v.y < -3.4 || v.x.abs() > 2.1) {
                continue;
            }
            let xy = p.map(|v| Vec2::new(v.x, v.y));
            front.rasterize(xy, p.map(|v| Side::Front.out(v.z)));
            back.rasterize(xy, p.map(|v| Side::Back.out(v.z)));
            if p.iter().all(|v| v.y > -0.78 && v.length() < 1.12) {
                let uv = p.map(ScalpChart::disk);
                // No triangle across the south pole of the projected disk.
                if uv.iter().all(|v| v.distance(uv[0]) < 0.92) {
                    skull.rasterize(uv, p.map(Vec3::length));
                }
            }
        }
        skull.round();
        Ok(Self {
            skull,
            front,
            back,
            center,
            width,
        })
    }

    /// The height of a point above the head, in meters. `None` below the head.
    #[cfg(feature = "motion")]
    pub fn height(&self, point: Vec3) -> Option<f32> {
        let v = (point - self.center) / self.width;
        let radius = self.skull.sample(ScalpChart::disk(v));
        (v.y >= SKULL_LOW && radius > 0.0).then(|| (v.length() - radius) * self.width)
    }

    /// The least height above the head of a point and of the places `beside` it, as far from the
    /// center of the head as the point is. A place below the head has the height 0.
    #[cfg(feature = "motion")]
    pub fn least(&self, point: Vec3, beside: f32) -> f32 {
        let out = (point - self.center).normalize_or(Vec3::Y);
        let (a, b) = out.any_orthonormal_pair();
        let around = [a, -a, b, -b].into_iter();
        let around = around.filter_map(|way| self.height(point + way * beside));
        around.fold(self.height(point).unwrap_or(0.0), f32::min)
    }

    /// The map of the head: its values row after row, the values in a row, the coordinate
    /// of the first one and the values per unit.
    #[cfg(feature = "motion")]
    pub fn skull(&self) -> (&[f32], usize, f32, f32) {
        let map = &self.skull;
        (&map.data, map.side, map.origin.x, map.scale)
    }

    pub fn scalp(&self, point: Vec3, gap: f32) -> Vec3 {
        let v = (point - self.center) / self.width;
        if v.y < SKULL_LOW {
            return point;
        }
        let radius = self.skull.sample(ScalpChart::disk(v));
        self.center + v.normalize_or_zero() * (v.length().max(radius + gap) * self.width)
    }

    /// Keep the hair of a root above the head. Beside an ear the map has the surface of the ear.
    /// So the root stays on the skin, and the hair rises over the ear from there.
    pub fn over(&self, point: Vec3, gap: f32, root: Vec3) -> Vec3 {
        let push = self.scalp(point, gap) - point;
        point + push.clamp_length_max(LEAST + RISE * point.distance(root))
    }

    /// The side of the body on which a lock with this tip hangs. `None` for hair that ends
    /// above the shoulders.
    pub fn side(&self, tip: Vec3) -> Option<Side> {
        let p = (tip - self.center) / self.width;
        (p.y < -0.62).then_some(if p.z < 0.0 { Side::Back } else { Side::Front })
    }

    /// Keep a lock behind the neck or in front of it as it crosses the shoulder line.
    /// Average clearance just below the point to lead the slope of the shoulder.
    pub fn drape(&self, point: Vec3, side: Side) -> Vec3 {
        // Keep neighboring locks at different depths. A hard clamp to the same plane
        // produces coincident cards.
        self.clear(point, side, |clearance, out| {
            let d = out - clearance;
            clearance + 0.5 * (d + (d * d + 0.018).sqrt()) + 0.12 * out.max(0.)
        })
    }

    /// Push a point of a lock out of the body where it lies too deep, and leave every other one.
    /// Unlike [`drape`](Self::drape), it can run on a draped point again.
    pub fn outside(&self, point: Vec3, side: Side) -> Vec3 {
        self.clear(point, side, f32::max)
    }

    /// Move a point along the depth of its side. `place` gives its new depth from the least one
    /// and its own.
    fn clear(&self, point: Vec3, side: Side, place: impl Fn(f32, f32) -> f32) -> Vec3 {
        let p = (point - self.center) / self.width;
        if p.y > -0.27 {
            return point;
        }
        // Leave room for a collar behind the neck. The front of a garment lies closer.
        let (map, gap) = match side {
            Side::Front => (&self.front, 0.12),
            Side::Back => (&self.back, 0.19),
        };
        let mut depth = 0.0f32;
        for i in 0..8 {
            let lead = i as f32 * 0.075;
            depth = depth.max(map.sample(Vec2::new(p.x, p.y - lead)) - lead * 0.54);
        }
        let mut result = point;
        if depth > 0.0 {
            let t = ((-p.y - 0.27) / 0.81).clamp(0., 1.);
            let out = side.out(p.z);
            let target = place(depth + gap, out);
            result.z += side.out((target - out) * t * t * (3. - 2. * t)) * self.width;
        }
        result
    }

    /// How far a bundle of the given radius must move back at this point of its axis to
    /// clear the head, the neck and the shoulders, in meters.
    pub fn behind(&self, point: Vec3, radius: f32) -> f32 {
        let p = (point - self.center) / self.width;
        let radius = radius / self.width;
        let depth = [-0.7, -0.35, 0.0, 0.35, 0.7]
            .map(|x| self.back.sample(Vec2::new(p.x + x * radius, p.y)))
            .into_iter()
            .fold(0.0, f32::max);
        // A garment lies between the shoulders and the bundle.
        let cloth = ((-p.y - 0.55) / 0.5).clamp(0.0, 1.0);
        let clearance = depth + radius * 0.92 + 0.01 + 0.12 * cloth;
        (clearance + p.z).max(0.0) * self.width
    }
}

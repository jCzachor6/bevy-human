//! Rest clearance against the unmasked body or fitted proxy. Two small
//! depth buffers give radial clearance on the head and rear clearance on
//! the shoulders. Both use the fitted head width as the unit.
use crate::{
    ScalpLandmarks,
    chart::{barycentric, disk},
    error,
};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3, geometry::RenderGeometry};

const N: usize = 192;
struct Depth {
    data: Vec<f32>,
    origin: Vec2,
    scale: f32,
}

impl Depth {
    fn new(origin: Vec2, extent: f32) -> Self {
        Self {
            data: vec![0.0; N * N],
            origin,
            scale: (N - 1) as f32 / extent,
        }
    }
    fn rasterize(&mut self, xy: [Vec2; 3], depths: [f32; 3]) {
        let p = xy.map(|v| (v - self.origin) * self.scale);
        let lo = p[0].min(p[1]).min(p[2]).ceil().max(Vec2::ZERO);
        let hi = p[0]
            .max(p[1])
            .max(p[2])
            .floor()
            .min(Vec2::splat((N - 1) as f32));
        if lo.x > hi.x || lo.y > hi.y {
            return;
        }
        for y in lo.y as usize..=hi.y as usize {
            for x in lo.x as usize..=hi.x as usize {
                if let Some([a, b, c]) = barycentric(p, Vec2::new(x as f32, y as f32)) {
                    let d = a * depths[0] + b * depths[1] + c * depths[2];
                    let value = &mut self.data[y * N + x];
                    *value = value.max(d);
                }
            }
        }
    }
    fn sample(&self, uv: Vec2) -> f32 {
        let p = (uv - self.origin) * self.scale;
        if p.min_element() < 0.0 || p.max_element() >= (N - 1) as f32 {
            return 0.0;
        }
        let i = p.y as usize * N + p.x as usize;
        let f = p.fract();
        let row = |j| self.data[j] * (1. - f.x) + self.data[j + 1] * f.x;
        row(i) * (1. - f.y) + row(i + N) * f.y
    }
}

pub(crate) struct Contact {
    skull: Depth,
    back: Depth,
    pub center: Vec3,
    pub width: f32,
}

impl Contact {
    pub fn new(head: ScalpLandmarks, skin: &RenderGeometry) -> HumanResult<Self> {
        let mut skull = Depth::new(Vec2::splat(-2.8), 5.6);
        let mut back = Depth::new(Vec2::new(-1.7, -3.4), 3.4);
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
            if p.iter().all(|v| v.y < -3.4 || v.x.abs() > 1.8) {
                continue;
            }
            if p.iter().any(|v| v.y < -0.15) {
                back.rasterize(p.map(|v| Vec2::new(v.x, v.y)), p.map(|v| -v.z));
            }
            if p.iter().all(|v| v.y > -0.78 && v.length() < 1.12) {
                let uv = p.map(disk);
                // No triangle across the south pole of the projected disk.
                if uv.iter().all(|v| v.distance(uv[0]) < 0.92) {
                    skull.rasterize(uv, p.map(Vec3::length));
                }
            }
        }
        Ok(Self {
            skull,
            back,
            center,
            width,
        })
    }

    pub fn scalp(&self, point: Vec3, gap: f32) -> Vec3 {
        let v = (point - self.center) / self.width;
        if v.y < -0.75 {
            return point;
        }
        let radius = self.skull.sample(disk(v));
        self.center + v.normalize_or_zero() * (v.length().max(radius + gap) * self.width)
    }

    /// Keep a lock behind the neck as it crosses the shoulder line. Average
    /// clearance just below the point to lead the slope of the shoulder.
    pub fn drape(&self, point: Vec3) -> Vec3 {
        let p = (point - self.center) / self.width;
        if p.y > -0.27 {
            return point;
        }
        let mut depth = 0.0f32;
        for i in 0..8 {
            let lead = i as f32 * 0.075;
            depth = depth.max(self.back.sample(Vec2::new(p.x, p.y - lead)) - lead * 0.54);
        }
        let mut result = point;
        if depth > 0.0 {
            let t = ((-p.y - 0.27) / 0.81).clamp(0., 1.);
            // Leave room for a collar and keep neighboring locks at different
            // depths. A hard clamp to the same plane produces coincident cards.
            let clearance = depth + 0.19;
            let d = -p.z - clearance;
            let separation = 0.5 * (d + (d * d + 0.018).sqrt()) + 0.12 * (-p.z).max(0.);
            let target = self.center.z - (clearance + separation) * self.width;
            result.z += (target - result.z) * t * t * (3. - 2. * t);
        }
        result
    }
}

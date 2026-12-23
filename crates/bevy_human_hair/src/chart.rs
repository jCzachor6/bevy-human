//! The chart is a polar disk on the unmodified hm08 head. The lookup is in
//! logical topology. Neither UV splits nor visibility masks enter a binding.
use crate::{Guide, GuideBinding, ScalpInput, ScalpLandmarks, error};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3, hair::ScalpChart, rig::Influence};
use std::{
    collections::BTreeSet,
    f32::consts::{PI, TAU},
};

/// The head that the programs draw on: the half axes of an ellipsoid about the center of
/// the chart, in head widths. `Scalp` in `layout.ips` has the same values.
pub(crate) const HEAD: Vec3 = Vec3::new(0.5, 0.64, 0.64);

/// How far outside the scalp a root can lie, in radians. It grows from the nearest point.
const OUTSIDE: f32 = 0.08;

/// The radius over which [`Carry`] mixes the offsets of neighboring points of the scalp, and
/// the height below which hair hangs and keeps its drawn shape, both in head widths.
const BLEND: f32 = 0.09;
const HANGS: f32 = -0.45;

impl ScalpLandmarks {
    /// The caller validates the hm08 topology before using its logical IDs.
    pub fn hm08(vertices: &[Vec3]) -> HumanResult<Self> {
        if vertices.len() != 18958 {
            return Err(error(
                ErrorCode::HumanGeometry,
                "expected the hm08 logical head",
            ));
        }
        Ok(Self {
            front: vertices[983],
            temples: [vertices[272], vertices[7041]],
            ears: [vertices[979], vertices[7675]],
            crown: vertices[881],
            nape: vertices[5266],
        })
    }

    pub(crate) fn center(&self) -> Vec3 {
        ScalpChart::center(self.ears)
    }
}

fn uv_disk([u, v]: [f32; 2]) -> Vec2 {
    let (x, z) = (u * TAU).sin_cos();
    Vec2::new(x, z) * (v * PI)
}

pub(crate) fn barycentric([a, b, c]: [Vec2; 3], point: Vec2) -> Option<[f32; 3]> {
    let ab = b - a;
    let ac = c - a;
    let d = ab.perp_dot(ac);
    if d.abs() < 1e-10 {
        return None;
    }
    let y = (point - a).perp_dot(ac) / d;
    let z = ab.perp_dot(point - a) / d;
    let x = 1.0 - y - z;
    (x.min(y).min(z) >= -1e-6).then_some([x.max(0.), y.max(0.), z.max(0.)])
}

/// The point of a triangle nearest to `point`, for a point outside it: its barycentric weights
/// and its distance.
fn nearest(corners: [Vec2; 3], point: Vec2) -> ([f32; 3], f32) {
    let edges = [(0, 1), (1, 2), (2, 0)].map(|(i, j)| {
        let (a, along) = (corners[i], corners[j] - corners[i]);
        let t = (point - a).dot(along) / along.length_squared().max(1e-12);
        let t = t.clamp(0.0, 1.0);
        let mut weights = [0.0; 3];
        (weights[i], weights[j]) = (1.0 - t, t);
        (weights, (a + along * t).distance(point))
    });
    let nearer = |a: ([f32; 3], f32), b: ([f32; 3], f32)| if b.1 < a.1 { b } else { a };
    nearer(nearer(edges[0], edges[1]), edges[2])
}

/// The outward direction and the direction of growing U at a point of the chart.
pub(crate) fn frame([u, v]: [f32; 2]) -> (Vec3, Vec3) {
    let (sx, sz) = (u * TAU).sin_cos();
    let (down, up) = (v * PI).sin_cos();
    (Vec3::new(sx * down, up, sz * down), Vec3::new(sz, 0.0, -sx))
}

/// Carries a drawing from the head of the programs to a fitted head. Each point moves with
/// the scalp near it, so hair keeps its height above the scalp, and locks that meet in the
/// drawing meet on every head.
pub(crate) struct Carry {
    /// Points of the scalp on the head of the programs, and the way of each to its place on
    /// the fitted head, both in head widths.
    scalp: Vec<(Vec3, Vec3)>,
    center: Vec3,
    width: f32,
}

impl Carry {
    /// The place on the fitted head, in meters, of a point of the drawing.
    pub fn place(&self, drawn: Vec3) -> Vec3 {
        let near = drawn.with_y(drawn.y.max(HANGS));
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        for &(at, way) in &self.scalp {
            let share = (at.distance_squared(near) + BLEND * BLEND).powi(-2);
            sum += way * share;
            all += share;
        }
        self.center + (drawn + sum / all) * self.width
    }
}

pub(crate) struct Chart<'a> {
    input: ScalpInput<'a>,
    faces: Vec<(usize, [Vec2; 3])>,
    normals: Vec<Vec3>,
    pub carry: Carry,
}

pub(crate) struct Root {
    pub binding: GuideBinding,
    pub point: Vec3,
    pub normal: Vec3,
    pub weights: Vec<Influence>,
}

impl<'a> Chart<'a> {
    pub fn new(reference: &[Vec3], input: ScalpInput<'a>) -> HumanResult<Self> {
        input.check()?;
        if reference.len() != input.positions.len() || !reference.iter().all(|p| p.is_finite()) {
            return Err(error(
                ErrorCode::HumanGeometry,
                "hm08 rest and reference heads do not match",
            ));
        }
        let Some(chart) = ScalpChart::new(reference) else {
            return Err(error(
                ErrorCode::HumanGeometry,
                "the reference is no head of hm08",
            ));
        };
        let mut normals = vec![Vec3::ZERO; reference.len()];
        let mut faces = Vec::new();
        for (i, &tri) in input.triangles.iter().enumerate() {
            let rays = tri.map(|id| chart.ray(reference[id as usize]));
            if !ScalpChart::holds(&rays) {
                continue;
            }
            let uv = rays.map(ScalpChart::disk);
            if (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]) >= -1e-8 {
                continue;
            }
            let [a, b, c] = tri.map(|id| input.positions[id as usize]);
            let n = (b - a).cross(c - a);
            for id in tri {
                normals[id as usize] += n;
            }
            faces.push((i, uv));
        }
        for n in &mut normals {
            *n = n.normalize_or_zero();
        }
        let (fitted, width) = (input.landmarks.center(), input.landmarks.head_width());
        let scalp = faces
            .iter()
            .flat_map(|&(i, _)| input.triangles[i])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|id| {
                let ray = chart.ray(reference[id as usize]);
                let at = ray.normalize_or(Vec3::Y) * HEAD;
                (at, (input.positions[id as usize] - fitted) / width - at)
            })
            .collect::<Vec<_>>();
        if scalp.is_empty() {
            return Err(error(
                ErrorCode::HumanGeometry,
                "the reference head has no scalp",
            ));
        }
        Ok(Self {
            input,
            faces,
            normals,
            carry: Carry {
                scalp,
                center: fitted,
                width,
            },
        })
    }

    pub fn bind(&self, guide: &Guide) -> HumanResult<Root> {
        let p = uv_disk(guide.root);
        let (triangle, bary) = self
            .faces
            .iter()
            .find_map(|&(i, uv)| barycentric(uv, p).map(|w| (i, w)))
            .or_else(|| {
                let all = self.faces.iter().map(|&(i, uv)| (i, nearest(uv, p)));
                let (i, (weights, far)) = all.min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
                (far < OUTSIDE).then_some((i, weights))
            })
            .ok_or_else(|| {
                error(
                    ErrorCode::HumanGeometry,
                    format!(
                        "guide {} at {:?} is outside the hm08 scalp chart",
                        guide.id, guide.root
                    ),
                )
            })?;
        let ids = self.input.triangles[triangle];
        let mut point = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        let mut weights = Vec::<Influence>::new();
        for (id, w) in ids.into_iter().zip(bary) {
            point += self.input.positions[id as usize] * w;
            normal += self.normals[id as usize] * w;
            if let Some(all) = self.input.weights {
                for &Influence { bone, weight } in &all[id as usize] {
                    let add = w * weight;
                    if add <= 0.0 {
                        continue;
                    }
                    if let Some(inf) = weights.iter_mut().find(|inf| inf.bone == bone) {
                        inf.weight += add;
                    } else {
                        weights.push(Influence { bone, weight: add });
                    }
                }
            }
        }
        if self.input.weights.is_some() {
            let sum = weights.iter().map(|w| w.weight).sum::<f32>();
            if !sum.is_finite() || sum <= 0.0 {
                return Err(error(
                    ErrorCode::HumanRig,
                    format!("guide {} has no scalp weights", guide.id),
                ));
            }
            for w in &mut weights {
                w.weight /= sum;
            }
        }
        let normal = normal.try_normalize().ok_or_else(|| {
            error(
                ErrorCode::HumanGeometry,
                format!("guide {} has no outward normal", guide.id),
            )
        })?;
        Ok(Root {
            binding: GuideBinding {
                guide: guide.id,
                triangle: triangle as u32,
                barycentric: bary,
                vertices: ids,
            },
            point,
            normal,
            weights,
        })
    }
}

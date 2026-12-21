//! The chart is a polar disk on the unmodified hm08 head. The lookup is in
//! logical topology. Neither UV splits nor visibility masks enter a binding.
use crate::{Guide, GuideBinding, ScalpInput, ScalpLandmarks, error};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3, rig::Influence};
use std::f32::consts::{PI, TAU};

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
        let mid = self.ears[0].midpoint(self.ears[1]);
        mid + Vec3::Z * self.head_width() * 0.037
    }
}

pub(crate) fn disk(ray: Vec3) -> Vec2 {
    let horizontal = Vec2::new(ray.x, ray.z);
    horizontal.normalize_or_zero() * horizontal.length().atan2(ray.y)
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

pub(crate) struct Chart<'a> {
    input: ScalpInput<'a>,
    faces: Vec<(usize, [Vec2; 3])>,
    normals: Vec<Vec3>,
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
        let base = ScalpLandmarks::hm08(reference)?;
        let center = base.center();
        let scale = Vec3::new(
            0.5 * base.head_width(),
            base.crown.y - center.y,
            center.z - reference[962].z,
        );
        if scale.min_element() <= 0.0 {
            return Err(error(
                ErrorCode::HumanGeometry,
                "invalid reference head axes",
            ));
        }
        let mut normals = vec![Vec3::ZERO; reference.len()];
        let mut faces = Vec::new();
        for (i, &tri) in input.triangles.iter().enumerate() {
            let rays = tri.map(|id| (reference[id as usize] - center) / scale);
            // Remove the face, neck and ear folds before chart projection.
            // Keep a margin of one ring at the hairline for interpolation.
            if rays.iter().any(|p| {
                p.y < -1.02
                    || p.x.abs() > 1.055
                    || (p.y < -0.23 && p.z > -0.20)
                    || (p.y < 0.04 && p.z > 0.48)
            }) {
                continue;
            }
            let uv = rays.map(disk);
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
        Ok(Self {
            input,
            faces,
            normals,
        })
    }

    pub fn bind(&self, guide: &Guide) -> HumanResult<Root> {
        let p = uv_disk(guide.root);
        let (triangle, bary) = self
            .faces
            .iter()
            .find_map(|&(i, uv)| barycentric(uv, p).map(|w| (i, w)))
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

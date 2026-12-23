//! A soft bed of roots, short clumps of hair and individual hairs at the edges.
//! The two brows share one atlas. Each one follows its own side of the fitted face.

use super::strands::{Patch, interpolate_weights, samples, smooth};
use super::{FaceKind, SIDES, Surface, error, flip, group, mean};
use crate::{
    HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::BaseModel,
    lod::DetailLevel,
    recipe::{Face, FaceInput},
    rig::Influence,
    skin::mesh::RegionMesh,
};
use glam::Mat2;

/// Width and height of the texture that the mesh addresses, in pixels.
pub use super::strands::ATLAS;
/// Increment when patch placement or the mapping of an atlas tile changes.
pub const ATLAS_VERSION: u32 = 1;
const MAX_CLUSTERS: usize = 64;
const FINE_HAIRS: usize = 16;

/// Resolve the shape independently of the painter. The image and the fitted mesh
/// must agree even when the host supplies a painter of its own.
#[derive(Clone, Copy, Debug)]
pub struct BrowShape {
    pub thickness: f32,
    pub arch: f32,
    seed: u32,
    peak: f32,
}

impl BrowShape {
    pub fn from_face(face: &Face) -> Self {
        let seed = FaceKind::Eyebrows.seed(face);
        let roll = samples(seed, 0, 0);
        let typical = |i: usize| (roll[i] + roll[i + 1] + roll[i + 2]) / 3.0;
        let input = |name: &str, default| match face.eyebrows.inputs.get(name) {
            Some(FaceInput::Number(value)) => *value as f32,
            _ => default,
        };
        Self {
            seed,
            thickness: input("thickness", 0.7 + 0.6 * typical(0)),
            arch: input("arch", 0.5 + 0.7 * typical(3)),
            peak: 0.59 + 0.12 * typical(6),
        }
    }

    fn clusters(self) -> usize {
        48 + ((self.thickness - 0.5).clamp(0.0, 1.0) * 16.0).round() as usize
    }

    fn patches(self) -> impl Iterator<Item = Patch> {
        std::iter::once(Patch::BrowRoots)
            .chain((0..self.clusters()).map(Patch::Cluster))
            .chain((0..FINE_HAIRS).map(Patch::Fine))
    }

    /// The same triangles and UVs as the render mesh, once for both sides.
    pub fn region_mesh(self) -> RegionMesh {
        self.region_mesh_at(DetailLevel::L0)
    }

    /// The reduced draws sample the same tiles as the original Infinite Props
    /// program. Indices stay in the original patch grid until compaction.
    pub fn region_mesh_at(self, level: DetailLevel) -> RegionMesh {
        let mut mesh = RegionMesh::default();
        for patch in self.patches() {
            let vertices: Vec<_> = patch.vertices().collect();
            for triangle in patch.triangles_at(level) {
                let corners = triangle.map(|index| vertices[index as usize]);
                mesh.push(
                    patch.region(),
                    corners.map(|v| v.atlas.to_array()),
                    corners.map(|v| v.canvas.to_array()),
                );
            }
        }
        mesh.close();
        mesh
    }

    /// Exact vertex order and winding of both L0 brows. A prebuilt mesh with
    /// an older atlas must be rebuilt even when its material ID did not change.
    pub fn matches_atlas(self, uvs: &[Vec2], indices: &[u32]) -> bool {
        self.detail_indices(DetailLevel::L0, uvs.len())
            .is_ok_and(|expected| expected == indices)
            && (0..2)
                .flat_map(|_| {
                    self.patches()
                        .flat_map(|patch| patch.vertices().map(|vertex| vertex.atlas))
                })
                .eq(uvs.iter().copied())
    }

    pub(crate) fn detail_indices(
        self,
        level: DetailLevel,
        vertices: usize,
    ) -> HumanResult<Vec<u32>> {
        let mut indices = Vec::new();
        let mut first = 0;
        for side in 0..2 {
            let start = indices.len();
            for patch in self.patches() {
                let (columns, rows) = patch.grid();
                indices.extend(patch.triangles_at(level).flatten().map(|i| first + i));
                first += (columns + 1) * (rows + 1);
            }
            if side == 1 {
                flip(&mut indices, start);
            }
        }
        if first as usize != vertices {
            return Err(error(
                "the fitted brow and the atlas have different patch counts",
            ));
        }
        Ok(indices)
    }

    // Work in millimetres on the front projection of the rest head. The temple
    // turns away from the viewer, so shorten the projected steps near the tail.
    fn ridge(self, t: f32) -> (Vec2, f32) {
        let rise = smooth(0.02, self.peak, t) - 0.84 * smooth(self.peak, 1.05, t);
        let head = 1.0 - smooth(0.0, 0.26, t);
        let centre = Vec2::new(
            7.5 + 53.0 * t - 4.4 * t.powi(4),
            15.6 + 0.35 * head + 5.5 * self.arch * rise,
        );
        let width = 5.6
            * self.thickness
            * (0.49 + 0.51 * smooth(0.0, 0.18, t))
            * (1.0 - 0.9 * smooth(0.36, 1.04, t));
        (centre, width)
    }

    fn ribbon(self, index: usize, fine: bool, side: u8) -> Ribbon {
        // Index zero selects the arch. Reserve the next 64 keys for clusters
        // so the fine hairs have the same seed at each thickness.
        let key = (1 + index + if fine { MAX_CLUSTERS } else { 0 }) as u8;
        let r = samples(self.seed, key, 0);
        let jitter = samples(self.seed, key, side);
        let count = if fine { FINE_HAIRS } else { self.clusters() };
        let t = 0.012 + 0.93 * (index as f32 + 0.1 + 0.5 * r[0] + 0.3 * jitter[0]) / count as f32;
        let (centre, half) = self.ridge(t);
        let upright = 1.0 - smooth(0.01, 0.29, t);
        let edge = if index.is_multiple_of(2) { 1.0 } else { -1.0 };
        let offset = if fine {
            edge * (0.24 + 0.22 * r[1])
        } else {
            // Stagger the rows so a handful of adjacent tufts cannot leave
            // a bald spot below the arch.
            0.32 * ((index % 3) as f32 - 1.0) + (r[1] - 0.5) * 0.34
        } * (1.0 - 0.48 * upright)
            - 0.32 * upright
            + 0.18 * (jitter[1] - 0.5);
        let start = centre + Vec2::Y * half * offset;
        let reach = (0.071 + 0.053 * r[2]) * (1.0 - 0.65 * upright) * (1.0 - 0.28 * t);
        let (end, end_half) = self.ridge((t + reach).min(1.0));
        let tip = if fine {
            edge * (0.55 + 0.23 * r[3])
        } else {
            0.52 * offset + 0.31 * (r[3] - 0.5)
        };
        let end = end
            + Vec2::Y
                * end_half
                * (tip * (1.0 - upright)
                    + (0.49 + 0.34 * r[7]) * upright
                    + 0.20 * (jitter[2] - 0.5));
        let curve = if fine {
            edge * (0.19 + 0.5 * jitter[3])
        } else {
            0.0
        };
        let bend = Vec2::new(
            -0.52 * upright,
            0.13 + 0.42 * upright + 0.42 * (r[4] - 0.5) + curve * (1.0 - upright),
        );
        let width = if fine { 0.20 } else { 0.55 + 0.25 * r[5] };
        Ribbon {
            start,
            control: (start + end) * 0.5 + bend,
            end,
            half_width: width * (0.47 + 0.53 * (half / 4.9).min(1.0)),
            height: 0.44 + 0.49 * r[6],
        }
    }
}

struct Ribbon {
    start: Vec2,
    control: Vec2,
    end: Vec2,
    half_width: f32,
    height: f32,
}

impl Ribbon {
    fn point(&self, t: f32, across: f32) -> (Vec2, f32) {
        let a = self.start.lerp(self.control, t);
        let b = self.control.lerp(self.end, t);
        let width = self.half_width * (0.78 + 0.22 * smooth(0.0, 0.34, t) - 0.53 * t * t);
        let point = a.lerp(b, t) + (b - a).normalize().perp() * (across * width);
        let lift = 0.07 + self.height * t * (3.0 - 2.25 * t);
        (point, lift)
    }
}

// Project a point onto the rest head once. Interpolate positions, normals and
// joint influences with the same weights on the fitted head.
struct Triangle {
    indices: [usize; 3],
    origin: Vec2,
    inverse: Mat2,
}

struct Skin {
    triangles: Vec<Triangle>,
    normals: Vec<Vec3>,
}

impl Skin {
    fn above_eye(
        model: &BaseModel,
        positions: &[Vec3],
        side: &str,
        sign: f32,
    ) -> HumanResult<Self> {
        let rest = &model.logical_positions;
        let eye = mean(rest, group(model, side)?);
        let local = |i: usize| Vec2::new(sign * rest[i].x, rest[i].y - eye.y) * 1000.0;
        let mut normals = vec![Vec3::ZERO; positions.len()];
        let mut triangles = Vec::new();
        for polygon in model
            .polygons
            .iter()
            .filter(|p| p.group == crate::profile::hm08::BODY)
        {
            let corner = |k: usize| polygon.corners[k].logical_vertex as usize;
            if !(0..polygon.corners.len()).any(|k| {
                let i = corner(k);
                let p = local(i);
                (0.0..70.0).contains(&p.x)
                    && (0.0..42.0).contains(&p.y)
                    && rest[i].z > eye.z - 0.035
            }) {
                continue;
            }
            for k in 1..polygon.corners.len() - 1 {
                let indices = [corner(0), corner(k), corner(k + 1)];
                let [a, b, c] = indices.map(|i| positions[i]);
                let normal = (b - a).cross(c - a);
                for i in indices {
                    normals[i] += normal;
                }
                let [origin, b, c] = indices.map(local);
                let basis = Mat2::from_cols(b - origin, c - origin);
                // Exclude edge-on triangles and the back of the eyelid.
                if sign * basis.determinant() > 1e-6 {
                    triangles.push(Triangle {
                        indices,
                        origin,
                        inverse: basis.inverse(),
                    });
                }
            }
        }
        for normal in &mut normals {
            *normal = normal.normalize_or(Vec3::Z);
        }
        Ok(Self { triangles, normals })
    }

    fn anchor(&self, point: Vec2) -> HumanResult<([usize; 3], [f32; 3])> {
        for triangle in &self.triangles {
            let q = triangle.inverse * (point - triangle.origin);
            let w = Vec3::new(1.0 - q.x - q.y, q.x, q.y);
            if w.min_element() >= -1e-5 {
                let w = w.max(Vec3::ZERO);
                return Ok((triangle.indices, (w / w.element_sum()).to_array()));
            }
        }
        Err(error(
            "the base model has no skin above the eye for the brow",
        ))
    }
}

pub(super) fn build(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
) -> HumanResult<GeneratedPart> {
    let shape = BrowShape::from_face(face);
    let mut surface = Surface::default();
    let mut skin_weights = Vec::new();
    for (index, (side, sign)) in SIDES.into_iter().enumerate() {
        let skin = Skin::above_eye(model, positions, side, sign)?;
        let start = surface.indices.len();
        for patch in shape.patches() {
            let first = surface.positions.len() as u32;
            let side_key = index as u8 + 1;
            let ribbon = match patch {
                Patch::BrowRoots => None,
                Patch::Cluster(i) => Some(shape.ribbon(i, false, side_key)),
                Patch::Fine(i) => Some(shape.ribbon(i, true, side_key)),
            };
            for vertex in patch.vertices() {
                let (point, height) = match &ribbon {
                    Some(ribbon) => ribbon.point(vertex.t, vertex.across),
                    None => {
                        let (centre, half) = shape.ridge(vertex.t);
                        (centre + Vec2::Y * half * vertex.across, 0.0)
                    }
                };
                let (ids, factors) = skin.anchor(point)?;
                let interpolate = |values: &[Vec3]| {
                    ids.into_iter()
                        .zip(factors)
                        .map(|(i, w)| values[i] * w)
                        .sum::<Vec3>()
                };
                let normal = interpolate(&skin.normals).normalize_or(Vec3::Z);
                let place = crate::refine::between(ids, factors, positions, &skin.normals);
                // Leave room for the crease at the bridge when the brow rises.
                let inner = 1.0 - smooth(13.0, 28.0, point.x);
                let low = 1.0 - smooth(16.0, 21.0, point.y);
                let bed = 0.36 + 0.64 * inner * low;
                let lift = bed + height * (1.5 - bed);
                surface.positions.push(place + normal * (lift * 0.001));
                if ribbon.is_none() {
                    surface.normals.push(normal);
                }
                surface.uvs.push(vertex.atlas);
                if let Some(weights) = weights {
                    skin_weights.push(interpolate_weights(
                        weights,
                        ids,
                        factors,
                        skin_weights.len(),
                    )?);
                }
            }
            surface
                .indices
                .extend(patch.triangles().flatten().map(|i| first + i));
        }
        if sign > 0.0 {
            flip(&mut surface.indices, start);
        }
        // Keep the smooth skin normals on the bed. The raised hairs catch
        // the light as their own surfaces turn away from the face.
        surface.smooth(surface.normals.len());
    }
    Ok(surface.finish(FaceKind::Eyebrows, skin_weights))
}

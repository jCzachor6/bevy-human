//! The dress form: the body that a garment is sewn on, and the surfaces that carry the
//! garment to every other body.
use super::field::{Field, Solid, closest, normals};
use crate::mesh::FittedVertex;
use human_core::{HumanResult, Vec3, geometry::BaseModel};
use std::collections::HashMap;

/// The size of a grid cell for the search of near triangles.
const CELL: f32 = 0.04;
/// The size of a cell of the distance field.
const FIELD_CELL: f32 = 0.006;

type Key = [i32; 3];

fn key(p: Vec3) -> Key {
    (p / CELL).floor().to_array().map(|v| v as i32)
}

/// A surface of the model that vertices can follow.
pub(super) struct Surface {
    pub triangles: Vec<[u32; 3]>,
    cells: HashMap<Key, Vec<u32>>,
}

/// A vertex of the arms, by its place on the reference body.
fn arm(p: Vec3) -> bool {
    p.x.abs() > 0.185 && p.y > 0.12
}

impl Surface {
    fn new(model: &BaseModel, group: &str, positions: &[Vec3]) -> Self {
        let mut triangles = Vec::new();
        for polygon in model.polygons.iter().filter(|p| p.group == group) {
            let ids: Vec<u32> = polygon.corners.iter().map(|c| c.logical_vertex).collect();
            for k in 1..ids.len() - 1 {
                triangles.push([ids[0], ids[k], ids[k + 1]]);
            }
        }
        Self::over(triangles, positions)
    }

    fn over(triangles: Vec<[u32; 3]>, positions: &[Vec3]) -> Self {
        let mut cells: HashMap<Key, Vec<u32>> = HashMap::new();
        for (i, t) in triangles.iter().enumerate() {
            let [a, b, c] = t.map(|v| positions[v as usize]);
            let (low, high) = (key(a.min(b).min(c)), key(a.max(b).max(c)));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        cells.entry([x, y, z]).or_default().push(i as u32);
                    }
                }
            }
        }
        Self { triangles, cells }
    }

    /// The nearest point: its triangle, its weights and its place.
    pub fn nearest(&self, positions: &[Vec3], p: Vec3) -> ([u32; 3], [f32; 3], Vec3) {
        let mut best = (f32::INFINITY, [0; 3], [1., 0., 0.], p);
        let middle = key(p);
        for ring in 0..64 {
            for x in -ring..=ring {
                for y in -ring..=ring {
                    for z in -ring..=ring {
                        let far: i32 = x;
                        if far.abs().max(y.abs()).max(z.abs()) != ring {
                            continue;
                        }
                        let cell = [middle[0] + x, middle[1] + y, middle[2] + z];
                        for &t in self.cells.get(&cell).into_iter().flatten() {
                            let ids = self.triangles[t as usize];
                            let [a, b, c] = ids.map(|v| positions[v as usize]);
                            let (q, w) = closest(p, a, b, c);
                            let d = p.distance_squared(q);
                            if d < best.0 || (d == best.0 && ids < best.1) {
                                best = (d, ids, w, q);
                            }
                        }
                    }
                }
            }
            if best.0 < (ring as f32 * CELL).powi(2) {
                break;
            }
        }
        (best.1, best.2, best.3)
    }
}

/// A body with its helper surfaces, on which garments are sewn.
pub struct Form {
    reference: Vec<Vec3>,
    pub(super) positions: Vec<Vec3>,
    pub(super) tights: Surface,
    pub(super) skirt: Surface,
    pub(super) body: Surface,
    /// The middle of the tights above the hips. No arm moves it.
    pub(super) trunk: Surface,
    /// The tights without the arms, to lay a cloak on.
    torso: Vec<[u32; 3]>,
    pub(super) field: Field,
    /// The vertices that carry a point of the standard body to this one, by cell.
    cells: HashMap<Key, Vec<u32>>,
}

impl Form {
    /// `positions` are the logical vertices of the body to sew on. The reference body of the
    /// model is the standard body of the pattern programs.
    pub fn new(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Self> {
        for group in ["body", "helper-tights", "helper-skirt"] {
            if model.groups.get(group).is_none_or(Vec::is_empty) {
                return Err(super::pattern::error(format!(
                    "the model has no group `{group}`"
                )));
            }
        }
        if positions.len() != model.logical_positions.len() {
            return Err(super::pattern::error("the form is not a body of the model"));
        }
        let surface = |group: &str| Surface::new(model, group, positions);
        let (tights, skirt, body) = (
            surface("helper-tights"),
            surface("helper-skirt"),
            surface("body"),
        );
        let solid = |s: &Surface| s.triangles.clone();
        let (a, b) = (solid(&tights), solid(&body));
        let field = Field::new(
            &[
                Solid {
                    positions,
                    triangles: &a,
                },
                Solid {
                    positions,
                    triangles: &b,
                },
            ],
            FIELD_CELL,
            0.09,
        );
        let reference = model.logical_positions.clone();
        let part = |keep: &dyn Fn(Vec3) -> bool| -> Vec<[u32; 3]> {
            let all = |t: &&[u32; 3]| t.iter().all(|i| keep(reference[*i as usize]));
            tights.triangles.iter().filter(all).copied().collect()
        };
        let torso = part(&|p| !arm(p));
        let trunk = Surface::over(part(&|p| p.y < 0.12 || p.x.abs() < 0.14), positions);
        let mut cells: HashMap<Key, Vec<u32>> = HashMap::new();
        let mut carriers: Vec<u32> = ["helper-tights", "helper-skirt", "body"]
            .iter()
            .flat_map(|g| model.groups[*g].iter().copied())
            .collect();
        carriers.sort_unstable();
        carriers.dedup();
        for id in carriers {
            cells
                .entry(key(reference[id as usize]))
                .or_default()
                .push(id);
        }
        Ok(Self {
            reference,
            positions: positions.to_vec(),
            tights,
            skirt,
            body,
            trunk,
            torso,
            field,
            cells,
        })
    }

    /// The logical vertices of the body.
    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    /// Carry a point beside the standard body to the same place beside this body.
    pub(super) fn carry(&self, p: Vec3) -> Vec3 {
        let middle = key(p);
        let mut sum = Vec3::ZERO;
        let mut total = 0f64;
        for ring in 0i32..40 {
            for x in -ring..=ring {
                for y in -ring..=ring {
                    for z in -ring..=ring {
                        if x.abs().max(y.abs()).max(z.abs()) != ring {
                            continue;
                        }
                        let cell = [middle[0] + x, middle[1] + y, middle[2] + z];
                        for &id in self.cells.get(&cell).into_iter().flatten() {
                            let from = self.reference[id as usize];
                            let d = f64::from(from.distance_squared(p)) + 0.02f64.powi(2);
                            let w = 1. / (d * d * d);
                            sum += (self.positions[id as usize] - from) * (w * 1e-12) as f32;
                            total += w * 1e-12;
                        }
                    }
                }
            }
            // One ring more than the first one with a vertex.
            if total > 0. && ring > 1 {
                break;
            }
        }
        if total > 0. {
            p + sum / total as f32
        } else {
            p
        }
    }

    /// The distance to the trunk and to arms in another pose: rows of balls beside the standard
    /// body, for the left side. Two balls that follow each other are joined.
    pub(super) fn posed(&self, arms: &[[f32; 4]]) -> Field {
        let mut field = Field::new(
            &[Solid {
                positions: &self.positions,
                triangles: &self.torso,
            }],
            FIELD_CELL,
            0.35,
        );
        for side in [1., -1.] {
            let balls: Vec<(Vec3, f32)> = arms
                .iter()
                .map(|[x, y, z, r]| (self.carry(Vec3::new(x * side, *y, *z)), *r))
                .collect();
            for pair in balls.windows(2) {
                field.add_limb(pair[0], pair[1]);
            }
        }
        field
    }

    /// Bind a vertex to the triangle under `anchor`.
    pub(super) fn bind(&self, surface: &Surface, anchor: Vec3, vertex: Vec3) -> FittedVertex {
        let (vertices, weights, at) = surface.nearest(&self.positions, anchor);
        FittedVertex {
            vertices,
            weights,
            offset: vertex - at,
        }
    }

    /// Outward directions of all vertices of a surface.
    pub(super) fn normals(&self, surface: &Surface) -> Vec<Vec3> {
        normals(&self.positions, &surface.triangles)
    }
}

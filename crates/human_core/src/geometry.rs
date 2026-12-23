use crate::{AssetId, ContentDigest, ErrorCode, HumanError, HumanResult};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};

/// A polygon corner keeps logical and UV identity separate.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Corner {
    pub logical_vertex: u32,
    pub uv: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Polygon {
    pub corners: Vec<Corner>,
    pub group: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BaseModel {
    pub id: AssetId,
    pub digest: ContentDigest,
    /// Full native meter-space base, including helper vertices.
    pub logical_positions: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub polygons: Vec<Polygon>,
    pub groups: BTreeMap<String, Vec<u32>>,
    pub visible_body_vertices: Vec<u32>,
}

impl BaseModel {
    pub fn validate(&self) -> HumanResult<()> {
        if self.logical_positions.is_empty()
            || self.logical_positions.iter().any(|v| !v.is_finite())
            || self.uvs.iter().any(|v| !v.is_finite())
        {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "base positions must be nonempty and all coordinates must be finite",
            ));
        }
        for polygon in &self.polygons {
            if !(3..=4).contains(&polygon.corners.len())
                || polygon.corners.iter().any(|c| {
                    c.logical_vertex as usize >= self.logical_positions.len()
                        || c.uv as usize >= self.uvs.len()
                })
            {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    "",
                    "invalid polygon size or logical/UV index",
                ));
            }
        }
        if self
            .visible_body_vertices
            .iter()
            .chain(self.groups.values().flatten())
            .any(|i| *i as usize >= self.logical_positions.len())
        {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "invalid body or helper group index",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SparseDelta {
    pub vertex: u32,
    pub delta: Vec3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TargetSet {
    pub targets: BTreeMap<String, Vec<SparseDelta>>,
}

/// Exact target associations and interpolation programs are supplied by imported data in S2.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlProgram {
    pub id: String,
    pub knots: Vec<f32>,
    pub target_links: Vec<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn from_positions(positions: &[Vec3]) -> HumanResult<Self> {
        let Some(first) = positions.first().copied() else {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "cannot bound empty geometry",
            ));
        };
        let mut bounds = Self {
            min: first,
            max: first,
        };
        for position in positions {
            if !position.is_finite() {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    "",
                    "position must be finite",
                ));
            }
            bounds.min = bounds.min.min(*position);
            bounds.max = bounds.max.max(*position);
        }
        Ok(bounds)
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderGeometry {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    /// The same surface with the triangles of its logical mesh, for the lower detail levels.
    /// They use the first vertices. Empty for a surface that is not refined.
    pub coarse: Vec<u32>,
    /// The logical vertex of each render vertex. A refined surface has further vertices
    /// between them: their IDs follow after the last logical vertex.
    pub render_to_logical: Vec<u32>,
}

impl RenderGeometry {
    /// The surface with the triangles of its logical mesh, which still lies on the refined one.
    pub fn unrefined(&self) -> Cow<'_, Self> {
        let Some(last) = self.coarse.iter().max() else {
            return Cow::Borrowed(self);
        };
        let count = *last as usize + 1;
        Cow::Owned(Self {
            positions: self.positions[..count].to_vec(),
            normals: self.normals[..count].to_vec(),
            uvs: self.uvs[..count].to_vec(),
            indices: self.coarse.clone(),
            coarse: Vec::new(),
            render_to_logical: self.render_to_logical[..count].to_vec(),
        })
    }

    /// The tangent of each vertex for a normal map: the direction of the texture axis U in
    /// the surface, and the sign that makes `cross(normal, tangent) * sign` point up in the
    /// image, as in glTF. It is the mean over the triangles of the vertex by their area in the
    /// image, so it needs one pass where MikkTSpace takes a hundred times as long.
    pub fn tangents(&self) -> Vec<[f32; 4]> {
        let mut sums = vec![[Vec3::ZERO; 2]; self.positions.len()];
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| index as usize);
            let (p, q) = (
                self.positions[b] - self.positions[a],
                self.positions[c] - self.positions[a],
            );
            let (s, t) = (self.uvs[b] - self.uvs[a], self.uvs[c] - self.uvs[a]);
            let front = if s.perp_dot(t) < 0.0 { -1.0 } else { 1.0 };
            let along = (p * t.y - q * s.y) * front;
            let down = (q * s.x - p * t.x) * front;
            for index in [a, b, c] {
                sums[index][0] += along;
                sums[index][1] += down;
            }
        }
        sums.into_iter()
            .zip(&self.normals)
            .map(|([along, down], normal)| {
                let tangent = (along - *normal * normal.dot(along))
                    .try_normalize()
                    .unwrap_or_else(|| normal.any_orthonormal_vector());
                let up = normal.cross(tangent).dot(down) < 0.0;
                tangent.extend(if up { 1.0 } else { -1.0 }).to_array()
            })
            .collect()
    }
}

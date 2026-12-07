use crate::{AssetId, ContentDigest, ErrorCode, HumanError, HumanResult};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    pub render_to_logical: Vec<u32>,
}

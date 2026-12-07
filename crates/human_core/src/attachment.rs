use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, geometry::BaseModel,
    recipe::AttachmentSlot,
};
use glam::Vec3;

/// Affine fit weights are distinct from non-negative bone skin weights.
#[derive(Clone, Debug)]
pub struct AffineBinding {
    pub vertices: [u32; 3],
    pub weights: [f32; 3],
    pub offset: Vec3,
}

impl AffineBinding {
    pub fn evaluate(&self, body: &[Vec3], scale: Vec3) -> HumanResult<Vec3> {
        if self.weights.iter().any(|v| !v.is_finite())
            || (self.weights.iter().sum::<f32>() - 1.0).abs() > 1e-6
            || !self.offset.is_finite()
            || !scale.is_finite()
        {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "affine weights must be finite and sum to 1; offset and scale must be finite",
            ));
        }
        let mut result = scale * self.offset;
        for (index, weight) in self.vertices.iter().zip(self.weights) {
            let position = body
                .get(*index as usize)
                .filter(|p| p.is_finite())
                .ok_or_else(|| {
                    HumanError::new(
                        ErrorCode::HumanGeometry,
                        "",
                        "invalid attachment body reference",
                    )
                })?;
            result += *position * weight;
        }
        if !result.is_finite() {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "attachment fit overflow",
            ));
        }
        Ok(result)
    }
}

#[derive(Clone, Debug)]
pub struct AttachmentDefinition {
    pub id: AssetId,
    pub base_digest: ContentDigest,
    pub slot: AttachmentSlot,
    pub mesh: BaseModel,
    pub bindings: Vec<AffineBinding>,
    pub delete_vertices: Vec<u32>,
    pub z_depth: i32,
    pub material: AssetId,
}

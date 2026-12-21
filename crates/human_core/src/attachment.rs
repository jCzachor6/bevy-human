use crate::deform::{RenderSurface, assemble_render};
use crate::geometry::RenderGeometry;
use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, geometry::BaseModel,
    recipe::AttachmentSlot,
};
use glam::Vec3;
use std::collections::BTreeMap;

/// Treat a smaller affine contribution as zero in both fitting and layer tests.
pub const FIT_WEIGHT_EPSILON: f32 = 1e-7;
pub const AFFINE_SUM_TOLERANCE: f32 = 2e-5;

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
            || (self.weights.iter().sum::<f32>() - 1.0).abs() > AFFINE_SUM_TOLERANCE
            || !self.offset.is_finite()
            || !scale.is_finite()
        {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "affine weights must be finite and sum to 1; offset and scale must be finite",
            ));
        }
        // Source decimal weights can sum to 0.99999. Normalize accepted affine data
        // once, including its negative contributions, so origin translation is exact.
        let weights = self.effective_weights()?;
        let mut result = scale * self.offset;
        for (index, weight) in self.vertices.iter().zip(weights) {
            if weight == 0.0 {
                continue;
            }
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

    pub fn effective_weights(&self) -> HumanResult<[f32; 3]> {
        let mut weights = self.weights.map(|w| {
            if w.abs() <= FIT_WEIGHT_EPSILON {
                0.0
            } else {
                w
            }
        });
        let sum: f32 = weights.iter().sum();
        if weights.iter().any(|w| !w.is_finite()) || (sum - 1.0).abs() > AFFINE_SUM_TOLERANCE {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                "",
                "invalid affine weight sum",
            ));
        }
        for weight in &mut weights {
            *weight /= sum;
        }
        Ok(weights)
    }
}

#[derive(Clone, Debug)]
pub struct AxisScale {
    pub vertices: [u32; 2],
    pub source_distance_meters: f32,
}

#[derive(Clone, Debug)]
pub struct AttachmentDefinition {
    pub id: AssetId,
    pub base_digest: ContentDigest,
    pub slot: AttachmentSlot,
    pub mesh: BaseModel,
    pub render: RenderSurface,
    pub bindings: Vec<AffineBinding>,
    pub scale: [Option<AxisScale>; 3],
    pub delete_vertices: Vec<u32>,
    pub z_depth: i32,
    pub material: AssetId,
}

#[derive(Clone, Debug, Default)]
pub struct OutfitAssets {
    pub attachments: BTreeMap<AssetId, AttachmentDefinition>,
    pub proxy: Option<AttachmentDefinition>,
}

impl AttachmentDefinition {
    pub fn fit(&self, body: &[Vec3], digest: ContentDigest) -> HumanResult<RenderGeometry> {
        self.fit_with(body, digest, |_| {})
    }

    pub(crate) fn fit_with(
        &self,
        body: &[Vec3],
        digest: ContentDigest,
        adjust: impl FnOnce(&mut [Vec3]),
    ) -> HumanResult<RenderGeometry> {
        if self.base_digest != digest || self.bindings.len() != self.mesh.logical_positions.len() {
            return Err(HumanError::new(
                ErrorCode::HumanIncompatibleAsset,
                "",
                "attachment base or reference count differs",
            )
            .with_asset(&self.id));
        }
        let mut scale = Vec3::ONE;
        for (axis, reference) in self.scale.iter().enumerate() {
            if let Some(reference) = reference {
                let [a, b] = reference.vertices.map(|i| body.get(i as usize));
                let (Some(a), Some(b)) = (a, b) else {
                    return Err(HumanError::new(
                        ErrorCode::HumanGeometry,
                        "",
                        "scale reference is outside the body",
                    )
                    .with_asset(&self.id));
                };
                let denominator = reference.source_distance_meters;
                if !denominator.is_finite() || denominator <= 1e-8 {
                    return Err(HumanError::new(
                        ErrorCode::HumanGeometry,
                        "",
                        "invalid scale denominator",
                    )
                    .with_asset(&self.id));
                }
                // Per-axis projected distance: the source names the axis explicitly.
                let value = (a[axis] - b[axis]).abs() / denominator;
                if !value.is_finite() || value <= 1e-8 {
                    return Err(HumanError::new(
                        ErrorCode::HumanGeometry,
                        "",
                        "deformed scale reference collapsed",
                    )
                    .with_asset(&self.id));
                }
                scale[axis] = value;
            }
        }
        let mut positions = self
            .bindings
            .iter()
            .map(|binding| binding.evaluate(body, scale))
            .collect::<HumanResult<Vec<_>>>()?;
        adjust(&mut positions);
        assemble_render(&positions, &self.render)
    }
}

/// Retain complete buffers. Change only triangle visibility; normals use the full surface.
pub fn mask_body(geometry: &mut RenderGeometry, masked: &[bool]) -> HumanResult<Vec<u32>> {
    if !geometry.indices.len().is_multiple_of(3) {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "",
            "mask input has an incomplete triangle",
        ));
    }
    let mut hidden = Vec::new();
    let mut visible = Vec::with_capacity(geometry.indices.len());
    for triangle in geometry.indices.as_chunks::<3>().0 {
        let mut all = true;
        for index in triangle {
            let logical = geometry
                .render_to_logical
                .get(*index as usize)
                .ok_or_else(|| {
                    HumanError::new(ErrorCode::HumanGeometry, "", "invalid render index")
                })?;
            all &= *masked.get(*logical as usize).ok_or_else(|| {
                HumanError::new(ErrorCode::HumanGeometry, "", "invalid body mask index")
            })?;
        }
        if all {
            hidden.extend(triangle);
        } else {
            visible.extend(triangle);
        }
    }
    geometry.indices = visible;
    Ok(hidden)
}

pub fn mask_fitted(
    geometry: &mut RenderGeometry,
    bindings: &[AffineBinding],
    masked: &[bool],
) -> HumanResult<()> {
    let mut fitted_mask = Vec::with_capacity(bindings.len());
    for binding in bindings {
        let weights = binding.effective_weights()?;
        let mut hidden = true;
        for (reference, weight) in binding.vertices.iter().zip(weights) {
            if weight != 0.0 {
                hidden &= *masked.get(*reference as usize).ok_or_else(|| {
                    HumanError::new(
                        ErrorCode::HumanGeometry,
                        "",
                        "invalid fitting mask reference",
                    )
                })?;
            }
        }
        fitted_mask.push(hidden);
    }
    mask_body(geometry, &fitted_mask)?;
    Ok(())
}

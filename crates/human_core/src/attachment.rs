use crate::deform::{RenderSurface, assemble_render};
use crate::geometry::RenderGeometry;
use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, geometry::BaseModel,
    recipe::AttachmentSlot, refine::Refinement,
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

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

/// What a moving garment is made of.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fabric {
    /// The distance that the cloth keeps from the body and from the garments under it, in
    /// meters. Give the real thickness and a little air, because the solver sees a coarser
    /// surface than the eye does.
    pub thickness: f32,
    /// The mass of a square meter in kilograms. The air slows and moves light cloth more.
    pub mass: f32,
    /// How much the cloth resists a stretch: 0 is knitwear, 1 does not give way.
    pub stretch: f32,
    /// How much the cloth resists a bend: 0 is silk, 1 is a strap of thick leather.
    pub bend: f32,
}

impl Fabric {
    pub const LINEN: Self = Self {
        thickness: 0.004,
        mass: 0.25,
        stretch: 0.9,
        bend: 0.12,
    };
    pub const WOOL: Self = Self {
        thickness: 0.006,
        mass: 0.55,
        stretch: 0.85,
        bend: 0.3,
    };
    pub const LEATHER: Self = Self {
        thickness: 0.006,
        mass: 1.4,
        stretch: 1.0,
        bend: 0.75,
    };

    fn is_valid(&self) -> bool {
        (0.0005..=0.05).contains(&self.thickness)
            && (0.02..=20.0).contains(&self.mass)
            && (0.0..=1.0).contains(&self.stretch)
            && (0.0..=1.0).contains(&self.bend)
    }
}

/// How a garment moves on its own. A garment without it follows the skin.
#[derive(Clone, Debug, PartialEq)]
pub struct Cloth {
    /// How free each logical vertex is. A vertex with 0 stays on the skin and holds the cloth
    /// around it. A vertex with 1 hangs from its neighbors. Between them the skin pulls: use a
    /// short gradient below a waistband or a shoulder seam, and 1 for all that swings.
    ///
    /// Each piece of cloth needs a vertex with 0, or it follows the skin. Parts that lie on
    /// the cloth, such as a hem, a trim or a patch, have the weights of the cloth under them.
    pub free: Vec<f32>,
    pub fabric: Fabric,
}

impl Cloth {
    pub fn validate(&self, vertices: usize) -> HumanResult<()> {
        let error = |message| Err(HumanError::new(ErrorCode::HumanGeometry, "/cloth", message));
        if self.free.len() != vertices {
            return error("cloth needs one free weight for each logical vertex");
        }
        if self.free.iter().any(|free| !(0.0..=1.0).contains(free)) {
            return error("a free weight must be from 0 to 1");
        }
        if !self.fabric.is_valid() {
            return error("a value of the fabric is out of its range");
        }
        Ok(())
    }

    /// True when a part of the garment can move.
    pub fn moves(&self) -> bool {
        self.free.iter().any(|free| *free > 0.0)
    }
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
    pub cloth: Option<Cloth>,
    /// How often the drawn surface is refined at full detail, from 0 to 2. Fits, masks and
    /// cloth use the vertices of `mesh`.
    pub subdivision: u8,
}

#[derive(Clone, Debug, Default)]
pub struct OutfitAssets {
    pub attachments: BTreeMap<AssetId, AttachmentDefinition>,
    pub proxy: Option<AttachmentDefinition>,
}

impl AttachmentDefinition {
    /// The stencils of the drawn surface. `None` draws the polygons of `mesh`.
    pub fn refinement(&self) -> HumanResult<Option<Arc<Refinement>>> {
        self.render
            .subdivision
            .level(self.subdivision)
            .map_err(|error| error.with_asset(&self.id))
    }

    /// The drawn surface on a fitted body.
    pub fn fit(&self, body: &[Vec3], digest: ContentDigest) -> HumanResult<RenderGeometry> {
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
        let positions = self
            .bindings
            .iter()
            .map(|binding| binding.evaluate(body, scale))
            .collect::<HumanResult<Vec<_>>>()?;
        match self.refinement()? {
            Some(finer) => finer.surface(&positions),
            None => assemble_render(&positions, &self.render),
        }
    }
}

/// Retain complete buffers. Change only triangle visibility; normals use the full surface.
/// `masked` has a value for each logical vertex. The result has the hidden triangles. A refined
/// surface hides whole polygons, so give the stencils that made it.
pub fn mask_body(
    geometry: &mut RenderGeometry,
    masked: &[bool],
    finer: Option<&Refinement>,
) -> HumanResult<Vec<u32>> {
    if let Some(finer) = finer {
        return finer.mask(geometry, masked);
    }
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

/// Hide the parts of a fitted surface that lie on masked vertices of the body.
pub fn mask_fitted(
    geometry: &mut RenderGeometry,
    bindings: &[AffineBinding],
    masked: &[bool],
    finer: Option<&Refinement>,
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
    mask_body(geometry, &fitted_mask, finer)?;
    Ok(())
}

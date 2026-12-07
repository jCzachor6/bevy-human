use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    catalog::HumanCatalog,
    deform::{BodyAssets, deform_recipe},
    geometry::{BaseModel, Bounds, RenderGeometry},
    recipe::{ValidatedRecipe, canonical},
    rig::FittedRig,
    validation::Capabilities,
};
use std::sync::Arc;

/// Immutable, validated identity inputs. Source buffers are attached by the S2 resolver.
#[derive(Clone, Debug)]
pub struct ResolvedHuman {
    pub recipe: ValidatedRecipe,
    pub catalog: Arc<HumanCatalog>,
    pub model: Arc<BaseModel>,
    pub build_key: ContentDigest,
    /// Imported targets, macro program, and render topology. Absent only for identity checks.
    pub body: Option<Arc<BodyAssets>>,
}

impl ResolvedHuman {
    pub fn new(
        recipe: ValidatedRecipe,
        catalog: Arc<HumanCatalog>,
        model: Arc<BaseModel>,
        capabilities: &Capabilities,
    ) -> HumanResult<Self> {
        recipe.validate_catalog(&catalog, capabilities)?;
        model.validate()?;
        let model_entry = &catalog.models[&recipe.recipe().model];
        if model.id != recipe.recipe().model || model.digest != model_entry.digest {
            return Err(HumanError::new(
                ErrorCode::HumanIncompatibleAsset,
                "/model",
                "model data does not match the catalog identity",
            ));
        }
        let mut effective = recipe.recipe().clone();
        effective.packages.sort_by(|a, b| a.id.cmp(&b.id));
        effective.attachments.retain(|a| a.enabled);
        for (id, control) in &model_entry.controls {
            if control.kind != crate::catalog::ControlKind::BodyMacro {
                if !control.range.contains(control.range.default) {
                    return Err(HumanError::new(
                        ErrorCode::HumanIncompatibleAsset,
                        "/modifiers",
                        "catalog control has invalid bounds or default",
                    )
                    .with_asset(id));
                }
                effective
                    .modifiers
                    .entry(id.clone())
                    .or_insert(control.range.default);
            }
        }
        let effective = effective.validate()?;
        let package_digests: Vec<_> = effective
            .recipe()
            .packages
            .iter()
            .map(|p| (&p.id, &catalog.packages[&p.id].digest))
            .collect();
        let text = canonical(&(
            effective.geometry_digest()?,
            package_digests,
            model.digest,
            env!("CARGO_PKG_VERSION"),
        ))?;
        let build_key = ContentDigest::of(text.as_bytes());
        Ok(Self {
            recipe,
            catalog,
            model,
            build_key,
            body: None,
        })
    }

    pub fn with_body(
        recipe: ValidatedRecipe,
        catalog: Arc<HumanCatalog>,
        model: Arc<BaseModel>,
        body: BodyAssets,
        capabilities: &Capabilities,
    ) -> HumanResult<Self> {
        let mut resolved = Self::new(recipe, catalog, model, capabilities)?;
        resolved.body = Some(Arc::new(body));
        Ok(resolved)
    }
}

#[derive(Clone, Debug)]
pub struct GeneratedPart {
    pub asset: AssetId,
    pub material: AssetId,
    pub geometry: RenderGeometry,
}

#[derive(Clone, Debug)]
pub struct GeneratedHuman {
    pub build_key: ContentDigest,
    pub logical_positions: Vec<glam::Vec3>,
    pub body: RenderGeometry,
    pub attachments: Vec<GeneratedPart>,
    pub rig: Option<FittedRig>,
    pub rest_bounds: Bounds,
    pub diagnostics: Vec<HumanError>,
}

/// Build rest geometry from the immutable base. Materials, attachments, proxies, rigs,
/// poses, and animation stay unsupported. Each call starts from the base positions.
pub fn generate(request: &ResolvedHuman) -> HumanResult<GeneratedHuman> {
    request
        .recipe
        .check_capabilities(&Capabilities::body_generation())?;
    let assets = request.body.as_ref().ok_or_else(|| {
        HumanError::new(
            ErrorCode::HumanIncompatibleAsset,
            "/model",
            "body generation requires the imported target program and render topology",
        )
    })?;
    let recipe = request.recipe.recipe();
    let model = request.catalog.models.get(&recipe.model).ok_or_else(|| {
        HumanError::new(
            ErrorCode::HumanMissingAsset,
            "/model",
            "model is absent from the catalog",
        )
    })?;
    deform_recipe(
        recipe,
        model,
        &request.model.logical_positions,
        &request.model.visible_body_vertices,
        assets,
        request.build_key,
    )
}

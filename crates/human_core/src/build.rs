use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    attachment::{OutfitAssets, mask_body, mask_fitted},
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
    pub outfit: Option<Arc<OutfitAssets>>,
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
            outfit: None,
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
    /// Full original rest surface, including helpers. Inspection only; never draw as the body.
    pub base_surface: Arc<RenderGeometry>,
    pub attachments: Vec<GeneratedPart>,
    /// Hidden triangles in the complete base surface, for inspection only.
    pub masked_body_indices: Vec<u32>,
    pub rig: Option<FittedRig>,
    pub rest_bounds: Bounds,
    pub diagnostics: Vec<HumanError>,
}

/// Build rest geometry, fitted parts and visibility from immutable inputs.
pub fn generate(request: &ResolvedHuman) -> HumanResult<GeneratedHuman> {
    request
        .recipe
        .check_capabilities(&Capabilities::dressed_generation())?;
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
    let mut generated = deform_recipe(
        recipe,
        model,
        &request.model.logical_positions,
        &request.model.visible_body_vertices,
        assets,
        request.build_key,
    )?;
    let selected: Vec<_> = recipe
        .attachments
        .iter()
        .enumerate()
        .filter(|(_, part)| part.enabled)
        .collect();
    if selected.is_empty() && recipe.geometry.proxy.is_none() {
        return Ok(generated);
    }
    let outfit = request.outfit.as_ref().ok_or_else(|| {
        HumanError::new(
            ErrorCode::HumanMissingAsset,
            "/attachments",
            "fitting data was not resolved",
        )
    })?;
    let mut layers = selected
        .iter()
        .map(|(order, part)| {
            let definition = outfit.attachments.get(&part.asset).ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    format!("/attachments/{order}/asset"),
                    "required fitting data is absent",
                )
                .with_asset(&part.asset)
            })?;
            let geometry = definition
                .fit(&generated.logical_positions, request.model.digest)
                .map_err(|mut error| {
                    error.pointer = format!("/attachments/{order}");
                    error
                })?;
            Ok((*order, *part, definition, geometry))
        })
        .collect::<HumanResult<Vec<_>>>()?;
    layers.sort_by_key(|(order, _, definition, _)| (definition.z_depth, *order));
    let mut masked = vec![false; generated.logical_positions.len()];
    for (order, _, definition, geometry) in layers.iter_mut().rev() {
        mask_fitted(geometry, &definition.bindings, &masked).map_err(|mut error| {
            error.pointer = format!("/attachments/{order}");
            error
        })?;
        for index in &definition.delete_vertices {
            let value = masked.get_mut(*index as usize).ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanGeometry,
                    "/attachments",
                    "delete mask is outside the base",
                )
            })?;
            *value = true;
        }
    }
    generated.masked_body_indices = mask_body(&mut generated.body, &masked)?;
    if let Some(id) = &recipe.geometry.proxy {
        let proxy = outfit
            .proxy
            .as_ref()
            .filter(|p| &p.id == id)
            .ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    "/geometry/proxy",
                    "required proxy fitting data is absent",
                )
                .with_asset(id)
            })?;
        let mut geometry = proxy
            .fit(&generated.logical_positions, request.model.digest)
            .map_err(|mut error| {
                error.pointer = "/geometry/proxy".into();
                error
            })?;
        mask_fitted(&mut geometry, &proxy.bindings, &masked)?;
        generated.body = geometry;
    }
    generated.attachments = layers
        .into_iter()
        .map(|(_, part, definition, geometry)| GeneratedPart {
            asset: part.asset.clone(),
            material: part
                .material
                .clone()
                .unwrap_or_else(|| definition.material.clone()),
            geometry,
        })
        .collect();
    // Include fitted surfaces in culling bounds, also when a proxy replaces the body.
    for position in generated.body.positions.iter().chain(
        generated
            .attachments
            .iter()
            .flat_map(|part| &part.geometry.positions),
    ) {
        generated.rest_bounds.min = generated.rest_bounds.min.min(*position);
        generated.rest_bounds.max = generated.rest_bounds.max.max(*position);
    }
    Ok(generated)
}

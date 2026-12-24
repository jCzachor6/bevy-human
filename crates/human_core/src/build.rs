mod products;
use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    animation::{
        PoseExpression, PoseLibrary, PoseState, SourceClip, evaluate_model_pose,
        layered_face_values,
    },
    attachment::{OutfitAssets, mask_body, mask_fitted},
    catalog::HumanCatalog,
    deform::{BodyAssets, deform_model},
    geometry::{BaseModel, Bounds, RenderGeometry},
    recipe::{Skinning, ValidatedRecipe, canonical},
    rig::{FittedRig, Influence, RigAssets},
    validation::Capabilities,
};
pub use products::ProductKeys;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Bump when a fitted body, its rig or its surfaces change for the same inputs.
/// This versions derived products only. Keep the recipe and export identity stable.
pub const GEOMETRY_CACHE_VERSION: u32 = 15;

/// Bump when image processing changes independently of the embedded paint programs.
pub const PAINT_CACHE_VERSION: u32 = 2;

/// Immutable, validated identity inputs. Source buffers are attached by the S2 resolver.
#[derive(Clone, Debug)]
pub struct ResolvedHuman {
    pub recipe: ValidatedRecipe,
    pub catalog: Arc<HumanCatalog>,
    pub model: Arc<BaseModel>,
    pub build_key: ContentDigest,
    /// The identity of the hair generator when the recipe has hair. The capabilities of
    /// the build supply it. The build key includes it.
    pub hair_generator: Option<ContentDigest>,
    /// Imported targets, macro program, and render topology. Absent only for identity checks.
    pub body: Option<Arc<BodyAssets>>,
    pub outfit: Option<Arc<OutfitAssets>>,
    /// Source UAL profile and MakeHuman landmarks. Required only when the recipe selects a rig.
    pub rig: Option<Arc<RigAssets>>,
    /// Native body and face pose controls loaded from a compatible pose set.
    pub pose: Option<Arc<PoseLibrary>>,
    /// Selected native expression, layered over face units.
    pub expression: Option<Arc<PoseExpression>>,
    /// Selected source UAL clip. Adaptation happens after the fitted rig is known.
    pub clip: Option<Arc<SourceClip>>,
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
        // The programs of the face parts that this build paints.
        let face = &effective.recipe().face;
        let face_programs: Vec<_> = crate::face::FaceKind::ALL
            .into_iter()
            .filter(|kind| crate::face::supported(&model, *kind) && kind.part(face).enabled)
            .map(|kind| (kind.name(), crate::face::program_digest(kind)))
            .collect();
        // The programs of the painted skin, for a model that can have it.
        let skin_programs = crate::skin::layout(&model)
            .is_ok()
            .then(crate::skin::programs_digest);
        // The capability check above requires a generator for a recipe with hair.
        let hairy = recipe.recipe().hair.is_some() || recipe.recipe().beard.is_some();
        let hair_generator = if hairy {
            crate::hair::check_scalp(&model)?;
            capabilities.hair_generator
        } else {
            None
        };
        let build_key = build_key(
            effective.geometry_digest()?,
            &package_digests,
            model.digest,
            &face_programs,
            skin_programs,
            hair_generator,
        )?;
        Ok(Self {
            recipe,
            catalog,
            model,
            build_key,
            hair_generator,
            body: None,
            outfit: None,
            rig: None,
            pose: None,
            expression: None,
            clip: None,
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

/// The identity of one resolved build: the geometry inputs of the recipe, the content of
/// each selected package and of the model, the generator release, the content of the
/// compiled program of each face part that the build paints, the content of the
/// skin programs when the model can have the painted skin, and the identity of the hair
/// generator when the recipe has hair.
fn build_key(
    geometry: ContentDigest,
    packages: &[(&crate::PackageId, &ContentDigest)],
    model: ContentDigest,
    face_programs: &[(&str, ContentDigest)],
    skin_programs: Option<ContentDigest>,
    hair_generator: Option<ContentDigest>,
) -> HumanResult<ContentDigest> {
    let text = canonical(&(
        geometry,
        packages,
        model,
        env!("CARGO_PKG_VERSION"),
        face_programs,
        skin_programs,
        hair_generator,
    ))?;
    Ok(ContentDigest::of(text.as_bytes()))
}

#[derive(Clone, Debug)]
pub struct GeneratedPart {
    pub asset: AssetId,
    pub material: AssetId,
    pub geometry: RenderGeometry,
    /// Render-vertex influences transferred from the body. Empty when no rig is selected.
    pub skin_weights: Vec<Vec<Influence>>,
}

#[derive(Clone, Debug)]
pub struct GeneratedHuman {
    pub build_key: ContentDigest,
    pub logical_positions: Vec<glam::Vec3>,
    /// The drawn body, refined as the recipe asks.
    pub body: RenderGeometry,
    /// Full original rest surface, including helpers. Inspection only; never draw as the body.
    pub base_surface: Arc<RenderGeometry>,
    /// Render-vertex influences of `body`. A proxy body receives them through its
    /// fitting references. Empty when no rig is selected.
    pub body_weights: Vec<Vec<Influence>>,
    pub attachments: Vec<GeneratedPart>,
    /// The triangles of the body that garments hide, on the vertices of `body`. When a proxy
    /// replaces the body, they are on the vertices of `base_surface`.
    pub masked_body_indices: Vec<u32>,
    pub rig: Option<FittedRig>,
    /// Evaluated initial body/face pose. Rest geometry and inverse binds stay unchanged.
    pub pose: Option<PoseState>,
    /// Selected source clip before fitting. Adaptation is performed by the caller.
    pub clip: Option<Arc<SourceClip>>,
    pub rest_bounds: Bounds,
    pub diagnostics: Vec<HumanError>,
}

/// Build rest geometry, fitted parts and visibility from immutable inputs.
pub fn generate(request: &ResolvedHuman) -> HumanResult<GeneratedHuman> {
    Ok(Arc::unwrap_or_clone(
        generate_reusing(request, None)?.generated,
    ))
}

/// An immutable snapshot of the products needed for a later edit. Unmasked fits are
/// kept separately because an outer garment can hide triangles in an inner one.
pub struct GenerationProducts {
    pub keys: ProductKeys,
    pub generated: Arc<GeneratedHuman>,
    base: Arc<GeneratedHuman>,
    fits: BTreeMap<AssetId, Arc<Fit>>,
    coverage_diagnostics: Vec<HumanError>,
}

impl GenerationProducts {
    /// The rest body before garment coverage. A decoded bake can have only
    /// the visible proxy triangles when the original fit was not loaded.
    pub fn unmasked_body(&self, proxy: Option<&AssetId>) -> &RenderGeometry {
        match proxy {
            Some(id) => self
                .fits
                .get(id)
                .map_or(&self.generated.body, |f| &f.geometry),
            None => &self.base.body,
        }
    }
}

struct Fit {
    geometry: RenderGeometry,
    weights: Vec<Vec<Influence>>,
    diagnostics: Vec<HumanError>,
}

fn fit(
    definition: &crate::attachment::AttachmentDefinition,
    body: &GeneratedHuman,
    model: &crate::geometry::BaseModel,
    pointer: &str,
) -> HumanResult<Fit> {
    let geometry = definition
        .fit(&body.logical_positions, model.digest)
        .map_err(|mut error| {
            error.pointer = pointer.to_owned();
            error
        })?;
    let (weights, diagnostics) = if let Some(rig) = &body.rig {
        let (logical, diagnostics) = crate::rig::transfer_weights(
            &rig.weights,
            &definition.bindings,
            rig.bones.len(),
            &definition.id,
        )?;
        let weights = match definition.refinement()? {
            Some(finer) => finer.influences(&logical, |_| false)?,
            None => render_influences(&logical, &geometry, &definition.id)?,
        };
        (weights, diagnostics)
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(Fit {
        geometry,
        weights,
        diagnostics,
    })
}

/// Expand logical influences to the render vertices of one fitted surface.
fn render_influences(
    logical: &[Vec<Influence>],
    geometry: &RenderGeometry,
    asset: &AssetId,
) -> HumanResult<Vec<Vec<Influence>>> {
    geometry
        .render_to_logical
        .iter()
        .map(|index| {
            logical.get(*index as usize).cloned().ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanRig,
                    "/rig/skinning",
                    "fitted render vertex points outside transferred weights",
                )
                .with_asset(asset)
            })
        })
        .collect()
}

/// Reuse immutable products with matching source identities. A change to a pose or
/// a face part does not change the body, the rig or any garment fit.
pub fn generate_reusing(
    request: &ResolvedHuman,
    previous: Option<&GenerationProducts>,
) -> HumanResult<GenerationProducts> {
    let keys = request.product_keys()?;
    // The hair is built beside these products by the caller that supplied its generator.
    request.recipe.check_capabilities(&Capabilities {
        hair_generator: request.hair_generator,
        ..Capabilities::rigged_generation()
    })?;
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
    let base = match previous.filter(|old| old.keys.body == keys.body) {
        Some(old) => old.base.clone(),
        None => Arc::new(deform_model(
            recipe,
            model,
            &request.model,
            assets,
            request.build_key,
        )?),
    };
    let refinement = assets
        .render
        .subdivision
        .level(recipe.geometry.body_level())?;
    let mut generated = (*base).clone();
    generated.build_key = request.build_key;
    if let Some(selected_rig) = &recipe.rig {
        let fitted = match previous
            .filter(|old| old.keys.rig == keys.rig)
            .and_then(|old| old.generated.rig.as_ref())
        {
            Some(rig) => rig.clone(),
            None => {
                let rig_assets = request.rig.as_ref().ok_or_else(|| {
                    HumanError::new(
                        ErrorCode::HumanMissingAsset,
                        "/rig",
                        "rig landmarks and source rest data were not resolved",
                    )
                    .with_asset(&selected_rig.asset)
                })?;
                crate::rig::fit_with_model(
                    rig_assets,
                    &generated.logical_positions,
                    request.model.digest,
                    Some(&request.model),
                )
                .map_err(|mut error| {
                    error.pointer = "/rig".into();
                    error
                })?
            }
        };
        if selected_rig.skinning == Skinning::Gpu4 {
            crate::rig::validate_gpu_capacity(fitted.bones.len())?;
        }
        for matrix in &fitted.rest_globals {
            let joint = matrix.transform_point3(glam::Vec3::ZERO);
            generated.rest_bounds.min = generated.rest_bounds.min.min(joint);
            generated.rest_bounds.max = generated.rest_bounds.max.max(joint);
        }
        generated.rig = Some(fitted);
    }
    if let Some(old) = previous.filter(|old| old.keys.pose == keys.pose) {
        generated.pose = old.generated.pose.clone();
    } else {
        apply_pose(request, &mut generated)?;
    }
    generated.clip = request.clip.clone();
    // The face parts are built in code on the fitted body. A model without the anchors
    // of a part gets a diagnostic in place of that part.
    generated
        .diagnostics
        .extend(crate::face::missing_anchors(&request.model, &recipe.face));
    // The body has the painted skin when the recipe names no material. A model with
    // another texture layout keeps its default material.
    if recipe.surface.material.is_none()
        && let Err(reason) = crate::skin::layout(&request.model).as_ref()
    {
        generated.diagnostics.push(HumanError::new(
            ErrorCode::HumanIncompatibleAsset,
            "/skin",
            format!(
                "the model has no painted skin: {reason}. The body has the default material of the model"
            ),
        ));
    }
    let mut fits = BTreeMap::new();
    let mut coverage_diagnostics = Vec::new();
    let selected: Vec<_> = recipe
        .attachments
        .iter()
        .enumerate()
        .filter(|(_, part)| part.enabled)
        .collect();
    if let Some(old) = previous.filter(|old| old.keys.coverage == keys.coverage) {
        generated.body = old.generated.body.clone();
        generated.body_weights = old.generated.body_weights.clone();
        generated.masked_body_indices = old.generated.masked_body_indices.clone();
        generated.attachments = old.generated.attachments[..selected.len()].to_vec();
        // A material override does not participate in the fit or the coverage mask.
        for part in &mut generated.attachments {
            let material = selected
                .iter()
                .find(|(_, p)| p.asset == part.asset)
                .and_then(|(_, part)| part.material.as_ref())
                .or_else(|| {
                    request
                        .outfit
                        .as_ref()?
                        .attachments
                        .get(&part.asset)
                        .map(|def| &def.material)
                })
                .ok_or_else(|| {
                    HumanError::new(
                        ErrorCode::HumanMissingAsset,
                        "/attachments",
                        "required fitting data is absent",
                    )
                    .with_asset(&part.asset)
                })?;
            part.material.clone_from(material);
        }
        fits.clone_from(&old.fits);
        coverage_diagnostics.clone_from(&old.coverage_diagnostics);
    } else if !selected.is_empty() || recipe.geometry.proxy.is_some() {
        let outfit = request.outfit.as_ref().ok_or_else(|| {
            HumanError::new(
                ErrorCode::HumanMissingAsset,
                "/attachments",
                "fitting data was not resolved",
            )
        })?;
        let mut resolve_fit = |definition: &crate::attachment::AttachmentDefinition,
                               pointer: &str|
         -> HumanResult<Arc<Fit>> {
            let id = &definition.id;
            let found = previous
                .filter(|old| old.keys.fits.get(id) == keys.fits.get(id))
                .and_then(|old| old.fits.get(id));
            let value = match found {
                Some(old) => old.clone(),
                None => Arc::new(fit(definition, &generated, &request.model, pointer)?),
            };
            fits.insert(id.clone(), value.clone());
            Ok(value)
        };
        let mut layers = Vec::with_capacity(selected.len());
        for (order, part) in selected {
            let definition = outfit.attachments.get(&part.asset).ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    format!("/attachments/{order}/asset"),
                    "required fitting data is absent",
                )
                .with_asset(&part.asset)
            })?;
            let fitted = resolve_fit(definition, &format!("/attachments/{order}"))?;
            layers.push((order, part, definition, fitted));
        }
        layers.sort_by_key(|(order, _, definition, _)| (definition.z_depth, *order));
        let proxy = if let Some(id) = &recipe.geometry.proxy {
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
            Some((proxy, resolve_fit(proxy, "/geometry/proxy")?))
        } else {
            None
        };
        let mut masked = vec![false; generated.logical_positions.len()];
        for (order, part, definition, fitted) in layers.into_iter().rev() {
            let mut geometry = fitted.geometry.clone();
            let finer = definition.refinement()?;
            mask_fitted(
                &mut geometry,
                &definition.bindings,
                &masked,
                finer.as_deref(),
            )
            .map_err(|mut error| {
                error.pointer = format!("/attachments/{order}");
                error
            })?;
            for index in &definition.delete_vertices {
                *masked.get_mut(*index as usize).ok_or_else(|| {
                    HumanError::new(
                        ErrorCode::HumanGeometry,
                        "/attachments",
                        "delete mask is outside the base",
                    )
                })? = true;
            }
            generated.attachments.push(GeneratedPart {
                asset: part.asset.clone(),
                material: part
                    .material
                    .clone()
                    .unwrap_or_else(|| definition.material.clone()),
                geometry,
                skin_weights: fitted.weights.clone(),
            });
        }
        generated.attachments.reverse();
        generated.masked_body_indices =
            mask_body(&mut generated.body, &masked, refinement.as_deref())?;
        if let Some((proxy, fitted)) = proxy {
            generated.body = fitted.geometry.clone();
            let finer = proxy.refinement()?;
            mask_fitted(
                &mut generated.body,
                &proxy.bindings,
                &masked,
                finer.as_deref(),
            )?;
            generated.body_weights = fitted.weights.clone();
            coverage_diagnostics.extend_from_slice(&fitted.diagnostics);
        }
        for part in &generated.attachments {
            coverage_diagnostics.extend_from_slice(&fits[&part.asset].diagnostics);
        }
    }
    generated
        .diagnostics
        .extend_from_slice(&coverage_diagnostics);
    if generated.body_weights.is_empty()
        && let Some(rig) = &generated.rig
    {
        generated.body_weights = match &refinement {
            Some(finer) => {
                let mut margin = vec![false; rig.weights.len()];
                if let Some(face) = crate::skin::rest_face(&request.model) {
                    face.lid_margin().for_each(|vertex| margin[vertex] = true);
                }
                finer.influences(&rig.weights, |vertex| margin[vertex as usize])?
            }
            None => rig.render_weights(&generated.body)?,
        };
    }
    let face = crate::face::resolved(recipe);
    for (&kind, key) in &keys.face {
        let reused = previous
            .filter(|old| old.keys.face.get(&kind) == Some(key))
            .and_then(|old| {
                old.generated
                    .attachments
                    .iter()
                    .find(|part| part.asset == kind.asset())
            });
        let part = match reused {
            Some(part) => part.clone(),
            None => crate::face::build_part(
                &request.model,
                &generated.logical_positions,
                &face,
                generated.rig.as_ref().map(|rig| rig.weights.as_slice()),
                kind,
            )?,
        };
        generated.attachments.push(part);
    }
    include_in_bounds(&mut generated);
    Ok(GenerationProducts {
        keys,
        generated: Arc::new(generated),
        base,
        fits,
        coverage_diagnostics,
    })
}

fn apply_pose(request: &ResolvedHuman, generated: &mut GeneratedHuman) -> HumanResult<()> {
    let recipe = request.recipe.recipe();
    if let Some(fitted) = &generated.rig {
        let body_values = recipe
            .pose
            .body_units
            .iter()
            .map(|(id, value)| (id.clone(), *value as f32))
            .collect::<std::collections::BTreeMap<_, _>>();
        let face_values = recipe
            .pose
            .face_units
            .iter()
            .map(|(id, value)| (id.clone(), *value as f32))
            .collect::<std::collections::BTreeMap<_, _>>();
        let expression = request.expression.as_ref().map(|expression| {
            (
                expression.as_ref(),
                recipe.pose.expression.as_ref().map_or(0.0, |e| e.weight) as f32,
            )
        });
        let face_values = layered_face_values(&face_values, expression);
        let has_pose = !body_values.is_empty() || !face_values.is_empty();
        if has_pose || request.expression.is_some() {
            let library = request.pose.as_deref().ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    "/pose",
                    "native pose unit data was not resolved for the selected rig",
                )
            })?;
            library.validate(fitted)?;
            if let Some(expression) = request.expression.as_ref() {
                expression.validate(library)?;
            }
            generated.pose = Some(evaluate_model_pose(
                fitted,
                library,
                &body_values,
                &face_values,
                Some((&request.model, &generated.logical_positions)),
            )?);
        }
    }
    Ok(())
}

/// Checked native streams, in authored order. Re-resolve the initial pose and
/// selected clip against local sources when the streams enter the runtime.
pub struct PrebuiltGeometry {
    pub positions: Vec<glam::Vec3>,
    pub body: RenderGeometry,
    pub body_weights: Vec<Vec<Influence>>,
    pub parts: Vec<GeneratedPart>,
    pub masked: Vec<u32>,
    pub rig: Option<FittedRig>,
    pub diagnostics: Vec<HumanError>,
}

impl GenerationProducts {
    /// Recover the same editable base and inspection data as a live build.
    /// A later outfit edit regenerates missing unmasked fits on demand.
    pub fn from_prebuilt(
        request: &ResolvedHuman,
        geometry: PrebuiltGeometry,
        render: &crate::deform::RenderSurface,
        visible_indices: &[u32],
    ) -> HumanResult<Self> {
        let PrebuiltGeometry {
            positions,
            body,
            body_weights,
            parts,
            masked,
            rig,
            diagnostics,
        } = geometry;
        let invalid = |why| HumanError::new(ErrorCode::HumanIncompatibleAsset, "/prebuilt", why);
        if positions.len() != request.model.logical_positions.len() {
            return Err(invalid("logical vertex count changed"));
        }
        let face = crate::skin::rest_face(&request.model);
        let base = Arc::new(crate::deform::body_from_positions(
            positions,
            render,
            Some(visible_indices),
            request.recipe.recipe().geometry.body_level(),
            request.build_key,
            face.as_deref().map(|f| (f, request.model.as_ref())),
        )?);
        if !masked.len().is_multiple_of(3)
            || masked
                .iter()
                .any(|&v| v as usize >= base.body.positions.len())
        {
            return Err(invalid("invalid hidden body triangles"));
        }
        let mut generated = (*base).clone();
        if let Some(rig) = &rig {
            rig.validate(generated.logical_positions.len())?;
            if request
                .recipe
                .recipe()
                .rig
                .as_ref()
                .is_some_and(|r| r.skinning == Skinning::Gpu4)
            {
                crate::rig::validate_gpu_capacity(rig.bones.len())?;
            }
            for matrix in &rig.rest_globals {
                let joint = matrix.transform_point3(glam::Vec3::ZERO);
                generated.rest_bounds.min = generated.rest_bounds.min.min(joint);
                generated.rest_bounds.max = generated.rest_bounds.max.max(joint);
            }
        }
        generated.body = body;
        generated.body_weights = body_weights;
        generated.attachments = parts;
        generated.masked_body_indices = masked;
        generated.rig = rig;
        generated.clip = request.clip.clone();
        generated.diagnostics = diagnostics;
        apply_pose(request, &mut generated)?;
        include_in_bounds(&mut generated);
        Ok(Self {
            keys: request.product_keys()?,
            generated: Arc::new(generated),
            base,
            fits: BTreeMap::new(),
            coverage_diagnostics: Vec::new(),
        })
    }
}

/// Include fitted surfaces in culling bounds, also when a proxy replaces the body.
fn include_in_bounds(generated: &mut GeneratedHuman) {
    for position in generated.body.positions.iter().chain(
        generated
            .attachments
            .iter()
            .flat_map(|part| &part.geometry.positions),
    ) {
        generated.rest_bounds.min = generated.rest_bounds.min.min(*position);
        generated.rest_bounds.max = generated.rest_bounds.max.max(*position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A changed input of the key gives another key. The program of a face part is
    /// such an input, as the content of a package is, and so are the skin programs and
    /// the hair generator.
    #[test]
    fn the_build_key_follows_each_content_digest() {
        let digest = |text: &str| ContentDigest::of(text.as_bytes());
        let package = crate::PackageId::new("a.pack").unwrap();
        let (content, other) = (digest("package"), digest("other package"));
        let programs = [("eyes", digest("eyes")), ("lashes", digest("lashes"))];
        let key = |packages: &[(&crate::PackageId, &ContentDigest)],
                   model: &str,
                   programs: &[(&str, ContentDigest)],
                   skin: Option<&str>| {
            build_key(
                digest("geometry"),
                packages,
                digest(model),
                programs,
                skin.map(digest),
                Some(digest("hair")),
            )
            .unwrap()
        };
        let packages = [(&package, &content)];
        let base = key(&packages, "model", &programs, Some("skin"));
        assert_eq!(base, key(&packages, "model", &programs, Some("skin")));
        assert_ne!(
            base,
            key(&[(&package, &other)], "model", &programs, Some("skin"))
        );
        assert_ne!(base, key(&packages, "other model", &programs, Some("skin")));
        // Another program for one part, and a part that is not painted.
        let changed = [("eyes", digest("new eyes")), ("lashes", digest("lashes"))];
        assert_ne!(base, key(&packages, "model", &changed, Some("skin")));
        assert_ne!(base, key(&packages, "model", &programs[..1], Some("skin")));
        // Other skin programs, and a model that cannot have the painted skin.
        assert_ne!(base, key(&packages, "model", &programs, Some("new skin")));
        assert_ne!(base, key(&packages, "model", &programs, None));
        // Another hair generator, and a recipe without hair.
        let hair = |generator: Option<&str>| {
            build_key(
                digest("geometry"),
                &packages,
                digest("model"),
                &programs,
                Some(digest("skin")),
                generator.map(digest),
            )
            .unwrap()
        };
        assert_eq!(base, hair(Some("hair")));
        assert_ne!(base, hair(Some("new hair")));
        assert_ne!(base, hair(None));
    }
}

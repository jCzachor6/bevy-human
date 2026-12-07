//! Connect a decoded package to the pure body evaluator.
use crate::{
    AssetError, AssetResult,
    data::{ImportedModel, ImportedTargets},
};
use human_core::deform::{
    BodyAssets, DeformationProgram, DetailBinding, MacroComponentSpec, MacroGroupSpec, MacroLink,
    RenderSurface, VertexRange,
};

pub fn body_assets(model: &ImportedModel, targets: &ImportedTargets) -> AssetResult<BodyAssets> {
    if model.base.digest != targets.base_digest {
        return Err(AssetError::data(
            &model.base.id,
            "targets were built for a different base mesh",
        ));
    }
    let mut uvs = Vec::with_capacity(model.render.render_uvs.len());
    for uv in &model.render.render_uvs {
        let Some(value) = model.base.uvs.get(*uv as usize).copied() else {
            return Err(AssetError::data(
                &model.base.id,
                "render UV is out of range",
            ));
        };
        uvs.push(value);
    }
    let program = DeformationProgram {
        details: targets
            .controls
            .details
            .iter()
            .map(|(id, detail)| {
                (
                    id.clone(),
                    DetailBinding {
                        negative: detail.negative.clone(),
                        positive: detail.positive.clone(),
                    },
                )
            })
            .collect(),
        components: targets
            .controls
            .components
            .iter()
            .map(|(name, component)| {
                (
                    name.clone(),
                    MacroComponentSpec {
                        body_field: component.body_field.clone(),
                        values: component.values.clone(),
                        knots: component.knots.clone(),
                    },
                )
            })
            .collect(),
        groups: targets
            .controls
            .groups
            .iter()
            .map(|group| MacroGroupSpec {
                name: group.name.clone(),
                components: group.components.clone(),
                entries: group
                    .entries
                    .iter()
                    .map(|entry| MacroLink {
                        indices: entry.components.clone(),
                        target: entry.target.clone(),
                    })
                    .collect(),
            })
            .collect(),
    };
    let ranges = model
        .metadata
        .geometry_ranges
        .iter()
        .map(|(name, span)| VertexRange {
            name: name.clone(),
            start: span[0],
            end: span[1],
        })
        .collect();
    Ok(BodyAssets {
        targets: targets.targets.clone(),
        program,
        render: RenderSurface {
            render_to_logical: model.render.render_to_logical.clone(),
            uvs,
            indices: model.render.indices.clone(),
        },
        ranges,
        visible_indices: Some(crate::geometry::visible_indices(model)),
    })
}

pub fn attachment_definition(
    asset: &crate::data::ImportedAttachment,
) -> AssetResult<human_core::attachment::AttachmentDefinition> {
    let render = render_surface(&asset.mesh)?;
    Ok(human_core::attachment::AttachmentDefinition {
        id: asset.id.clone(),
        base_digest: asset.base_digest,
        // Slot compatibility is checked by the catalog before generation.
        slot: human_core::recipe::AttachmentSlot::Clothes,
        mesh: asset.mesh.base.clone(),
        render,
        bindings: asset
            .references
            .iter()
            .map(|reference| human_core::attachment::AffineBinding {
                vertices: reference.vertices,
                weights: reference.weights,
                offset: reference.offset,
            })
            .collect(),
        scale: asset.scale.clone().map(|scale| {
            scale.map(|s| human_core::attachment::AxisScale {
                vertices: s.vertices,
                source_distance_meters: s.source_distance_meters,
            })
        }),
        delete_vertices: asset.delete_vertices.clone(),
        z_depth: asset.z_depth,
        material: asset.material.clone(),
    })
}

fn render_surface(model: &ImportedModel) -> AssetResult<RenderSurface> {
    let uvs = model
        .render
        .render_uvs
        .iter()
        .map(|index| {
            model
                .base
                .uvs
                .get(*index as usize)
                .copied()
                .ok_or_else(|| AssetError::data(&model.base.id, "invalid render UV"))
        })
        .collect::<AssetResult<_>>()?;
    Ok(RenderSurface {
        render_to_logical: model.render.render_to_logical.clone(),
        uvs,
        indices: model.render.indices.clone(),
    })
}

/// Resolve selected fitting buffers against the actual loaded base, including external packages.
pub fn outfit_assets(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<human_core::attachment::OutfitAssets> {
    let mut result = human_core::attachment::OutfitAssets::default();
    for part in recipe
        .recipe()
        .attachments
        .iter()
        .filter(|part| part.enabled)
    {
        let package = packages
            .iter()
            .find(|p| p.catalog.attachments.contains_key(&part.asset))
            .ok_or_else(|| {
                AssetError::data(&part.asset, "required attachment package is absent")
            })?;
        let imported =
            package.load_attachment(&part.asset, model.digest, model.logical_positions.len())?;
        let mut definition = attachment_definition(&imported)?;
        definition.slot = part.slot;
        result.attachments.insert(part.asset.clone(), definition);
    }
    if let Some(id) = &recipe.recipe().geometry.proxy {
        let package = packages
            .iter()
            .find(|p| p.catalog.proxies.contains_key(id))
            .ok_or_else(|| AssetError::data(id, "required proxy package is absent"))?;
        result.proxy = Some(attachment_definition(&package.load_attachment(
            id,
            model.digest,
            model.logical_positions.len(),
        )?)?);
    }
    Ok(result)
}

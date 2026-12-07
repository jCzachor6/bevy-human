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
    })
}

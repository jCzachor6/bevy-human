use crate::{
    ToolError, ToolResult,
    ports::{HumanResolver, RecipeReader},
    reports::{AnimationReport, GenerationReport, PartReport, PoseReport, RigReport},
    requests::BuildRequest,
};
use human_core::{
    animation::adapt_clip,
    build,
    deform::{logical_position_digest, visible_body_minimum_y},
    recipe::RootMotion,
    rig::{bind_pose_max_error_for, gpu4_weights},
};

pub fn generate(
    request: &BuildRequest,
    recipes: &impl RecipeReader,
    resolver: &impl HumanResolver,
) -> ToolResult<GenerationReport> {
    let prepared = super::prepare(request, recipes, resolver)?;
    let resolved = &prepared.human;
    let generated = build::generate(resolved)?;
    let animation_settings = resolved.recipe.recipe().pose.animation.as_ref();
    let animation = match (generated.rig.as_ref(), resolved.clip.as_deref()) {
        (Some(fitted), Some(clip)) => {
            let profile = &resolved
                .rig
                .as_ref()
                .ok_or(ToolError::MissingRigProfile)?
                .profile;
            let adapted = adapt_clip(profile, clip, fitted)?;
            let time = animation_settings.map_or(0.0, |animation| animation.time_seconds as f32);
            let sample = adapted.sample(time);
            Some(AnimationReport {
                id: adapted.id,
                source_name: adapted.source_name,
                variant: adapted.variant,
                duration: adapted.duration,
                samples: adapted.samples.len(),
                adapter_version: adapted.adapter_version,
                sample_finite: sample.local.iter().all(|local| local.is_valid()),
                root_motion: animation_settings.map_or(RootMotion::InPlace, |a| a.root_motion),
            })
        }
        _ => None,
    };
    let visible_min_y = visible_body_minimum_y(
        &generated.logical_positions,
        &resolved.model.visible_body_vertices,
        &resolved.body.as_ref().ok_or(ToolError::MissingBody)?.ranges,
    )?;
    let rig = if let Some(rig) = &generated.rig {
        let gpu4 = gpu4_weights(&rig.weights)?;
        Some(RigReport {
            id: rig.id.clone(),
            skinning: resolved
                .recipe
                .recipe()
                .rig
                .as_ref()
                .map(|rig| rig.skinning),
            joints: rig.bones.len(),
            canonical_joints: rig.canonical_joints,
            source_bones: rig.source_to_target.len(),
            bind_pose_max_error: bind_pose_max_error_for(rig, &generated.logical_positions)?,
            gpu4_max_discarded_weight: gpu4.max_discarded(),
            gpu4_total_discarded_weight: gpu4.total_discarded(),
            attachment_skin_vertices: generated
                .attachments
                .iter()
                .map(|p| p.skin_weights.len())
                .sum(),
        })
    } else {
        None
    };
    Ok(GenerationReport {
        recipe: request.recipe.clone(),
        logical_vertices: generated.logical_positions.len(),
        render_vertices: generated.body.positions.len(),
        triangles: generated.body.indices.len() / 3,
        attachments: generated
            .attachments
            .iter()
            .map(|part| PartReport {
                asset: part.asset.clone(),
                vertices: part.geometry.positions.len(),
                triangles: part.geometry.indices.len() / 3,
                material: part.material.clone(),
                skin_vertices: part.skin_weights.len(),
            })
            .collect(),
        masked_body_triangles: generated.masked_body_indices.len() / 3,
        rig,
        pose: generated.pose.as_ref().map(|pose| PoseReport {
            body_bones: pose.base_local.len(),
            face_bones: pose.face.mask.len(),
        }),
        animation,
        bounds: generated.rest_bounds,
        visible_min_y,
        positions_finite: generated
            .logical_positions
            .iter()
            .chain(&generated.body.positions)
            .chain(&generated.body.normals)
            .all(|value| value.is_finite()),
        position_digest: logical_position_digest(&generated.logical_positions),
        diagnostics: generated.diagnostics,
    })
}

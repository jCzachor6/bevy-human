use crate::{
    ToolError, ToolResult,
    ports::{ClipSource, HumanResolver, RecipeReader},
    reports::{AnimationSuiteReport, AnimationVariantReport, PoseUnitsReport},
    requests::BuildRequest,
};
use human_core::{
    animation::{ANIMATION_ADAPTER_VERSION, ClipVariant, adapt_clip},
    build,
    rig::UAL1_JOINT_COUNT,
};

pub fn animation_suite(
    request: &BuildRequest,
    recipes: &impl RecipeReader,
    resolver: &impl HumanResolver,
) -> ToolResult<AnimationSuiteReport> {
    let prepared = super::prepare(request, recipes, resolver)?;
    let generated = build::generate(&prepared.human)?;
    let fitted = generated.rig.as_ref().ok_or(ToolError::MissingFittedRig)?;
    let profile = &prepared
        .human
        .rig
        .as_ref()
        .ok_or(ToolError::MissingSourceRig)?
        .profile;
    let mut variants = Vec::new();
    for variant in [ClipVariant::InPlace, ClipVariant::RootMotion] {
        let mut report = AnimationVariantReport {
            variant,
            cases: 0,
            min_duration: f32::INFINITY,
            max_duration: 0.0,
            max_samples: 0,
        };
        for source in prepared.clips.clips(variant)? {
            let adapted = adapt_clip(profile, &source?, fitted)?;
            report.min_duration = report.min_duration.min(adapted.duration);
            report.max_duration = report.max_duration.max(adapted.duration);
            report.max_samples = report.max_samples.max(adapted.samples.len());
            for time in [
                0.0,
                adapted.duration * 0.25,
                adapted.duration * 0.5,
                adapted.duration * 0.75,
                adapted.duration,
            ] {
                let sample = adapted.sample(time);
                if sample.local.len() != UAL1_JOINT_COUNT
                    || !sample.local.iter().all(|local| local.is_valid())
                {
                    return Err(ToolError::InvalidAnimationSample {
                        clip: adapted.id,
                        time,
                    });
                }
            }
            report.cases += 1;
        }
        variants.push(report);
    }
    Ok(AnimationSuiteReport {
        recipe: request.recipe.clone(),
        variants,
        pose_units: prepared.human.pose.as_ref().map(|library| PoseUnitsReport {
            body: library.body.len(),
            face: library.face.len(),
        }),
        adapter_version: ANIMATION_ADAPTER_VERSION,
    })
}

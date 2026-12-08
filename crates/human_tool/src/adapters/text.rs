//! Stable CLI text layout. Reports remain usable without this adapter.
use crate::{ToolResult, reports::*};
use human_core::recipe::{RootMotion, Skinning};
use std::io::{self, Write};

pub fn write_json(value: &impl serde::Serialize, out: &mut impl Write) -> ToolResult<()> {
    writeln!(out, "{}", serde_json::to_string_pretty(value)?)?;
    Ok(())
}

pub fn write_import(report: &ImportReport, out: &mut impl Write) -> io::Result<()> {
    let package = &report.package;
    writeln!(
        out,
        "Imported {}@{}: {} assets, {} checked payloads",
        package.id, package.revision, package.assets, package.payloads
    )?;
    writeln!(
        out,
        "Report: {}",
        report.output.join("import-report.json").display()
    )?;
    writeln!(out, "Content: {}", package.content_digest)
}

pub fn write_package(report: &PackageReport, out: &mut impl Write) -> io::Result<()> {
    writeln!(
        out,
        "Valid package {}@{}: {} assets, {} checked payloads, content {}",
        report.id, report.revision, report.assets, report.payloads, report.content_digest
    )
}

pub fn write_validation(report: &ValidationReport, out: &mut impl Write) -> io::Result<()> {
    match report.resolved_packages {
        Some(count) => writeln!(
            out,
            "Valid recipe contract and {} resolved packages: {}",
            count,
            report.recipe.display()
        )?,
        None => writeln!(
            out,
            "Valid native recipe contract: {} (package references were not resolved)",
            report.recipe.display()
        )?,
    }
    writeln!(
        out,
        "Contract-only checks do not qualify runtime features or GPU hardware."
    )
}

pub fn write_generation(report: &GenerationReport, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "logical_vertices: {}", report.logical_vertices)?;
    writeln!(out, "render_vertices: {}", report.render_vertices)?;
    writeln!(out, "triangles: {}", report.triangles)?;
    writeln!(out, "attachments: {}", report.attachments.len())?;
    writeln!(
        out,
        "masked_body_triangles: {}",
        report.masked_body_triangles
    )?;
    for part in &report.attachments {
        writeln!(
            out,
            "part: {} vertices={} triangles={} material={} skin_vertices={}",
            part.asset, part.vertices, part.triangles, part.material, part.skin_vertices
        )?;
    }
    for diagnostic in &report.diagnostics {
        writeln!(out, "diagnostic: {diagnostic}")?;
    }
    if let Some(rig) = &report.rig {
        let skinning = match rig.skinning {
            Some(Skinning::CpuFull) => "cpu_full",
            Some(Skinning::Gpu4) => "gpu4",
            None => "",
        };
        writeln!(out, "rig: {}", rig.id)?;
        writeln!(out, "rig_skinning: {skinning}")?;
        writeln!(out, "rig_joints: {}", rig.joints)?;
        writeln!(out, "rig_canonical_joints: {}", rig.canonical_joints)?;
        writeln!(out, "rig_source_bones: {}", rig.source_bones)?;
        writeln!(
            out,
            "rig_bind_pose_max_error: {:.9}",
            rig.bind_pose_max_error
        )?;
        writeln!(
            out,
            "rig_gpu4_max_discarded_weight: {:.9}",
            rig.gpu4_max_discarded_weight
        )?;
        writeln!(
            out,
            "rig_gpu4_total_discarded_weight: {:.9}",
            rig.gpu4_total_discarded_weight
        )?;
        writeln!(
            out,
            "rig_attachment_skin_vertices: {}",
            rig.attachment_skin_vertices
        )?;
    }
    if let Some(pose) = &report.pose {
        writeln!(out, "pose_body_bones: {}", pose.body_bones)?;
        writeln!(out, "pose_face_bones: {}", pose.face_bones)?;
    }
    if let Some(animation) = &report.animation {
        writeln!(out, "animation: {}", animation.id)?;
        writeln!(out, "animation_source_name: {}", animation.source_name)?;
        writeln!(out, "animation_variant: {}", animation.variant.as_str())?;
        writeln!(out, "animation_duration: {:.6}", animation.duration)?;
        writeln!(out, "animation_samples: {}", animation.samples)?;
        writeln!(out, "animation_static_translation_policy: fitted_rest")?;
        writeln!(
            out,
            "animation_adapter_version: {}",
            animation.adapter_version
        )?;
        writeln!(out, "animation_sample_finite: {}", animation.sample_finite)?;
        let root_motion = match animation.root_motion {
            RootMotion::Preserve => "preserve",
            RootMotion::Extract => "extract",
            RootMotion::InPlace => "in_place",
        };
        writeln!(out, "animation_root_motion: {root_motion}")?;
    }
    let bounds = report.bounds;
    writeln!(
        out,
        "bounds_min: {} {} {}",
        bounds.min.x, bounds.min.y, bounds.min.z
    )?;
    writeln!(
        out,
        "bounds_max: {} {} {}",
        bounds.max.x, bounds.max.y, bounds.max.z
    )?;
    writeln!(
        out,
        "bounds_finite: {}",
        bounds.min.is_finite() && bounds.max.is_finite()
    )?;
    writeln!(
        out,
        "bounds_nonempty: {}",
        bounds.min.cmplt(bounds.max).any()
    )?;
    writeln!(out, "visible_min_y: {}", report.visible_min_y)?;
    writeln!(out, "positions_finite: {}", report.positions_finite)?;
    writeln!(out, "position_digest: {}", report.position_digest)?;
    writeln!(out, "recipe: {}", report.recipe.display())
}

pub fn write_animation_suite(
    report: &AnimationSuiteReport,
    out: &mut impl Write,
) -> io::Result<()> {
    for variant in &report.variants {
        writeln!(
            out,
            "animation_variant: {} cases={} duration={:.3}..{:.3}s max_samples={}",
            variant.variant.as_str(),
            variant.cases,
            variant.min_duration,
            variant.max_duration,
            variant.max_samples
        )?;
    }
    writeln!(out, "animation_cases: {}", report.cases())?;
    if let Some(pose) = &report.pose_units {
        writeln!(out, "pose_units: body={} face={}", pose.body, pose.face)?;
    }
    writeln!(out, "animation_adapter_version: {}", report.adapter_version)?;
    writeln!(out, "recipe: {}", report.recipe.display())
}

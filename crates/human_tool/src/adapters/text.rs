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
        let root_motion = root_motion(animation.root_motion);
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

pub fn write_bake(
    report: &BakeReport,
    output: &std::path::Path,
    out: &mut impl Write,
) -> io::Result<()> {
    writeln!(out, "baked_artifact_version: {}", report.artifact_version)?;
    writeln!(out, "bytes: {}", report.bytes)?;
    writeln!(out, "build_key: {}", report.build_key)?;
    writeln!(
        out,
        "meshes: {} vertices={} triangles={}",
        report.meshes, report.vertices, report.triangles
    )?;
    match &report.rig {
        Some(rig) => writeln!(
            out,
            "rig: {} joints={} influences={} max_per_vertex={} signature={}",
            rig.id, rig.joints, rig.influences, rig.max_influences, rig.signature
        )?,
        None => writeln!(out, "rig: none")?,
    }
    for lock in &report.packages {
        writeln!(
            out,
            "package: {}@{} content={}",
            lock.package, lock.revision, lock.digest
        )?;
    }
    writeln!(out, "notices: {}", report.notices)?;
    writeln!(out, "recipe: {}", report.recipe.display())?;
    writeln!(out, "output: {}", output.display())
}

pub fn write_glb(
    report: &GlbReport,
    output: &std::path::Path,
    out: &mut impl Write,
) -> io::Result<()> {
    let summary = &report.summary;
    writeln!(out, "bytes: {}", summary.bytes)?;
    writeln!(out, "build_key: {}", report.build_key)?;
    writeln!(
        out,
        "meshes: {} vertices={} triangles={}",
        summary.meshes, summary.vertices, summary.triangles
    )?;
    writeln!(
        out,
        "materials: {} textures={}",
        summary.materials, summary.textures
    )?;
    for name in &summary.skipped_empty_meshes {
        writeln!(out, "skipped_empty_mesh: {name}")?;
    }
    if summary.joints == 0 {
        writeln!(out, "skinning: none (static mesh)")?;
    } else {
        writeln!(
            out,
            "skinning: gpu4 joints={} max_discarded={:.6} total_discarded={:.6}",
            summary.joints, summary.gpu4_max_discarded_weight, summary.gpu4_total_discarded_weight
        )?;
    }
    writeln!(out, "animations: {}", summary.animations.len())?;
    // A complete library has 240 clips. Show names only for a small selection.
    if summary.animations.len() <= 8 {
        for (name, policy) in summary.animations.iter().zip(&report.root_motion) {
            writeln!(
                out,
                "animation: {name} root_motion={}",
                root_motion(*policy)
            )?;
        }
    }
    if !summary.animations.is_empty() {
        writeln!(out, "animation_adapter_version: {}", report.adapter_version)?;
    }
    writeln!(out, "recipe: {}", report.recipe.display())?;
    writeln!(out, "output: {}", output.display())
}

fn root_motion(policy: RootMotion) -> &'static str {
    match policy {
        RootMotion::Preserve => "preserve",
        RootMotion::Extract => "extract",
        RootMotion::InPlace => "in_place",
    }
}

pub fn write_mhm(
    output: &MhmOutput,
    recipe: &std::path::Path,
    report: &std::path::Path,
    out: &mut impl Write,
) -> io::Result<()> {
    let data = &output.report;
    writeln!(
        out,
        "mapped: {} normalized: {} unresolved: {} unsupported: {}",
        data.mapped.len(),
        data.normalized.len(),
        data.unresolved.len(),
        data.unsupported.len()
    )?;
    for line in &data.normalized {
        writeln!(out, "normalized: {line}")?;
    }
    for line in &data.unresolved {
        writeln!(out, "unresolved: {line}")?;
    }
    for line in &data.unsupported {
        writeln!(out, "unsupported: {line}")?;
    }
    writeln!(out, "complete: {}", data.complete)?;
    writeln!(
        out,
        "The recipe uses native generation rules. It does not reproduce the MakeHuman appearance."
    )?;
    writeln!(out, "recipe: {}", recipe.display())?;
    writeln!(out, "report: {}", report.display())
}

pub fn write_conversion(
    report: &ConvertReport,
    output: &std::path::Path,
    out: &mut impl Write,
) -> io::Result<()> {
    writeln!(out, "source_release: {}", report.from)?;
    for change in &report.changes {
        writeln!(out, "change: {change}")?;
    }
    writeln!(out, "changes: {}", report.changes.len())?;
    writeln!(out, "output: {}", output.display())
}

pub fn write_measure(
    report: &MeasureReport,
    host: &super::HostReport,
    out: &mut impl Write,
) -> io::Result<()> {
    writeln!(out, "recipe: {}", report.recipe.display())?;
    writeln!(out, "build_key: {}", report.build_key)?;
    writeln!(
        out,
        "host: {} / {} / {}",
        host.os, host.architecture, host.cpu
    )?;
    writeln!(out, "logical_cores: {}", host.logical_cores)?;
    writeln!(out, "tool_version: {}", host.tool_version)?;
    writeln!(out, "optimized_build: {}", report.optimized)?;
    writeln!(
        out,
        "meshes: {} vertices: {} triangles: {} joints: {} influences: {}",
        report.meshes, report.vertices, report.triangles, report.joints, report.influences
    )?;
    if let Some(clip) = &report.clip {
        writeln!(out, "clip: {clip}")?;
    }
    writeln!(
        out,
        "baked_bytes: {} glb_bytes: {}",
        report.baked_bytes, report.glb_bytes
    )?;
    writeln!(out, "first_resolve_ms: {:.2}", report.first_resolve_ms)?;
    writeln!(
        out,
        "{:<16} {:>5} {:>10} {:>10} {:>10}",
        "stage", "runs", "median_ms", "p95_ms", "max_ms"
    )?;
    for stage in &report.stages {
        writeln!(
            out,
            "{:<16} {:>5} {:>10.3} {:>10.3} {:>10.3}",
            stage.stage, stage.runs, stage.median_ms, stage.p95_ms, stage.max_ms
        )?;
    }
    if !report.optimized {
        writeln!(
            out,
            "This build has debug assertions. Use --release for performance data."
        )?;
    }
    Ok(())
}

pub fn write_schema_release(report: &SchemaReleaseReport, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "release: {}", report.version)?;
    match &report.previous {
        None => writeln!(
            out,
            "No previous release. This release establishes the schema baseline."
        ),
        Some(previous) => {
            writeln!(out, "previous_release: {previous}")?;
            writeln!(out, "schema_changed: {}", report.schema_changed)?;
            writeln!(out, "contract_changed: {}", report.contract_changed)?;
            writeln!(out, "The schema release rule is satisfied.")
        }
    }
}

//! Structured operation results. Text layout belongs to the output adapter.
use human_assets::export::glb::GlbSummary;
use human_core::export::SourceLock;
use human_core::{
    AssetId, ContentDigest, HumanError, PackageId,
    animation::ClipVariant,
    geometry::Bounds,
    recipe::{RootMotion, Skinning},
};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct PackageReport {
    pub id: PackageId,
    pub revision: String,
    pub assets: usize,
    pub payloads: usize,
    pub content_digest: ContentDigest,
}

#[derive(Clone, Debug)]
pub struct ImportReport {
    pub package: PackageReport,
    pub output: PathBuf,
}

#[derive(Clone, Debug)]
pub struct ValidationReport {
    pub recipe: PathBuf,
    pub resolved_packages: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct GenerationReport {
    pub recipe: PathBuf,
    pub logical_vertices: usize,
    pub render_vertices: usize,
    pub triangles: usize,
    pub attachments: Vec<PartReport>,
    pub masked_body_triangles: usize,
    pub diagnostics: Vec<HumanError>,
    pub rig: Option<RigReport>,
    pub pose: Option<PoseReport>,
    pub animation: Option<AnimationReport>,
    pub bounds: Bounds,
    pub visible_min_y: f32,
    pub positions_finite: bool,
    pub position_digest: ContentDigest,
}

#[derive(Clone, Debug)]
pub struct PartReport {
    pub asset: AssetId,
    pub vertices: usize,
    pub triangles: usize,
    pub material: AssetId,
    pub skin_vertices: usize,
}

#[derive(Clone, Debug)]
pub struct RigReport {
    pub id: AssetId,
    pub skinning: Option<Skinning>,
    pub joints: usize,
    pub canonical_joints: usize,
    pub source_bones: usize,
    pub bind_pose_max_error: f32,
    pub gpu4_max_discarded_weight: f32,
    pub gpu4_total_discarded_weight: f32,
    pub attachment_skin_vertices: usize,
}

#[derive(Clone, Debug)]
pub struct PoseReport {
    pub body_bones: usize,
    pub face_bones: usize,
}

#[derive(Clone, Debug)]
pub struct AnimationReport {
    pub id: AssetId,
    pub source_name: String,
    pub variant: ClipVariant,
    pub duration: f32,
    pub samples: usize,
    pub adapter_version: u32,
    pub sample_finite: bool,
    pub root_motion: RootMotion,
}

#[derive(Clone, Debug)]
pub struct AnimationSuiteReport {
    pub recipe: PathBuf,
    pub variants: Vec<AnimationVariantReport>,
    pub pose_units: Option<PoseUnitsReport>,
    pub adapter_version: u32,
}

impl AnimationSuiteReport {
    pub fn cases(&self) -> usize {
        self.variants.iter().map(|variant| variant.cases).sum()
    }
}

#[derive(Clone, Debug)]
pub struct AnimationVariantReport {
    pub variant: ClipVariant,
    pub cases: usize,
    pub min_duration: f32,
    pub max_duration: f32,
    pub max_samples: usize,
}

#[derive(Clone, Debug)]
pub struct PoseUnitsReport {
    pub body: usize,
    pub face: usize,
}

/// The guide image of one region of the painted skin, as a PNG file.
#[derive(Clone, Debug)]
pub struct GuideImage {
    /// The name of the image: the name of the region, with `-shape` for the image
    /// that shows the shape of the body.
    pub name: String,
    pub region: &'static str,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

/// A build output and the facts about it. The caller writes the bytes.
#[derive(Clone, Debug)]
pub struct Artifact<R> {
    pub bytes: Vec<u8>,
    pub report: R,
}

/// The facts about one exported reference body.
#[derive(Clone, Debug)]
pub struct ReferenceReport {
    pub model: AssetId,
    pub digest: ContentDigest,
    pub vertices: usize,
    pub groups: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug)]
pub struct BakeReport {
    pub recipe: PathBuf,
    pub artifact_version: u32,
    pub bytes: usize,
    pub build_key: ContentDigest,
    pub meshes: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub rig: Option<BakedRigReport>,
    pub packages: Vec<SourceLock>,
    pub notices: usize,
}

#[derive(Clone, Debug)]
pub struct BakedRigReport {
    pub id: AssetId,
    pub signature: ContentDigest,
    pub joints: usize,
    pub influences: usize,
    pub max_influences: usize,
}

#[derive(Clone, Debug)]
pub struct GlbReport {
    pub recipe: PathBuf,
    pub summary: GlbSummary,
    pub build_key: ContentDigest,
    /// Policy of each written clip, in file order.
    pub root_motion: Vec<RootMotion>,
    pub adapter_version: u32,
}

/// Result of a recipe conversion between releases.
#[derive(Clone, Debug)]
pub struct ConvertReport {
    pub from: String,
    pub recipe: String,
    /// One line for each field that the conversion changed.
    pub changes: Vec<String>,
}

/// Timing of one stage in milliseconds.
#[derive(Clone, Debug, serde::Serialize)]
pub struct StageTiming {
    pub stage: String,
    pub runs: usize,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct MeasureReport {
    pub recipe: PathBuf,
    pub build_key: ContentDigest,
    pub meshes: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub joints: usize,
    pub influences: usize,
    pub clip: Option<String>,
    pub baked_bytes: usize,
    pub glb_bytes: usize,
    /// First resolve of the process. It includes file reads that are not in memory yet.
    pub first_resolve_ms: f64,
    pub stages: Vec<StageTiming>,
    /// False for a build with debug assertions. Such timings are not performance data.
    pub optimized: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemaReleaseReport {
    pub version: String,
    pub previous: Option<String>,
    pub schema_changed: bool,
    pub contract_changed: bool,
}

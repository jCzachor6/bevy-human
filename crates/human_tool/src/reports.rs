//! Structured operation results. Text layout belongs to the output adapter.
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

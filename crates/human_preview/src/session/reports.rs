//! Plain data models for console and JSON reports. No Bevy types.
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;

/// Facts the console build report prints once the human is ready.
#[derive(Clone, Debug)]
pub struct BuildFacts {
    pub logical_vertices: usize,
    pub render_vertices: usize,
    pub triangles: usize,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub bounds_finite: bool,
    pub bounds_nonempty: bool,
    pub visible_min_y: f32,
    pub positions_finite: bool,
    pub position_digest: String,
    pub rig: Option<RigFacts>,
    pub animation: Option<AnimationFacts>,
}

#[derive(Clone, Debug)]
pub struct RigFacts {
    pub joints: usize,
    pub canonical_joints: usize,
    pub bind_pose_max_error: f32,
    pub gpu4_max_discarded_weight: f32,
    pub attachment_skin_vertices: usize,
}

#[derive(Clone, Debug)]
pub struct AnimationFacts {
    pub clip_id: String,
    pub variant: String,
    pub time: f32,
    pub duration: f32,
    pub root_motion: &'static str,
}

/// The JSON capture sidecar. Field order matches the serialized key order.
#[derive(Serialize)]
pub struct CaptureReport {
    pub release: &'static str,
    #[serde(rename = "recipe")]
    pub recipe_path: PathBuf,
    pub recipe_id: Value,
    pub recipe_digest: String,
    pub packages: Value,
    pub view: String,
    pub lighting: String,
    pub light_yaw: f32,
    pub lod: String,
    pub material_maps: bool,
    /// Samples per pixel of the camera.
    pub msaa: u32,
    /// The view of the hair material.
    pub hair_view: String,
    /// The hair of the recipe as it is built and drawn. `null` for a bare scalp.
    pub hair: Value,
    /// The beard of the recipe as it is built and drawn. `null` for a clean shaven face.
    pub beard: Value,
    pub gaze_target: Option<[f32; 3]>,
    pub blink_seed: Option<u32>,
    pub mode: String,
    pub selected_part: Option<String>,
    pub isolate: bool,
    pub rig: Value,
    pub animation: Value,
    pub animation_adapter_version: Value,
    pub skinning: Value,
    pub os: &'static str,
    pub build_profile: &'static str,
    pub adapter: Option<String>,
    pub backend: Option<String>,
    pub resolution: [u32; 2],
    pub build_key: String,
    pub position_digest: String,
    pub logical_vertices: Value,
    pub render_vertices: Value,
    pub triangles: Value,
    pub bounds: Value,
    pub material_warnings: Value,
    pub capture_target: &'static str,
    pub capture_attempts: u8,
    pub camera: Option<Value>,
}

use human_core::{
    AssetId, ContentDigest, Vec3,
    attachment::Cloth,
    garment::GarmentMaterial,
    geometry::{BaseModel, TargetSet},
    reach::Hold,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RenderTopology {
    pub render_to_logical: Vec<u32>,
    pub render_uvs: Vec<u32>,
    pub indices: Vec<u32>,
    pub triangle_polygons: Vec<u32>,
    pub logical_to_render: Vec<Vec<u32>>,
    pub normals: Vec<Vec3>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeometryMetadata {
    pub normal_policy: NormalPolicy,
    pub source_units_to_meters: f32,
    pub uv_v_flipped: bool,
    pub visible_groups: Vec<String>,
    pub geometry_ranges: BTreeMap<String, [u32; 2]>,
    pub joint_ranges: BTreeMap<String, JointRange>,
    pub smoothing: Vec<String>,
    pub materials: Vec<String>,
    /// Source vertex ranges, inclusive, that the import removed with their helper groups.
    /// The source vertices after a range have package IDs lower by its length.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_source_vertices: Vec<[u32; 2]>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointRange {
    pub start: u32,
    pub end: u32,
    pub display_radius_meters: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalPolicy {
    SmoothLogical,
    ObjGroups,
}
#[derive(Clone, Debug)]
pub struct ImportedModel {
    pub base: BaseModel,
    pub metadata: GeometryMetadata,
    pub render: RenderTopology,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DetailControl {
    pub id: String,
    pub source_name: String,
    pub negative: Option<String>,
    pub positive: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacroComponent {
    pub body_field: String,
    pub values: Vec<String>,
    pub knots: Vec<f32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacroEntry {
    pub label: String,
    pub components: Vec<u32>,
    pub target: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacroGroup {
    pub name: String,
    pub components: Vec<String>,
    pub entries: Vec<MacroEntry>,
    pub implicit_zero_combinations: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NativeControls {
    pub details: BTreeMap<String, DetailControl>,
    pub components: BTreeMap<String, MacroComponent>,
    pub groups: Vec<MacroGroup>,
}
#[derive(Clone, Debug)]
pub struct ImportedTargets {
    pub base_digest: ContentDigest,
    pub targets: TargetSet,
    pub controls: NativeControls,
    /// The grid of the source values. With a grid, the codec writes each delta component
    /// as a 16-bit count when the count gives the same `f32` again.
    pub grid: Option<TargetGrid>,
}

/// A target delta component is `(count as f32 / divisor as f32) * scale` in `f32`
/// arithmetic, with a 16-bit `count`. The quotient is the correctly rounded source
/// value with a fixed number of decimals, and `scale` converts the source unit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetGrid {
    pub divisor: u32,
    pub scale: f32,
}
impl TargetGrid {
    /// The divisor must be exact in `f32`, so that the quotient has one rounding only.
    pub fn is_valid(self) -> bool {
        (1..=1 << 24).contains(&self.divisor) && self.scale.is_finite() && self.scale > 0.0
    }
    pub fn value(self, count: i16) -> f32 {
        f32::from(count) / self.divisor as f32 * self.scale
    }
    /// The count that gives `value` with the same bits, if the grid has one.
    pub fn count(self, value: f32) -> Option<i16> {
        let n = (f64::from(value) / f64::from(self.scale) * f64::from(self.divisor)).round();
        if !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&n) {
            return None;
        }
        let count = n as i16;
        (self.value(count).to_bits() == value.to_bits()).then_some(count)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceBone {
    pub name: String,
    pub parent: Option<u32>,
    pub head: String,
    pub tail: String,
    pub rotation_plane: String,
    pub reference: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RawInfluence {
    pub bone: u32,
    pub weight: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LandmarksAndWeights {
    pub base_digest: ContentDigest,
    pub joints: BTreeMap<String, Vec<u32>>,
    pub planes: BTreeMap<String, Vec<String>>,
    pub bones: Vec<SourceBone>,
    pub weights: Vec<Vec<RawInfluence>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FitReference {
    pub vertices: [u32; 3],
    pub weights: [f32; 3],
    pub offset: Vec3,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScaleReference {
    pub vertices: [u32; 2],
    pub source_distance_meters: f32,
}
#[derive(Clone, Debug)]
pub struct ImportedAttachment {
    pub id: AssetId,
    pub source_uuid: String,
    pub base_digest: ContentDigest,
    pub mesh: ImportedModel,
    pub references: Vec<FitReference>,
    pub scale: [Option<ScaleReference>; 3],
    pub delete_vertices: Vec<u32>,
    pub z_depth: i32,
    pub material: AssetId,
    pub affine_sum_tolerance: f32,
    pub cloth: Option<Cloth>,
    /// How often the drawn surface is refined at full detail, from 0 to 2.
    pub subdivision: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NativeMaterial {
    pub id: AssetId,
    pub color_srgba: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub color_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha_cutoff: Option<f32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_normal_y: bool,
    /// The fabrics of a sewn garment. With it, the color and the normal texture hold the two
    /// images that `GarmentMaterial` describes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garment: Option<GarmentMaterial>,
    pub diagnostics: Vec<String>,
}
impl NativeMaterial {
    /// The package paths of all its images.
    pub fn textures(&self) -> impl Iterator<Item = &String> {
        [
            &self.color_texture,
            &self.normal_texture,
            &self.occlusion_texture,
        ]
        .into_iter()
        .flatten()
        .chain(self.garment.iter().flat_map(GarmentMaterial::shared))
    }
}
fn is_false(value: &bool) -> bool {
    !value
}

/// A checked declaration for a foreign model. The actual dependency is checked on resolution.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCompatibility {
    pub id: AssetId,
    pub digest: ContentDigest,
    pub logical_vertices: usize,
    pub decision: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UalNode {
    pub name: String,
    pub parent: Option<u32>,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}
#[derive(Clone, Debug)]
pub struct UalRig {
    pub source_digest: ContentDigest,
    pub nodes: Vec<UalNode>,
    pub scene_roots: Vec<u32>,
    pub joint_nodes: Vec<u32>,
    pub inverse_binds: Vec<[f32; 16]>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackProperty {
    Translation,
    Rotation,
    Scale,
}
impl TrackProperty {
    pub fn width(self) -> usize {
        if self == Self::Rotation { 4 } else { 3 }
    }
}
#[derive(Clone, Debug)]
pub struct AnimationTrack {
    pub node: u32,
    pub property: TrackProperty,
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}
#[derive(Clone, Debug)]
pub struct ImportedClip {
    pub id: AssetId,
    pub source_name: String,
    pub variant: String,
    pub source_digest: ContentDigest,
    pub duration: f32,
    pub tracks: Vec<AnimationTrack>,
    /// When the hands hold those of a partner, in a clip for two humans.
    pub holds: Vec<Hold>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedPoseChannel {
    pub bone: String,
    /// A quaternion as `xyzw`.
    #[serde(default = "no_turn", skip_serializing_if = "turns_nothing")]
    pub rotation: [f32; 4],
    /// Only a face unit moves a bone. In meters, on a face of the usual size.
    #[serde(default, skip_serializing_if = "moves_nothing")]
    pub translation: [f32; 3],
    /// Only a face unit changes the size of a bone.
    #[serde(default = "same_size", skip_serializing_if = "keeps_size")]
    pub scale: [f32; 3],
}
fn no_turn() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}
fn turns_nothing(rotation: &[f32; 4]) -> bool {
    *rotation == no_turn()
}
fn moves_nothing(translation: &[f32; 3]) -> bool {
    *translation == [0.0; 3]
}
fn same_size() -> [f32; 3] {
    [1.0; 3]
}
fn keeps_size(scale: &[f32; 3]) -> bool {
    *scale == same_size()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportedPoseUnit {
    pub id: String,
    pub group: String,
    pub min: f32,
    pub max: f32,
    #[serde(default)]
    pub positive: Vec<ImportedPoseChannel>,
    #[serde(default)]
    pub reverse: Vec<ImportedPoseChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<[f32; 3]>,
}
/// Channel rotations are model-space rotations relative to the fitted parent bone.
pub const POSE_BASIS_MODEL_DELTA: &str = "model_delta";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportedPoseSet {
    pub rig: AssetId,
    pub model: AssetId,
    /// The space of the channel rotations. A payload without this value comes
    /// from an older importer and must be imported again.
    #[serde(default)]
    pub basis: String,
    pub body: Vec<ImportedPoseUnit>,
    pub face: Vec<ImportedPoseUnit>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedExpression {
    pub id: AssetId,
    pub name: String,
    pub description: String,
    pub units: BTreeMap<String, f32>,
    /// The values at half of the weight, when they are not half of `units`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub half: BTreeMap<String, f32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceFile {
    pub root: String,
    pub path: String,
    pub bytes: u64,
    pub digest: ContentDigest,
    pub license: String,
    pub license_evidence: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provenance {
    pub importer: String,
    pub source_revision: Option<String>,
    pub inputs: Vec<SourceFile>,
    pub coordinate_policy: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub complete: bool,
    pub counts: BTreeMap<String, usize>,
    pub imported: Vec<String>,
    pub unsupported: Vec<String>,
    pub diagnostics: Vec<String>,
}

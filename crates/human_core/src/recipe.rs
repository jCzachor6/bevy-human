//! The complete authoring contract, including fields for later implementation stages.

pub(crate) mod parsing;

use crate::{AssetId, ContentDigest, HumanResult, PackageId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const GENERATION_PROFILE: &str = "human-default";
/// The ages that the model has data for: about 1, 10, 25 and 90 years.
pub const AGE_KNOTS: [f32; 4] = [0.0, 0.1875, 0.5, 1.0];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum RecipeFormat {
    #[default]
    #[serde(rename = "bevy-human")]
    BevyHuman,
}

fn default_id() -> String {
    "human".into()
}
fn default_profile() -> String {
    GENERATION_PROFILE.into()
}
fn half() -> f64 {
    0.5
}
fn third() -> f64 {
    1.0 / 3.0
}
fn one() -> f64 {
    1.0
}
fn white() -> [f64; 4] {
    [1.0; 4]
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HumanRecipe {
    pub format: RecipeFormat,
    #[serde(default = "default_id")]
    #[schemars(length(max = 128))]
    pub id: String,
    #[schemars(length(min = 1, max = 32))]
    pub packages: Vec<PackagePin>,
    pub model: AssetId,
    #[serde(default = "default_profile")]
    #[schemars(length(min = 1, max = 128))]
    pub profile: String,
    #[serde(default)]
    pub body: Body,
    #[serde(default)]
    #[schemars(extend("maxProperties" = 4096))]
    pub modifiers: BTreeMap<String, f64>,
    #[serde(default)]
    pub surface: Surface,
    #[serde(default)]
    #[schemars(length(max = 128))]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub face: Face,
    #[serde(default)]
    pub skin: Skin,
    /// Without it, the scalp is bare.
    // Serialization leaves out an absent object: a recipe without hair keeps its encoding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair: Option<Hair>,
    /// Without it, the face is clean shaven.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beard: Option<Beard>,
    /// Without it, the face wears no makeup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub makeup: Option<Makeup>,
    #[serde(default)]
    pub geometry: Geometry,
    #[serde(default)]
    pub rig: Option<Rig>,
    #[serde(default)]
    pub pose: Pose,
    #[serde(default)]
    pub physics: Physics,
    #[serde(default)]
    #[schemars(extend("maxProperties" = 256))]
    pub metadata: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackagePin {
    pub id: PackageId,
    #[schemars(length(min = 1, max = 128), regex(pattern = "^[A-Za-z0-9._-]+$"))]
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Body {
    #[schemars(range(min = 0.0, max = 1.0))]
    pub gender: f64,
    /// 0.5 is about 25 years and 1 is about 90. Below 0.5 the body blends with a child's:
    /// 0.1875 is about 10 years, and 0 is about 1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub age: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub muscle: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub weight: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub height: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub proportions: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub breast_size: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub breast_firmness: f64,
    pub phenotype: Phenotype,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            gender: half(),
            age: half(),
            muscle: half(),
            weight: half(),
            height: half(),
            proportions: half(),
            breast_size: half(),
            breast_firmness: half(),
            phenotype: Phenotype::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Phenotype {
    #[schemars(range(min = 0.0, max = 1.0))]
    pub african: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub asian: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub caucasian: f64,
}

impl Default for Phenotype {
    fn default() -> Self {
        Self {
            african: third(),
            asian: third(),
            caucasian: third(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Surface {
    pub material: Option<AssetId>,
    #[schemars(inner(range(min = 0.0, max = 1.0)))]
    pub tint_srgba: [f64; 4],
    #[schemars(range(min = 0.0, max = 1.0))]
    pub roughness: Option<f64>,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub metallic: Option<f64>,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            material: None,
            tint_srgba: white(),
            roughness: None,
            metallic: None,
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentSlot {
    Clothes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub slot: AttachmentSlot,
    pub asset: AssetId,
    #[serde(default)]
    pub material: Option<AssetId>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Dyes, wear and dirt. The images of the garment stay shared.
    // Serialization leaves out an empty object: a recipe without it keeps its encoding.
    #[serde(default, skip_serializing_if = "GarmentInputs::is_empty")]
    pub inputs: GarmentInputs,
}

/// The look of one garment. An absent value is the one of its material.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GarmentInputs {
    /// Dye of the first fabric as `#rrggbb`.
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub primary: Option<String>,
    /// Dye of the second fabric.
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub secondary: Option<String>,
    /// Dye of the third fabric: embroidery, thread and fittings.
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub trim: Option<String>,
    /// How much the garment is rubbed and faded: 0 is new.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub wear: Option<f64>,
    /// How soiled the garment is: 0 is clean.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub dirt: Option<f64>,
}

impl GarmentInputs {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The dyes with their names, in the order of the fabrics.
    pub fn dyes(&self) -> [(&'static str, Option<&str>); 3] {
        [
            ("primary", self.primary.as_deref()),
            ("secondary", self.secondary.as_deref()),
            ("trim", self.trim.as_deref()),
        ]
    }
}

/// Eyes, eyelashes, eyebrows, teeth and tongue that this project builds and paints
/// itself. Each part is drawn for the right side of the face and mirrored to the left side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Face {
    /// Seed of each part that has no seed of its own.
    pub seed: u32,
    pub eyes: FacePart,
    pub lashes: FacePart,
    pub eyebrows: FacePart,
    pub teeth: FacePart,
    pub tongue: FacePart,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FacePart {
    pub enabled: bool,
    pub seed: Option<u32>,
    /// Values for the inputs of the part. An absent input is rolled from the seed.
    /// `human_core::face::FaceKind::inputs` gives the names and the ranges.
    #[schemars(extend("maxProperties" = 8))]
    pub inputs: BTreeMap<String, FaceInput>,
}

impl Default for FacePart {
    fn default() -> Self {
        Self {
            enabled: true,
            seed: None,
            inputs: BTreeMap::new(),
        }
    }
}

/// The painted skin of the body: a base and layers over it, each drawn by programs of
/// this project. The body has it when `surface.material` is absent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Skin {
    /// Seed of the skin and of each layer that has no seed of its own. The default is
    /// the seed of the face.
    pub seed: Option<u32>,
    /// Values for the inputs of the skin. An absent input is rolled from the seed.
    /// `human_core::skin::INPUTS` gives the names.
    #[schemars(extend("maxProperties" = 8))]
    pub inputs: BTreeMap<String, FaceInput>,
    /// The layers over the base, by name. A layer that is not here is on, with the seed
    /// of the skin. `human_core::skin::LAYERS` gives the names.
    #[schemars(extend("maxProperties" = 16))]
    pub layers: BTreeMap<String, SkinLayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SkinLayer {
    pub enabled: bool,
    pub seed: Option<u32>,
    /// Values for the inputs of the layer. An absent input is rolled from the seed.
    #[schemars(extend("maxProperties" = 8))]
    pub inputs: BTreeMap<String, FaceInput>,
}

impl Default for SkinLayer {
    fn default() -> Self {
        Self {
            enabled: true,
            seed: None,
            inputs: BTreeMap::new(),
        }
    }
}

/// Makeup over the painted skin, each part drawn by programs of this project. A part that is
/// not here is not worn. `human_core::makeup::LAYERS` gives the inputs of each part.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Makeup {
    /// Seed of each part that has no seed of its own. The default is the seed of the skin.
    pub seed: Option<u32>,
    /// Shades on the upper lid, in its crease and at the outer corner of the eye.
    pub eyeshadow: Option<SkinLayer>,
    /// A dark line along the lashes, with or without a wing.
    pub eyeliner: Option<SkinLayer>,
    /// Colour on the red of the lips, matt or glossy.
    pub lipstick: Option<SkinLayer>,
}

/// Scalp hair that this project generates from its own programs. The style, seed, length,
/// density and curl give the shape. The tint, gray and motion do not change it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hair {
    pub style: HairStyle,
    /// Seed of the shape and of the strands. The default is the seed of the face.
    #[serde(default)]
    pub seed: Option<u32>,
    /// Scale of the length of the locks.
    #[serde(default = "one")]
    #[schemars(range(min = 0.7, max = 1.3))]
    pub length: f64,
    /// Scale of the number of locks and strands.
    #[serde(default = "one")]
    #[schemars(range(min = 0.6, max = 1.4))]
    pub density: f64,
    /// How tightly the locks curl. The default is the curl of the style.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub curl: Option<f64>,
    /// Colour of the hair as `#rrggbb`. The default is a colour that the generator picks.
    #[serde(default)]
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub tint: Option<String>,
    /// Fraction of gray strands.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub gray: f64,
    /// Request moving hair. It requires a rig.
    #[serde(default)]
    pub motion: bool,
}

/// Facial hair, with the same settings as the hair of the scalp and styles of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Beard {
    pub style: BeardStyle,
    /// Seed of the shape and of the hairs. The default is the seed of the face.
    #[serde(default)]
    pub seed: Option<u32>,
    /// Scale of the length of the hairs.
    #[serde(default = "one")]
    #[schemars(range(min = 0.7, max = 1.3))]
    pub length: f64,
    /// Scale of the number of hairs.
    #[serde(default = "one")]
    #[schemars(range(min = 0.6, max = 1.4))]
    pub density: f64,
    /// How much the hairs curl. The default is the curl of the style.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub curl: Option<f64>,
    /// Colour of the beard as `#rrggbb`. The default is the colour of the hair.
    #[serde(default)]
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub tint: Option<String>,
    /// Fraction of gray hairs. The default is that of the hair.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub gray: Option<f64>,
    /// Request a moving beard. It requires a rig. Only a long one moves.
    #[serde(default)]
    pub motion: bool,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum BeardStyle {
    Stubble,
    ShortBeard,
    FullBeard,
    LongBeard,
    Moustache,
    Goatee,
}

impl BeardStyle {
    pub const ALL: [Self; 6] = [
        Self::Stubble,
        Self::ShortBeard,
        Self::FullBeard,
        Self::LongBeard,
        Self::Moustache,
        Self::Goatee,
    ];

    /// The name in a recipe.
    pub fn name(self) -> &'static str {
        match self {
            Self::Stubble => "stubble",
            Self::ShortBeard => "short_beard",
            Self::FullBeard => "full_beard",
            Self::LongBeard => "long_beard",
            Self::Moustache => "moustache",
            Self::Goatee => "goatee",
        }
    }

    /// The curl of a recipe that gives none.
    pub fn default_curl(self) -> f64 {
        match self {
            Self::Stubble => 0.0,
            Self::ShortBeard | Self::Moustache | Self::Goatee => 0.1,
            Self::FullBeard => 0.2,
            Self::LongBeard => 0.3,
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum HairStyle {
    LooseWaves,
    TexturedCrop,
    WovenBraid,
    TiedTail,
    TightCoils,
    LowKnot,
    HalfTail,
}

impl HairStyle {
    pub const ALL: [Self; 7] = [
        Self::LooseWaves,
        Self::TexturedCrop,
        Self::WovenBraid,
        Self::TiedTail,
        Self::TightCoils,
        Self::LowKnot,
        Self::HalfTail,
    ];

    /// The name in a recipe.
    pub fn name(self) -> &'static str {
        match self {
            Self::LooseWaves => "loose_waves",
            Self::TexturedCrop => "textured_crop",
            Self::WovenBraid => "woven_braid",
            Self::TiedTail => "tied_tail",
            Self::TightCoils => "tight_coils",
            Self::LowKnot => "low_knot",
            Self::HalfTail => "half_tail",
        }
    }

    /// The curl of a recipe that gives none.
    pub fn default_curl(self) -> f64 {
        match self {
            Self::LooseWaves => 0.35,
            Self::TexturedCrop => 0.20,
            Self::WovenBraid => 0.25,
            Self::TiedTail | Self::LowKnot => 0.30,
            Self::TightCoils => 0.85,
            Self::HalfTail => 0.35,
        }
    }
}

/// A number, or a colour as `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FaceInput {
    Number(f64),
    Color(#[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))] String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Feet,
    Source,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Geometry {
    pub origin: Origin,
    pub proxy: Option<AssetId>,
    /// How often the surface of the body is refined at full detail: each step makes four
    /// polygons of one. A proxy replaces the body as it is.
    #[schemars(range(min = 0, max = 2))]
    pub subdivision: u8,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            origin: Origin::default(),
            proxy: None,
            subdivision: 1,
        }
    }
}

impl Geometry {
    /// The level of the body surface that a build makes. A body behind a proxy is not drawn.
    pub(crate) fn body_level(&self) -> u8 {
        if self.proxy.is_some() {
            0
        } else {
            self.subdivision
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Skinning {
    #[default]
    CpuFull,
    Gpu4,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rig {
    pub asset: AssetId,
    #[serde(default)]
    pub skinning: Skinning,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Pose {
    #[schemars(extend("maxProperties" = 4096))]
    pub body_units: BTreeMap<String, f64>,
    #[schemars(extend("maxProperties" = 4096))]
    pub face_units: BTreeMap<String, f64>,
    pub expression: Option<Expression>,
    pub animation: Option<Animation>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    pub asset: AssetId,
    #[serde(default = "one")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub weight: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RootMotion {
    #[default]
    InPlace,
    Preserve,
    Extract,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Animation {
    pub asset: AssetId,
    #[serde(default)]
    #[schemars(range(min = 0.0))]
    pub time_seconds: f64,
    #[serde(default = "one")]
    #[schemars(range(min = 0.0))]
    pub speed: f64,
    #[serde(default = "yes", rename = "loop")]
    pub looping: bool,
    #[serde(default)]
    pub root_motion: RootMotion,
}

/// Runtime simulation requests. They do not change the rest geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Physics {
    pub cloth: ClothPhysics,
    pub jelly: JellyPhysics,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ClothPhysics {
    pub enabled: bool,
}

/// The soft parts of an adult body follow its movement a little late: more on a heavy human, and
/// nearly nothing on a lean one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct JellyPhysics {
    /// 1 is natural, and 0 is none.
    #[schemars(range(min = 0.0, max = 2.0))]
    pub strength: f64,
}

impl Default for JellyPhysics {
    fn default() -> Self {
        Self { strength: 1.0 }
    }
}

/// Hard caps for untrusted recipes. Callers may select smaller limits.
#[derive(Clone, Debug)]
pub struct RecipeLimits {
    pub bytes: usize,
    pub depth: usize,
    pub entries: usize,
    pub metadata_bytes: usize,
}

impl Default for RecipeLimits {
    fn default() -> Self {
        Self {
            bytes: 1_048_576,
            depth: 32,
            entries: 16_384,
            metadata_bytes: 16_384,
        }
    }
}

/// A checked recipe with normalized rounding and explicit defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedRecipe(HumanRecipe);

impl ValidatedRecipe {
    pub(crate) fn new(recipe: HumanRecipe) -> Self {
        Self(recipe)
    }
    pub fn recipe(&self) -> &HumanRecipe {
        &self.0
    }
    pub fn into_recipe(self) -> HumanRecipe {
        self.0
    }

    /// Sorted UTF-8 keys, compact JSON, serde_json finite-number encoding, and no negative zero.
    /// Arrays keep their author order. This encoding is native to this project, not RFC 8785.
    pub fn canonical_json(&self) -> HumanResult<String> {
        canonical(&self.0)
    }

    /// The deformed body before rigging, coverage and proxy selection.
    pub(crate) fn body_key(
        &self,
        model: &crate::catalog::ModelEntry,
        source: Option<ContentDigest>,
    ) -> HumanResult<ContentDigest> {
        let r = self.recipe();
        let mut modifiers = r.modifiers.clone();
        for (id, spec) in &model.controls {
            if spec.kind != crate::catalog::ControlKind::BodyMacro {
                modifiers.entry(id.clone()).or_insert(spec.range.default);
            }
        }
        let text = canonical(&(
            crate::build::GEOMETRY_CACHE_VERSION,
            &r.model,
            model.digest,
            source,
            &r.profile,
            &r.body,
            modifiers,
            r.geometry.origin,
            r.geometry.body_level(),
        ))?;
        Ok(ContentDigest::of(text.as_bytes()))
    }

    /// Rest geometry inputs only. Brows, lashes and hair use their effective seeds
    /// and shapes. Colours, other paint settings, hair motion and playback do not affect it.
    /// Catalog defaults and package digests are added by the resolved build key.
    pub fn geometry_digest(&self) -> HumanResult<ContentDigest> {
        let mut value = serde_json::to_value(&self.0).map_err(serialization_error)?;
        let object = value.as_object_mut().expect("recipe object");
        for key in [
            "id", "metadata", "surface", "skin", "makeup", "pose", "physics",
        ] {
            object.remove(key);
        }
        // Keep the enabled flags and the same resolved shapes as the fitter.
        let resolved = crate::face::resolved(&self.0);
        let face = object["face"].as_object_mut().expect("face object");
        face.remove("seed");
        for kind in crate::face::FaceKind::ALL {
            let part = face
                .get_mut(kind.name())
                .and_then(|v| v.as_object_mut())
                .expect("face part object");
            part.remove("seed");
            part.remove("inputs");
            if kind.part(&resolved).enabled
                && let Some((seed, shape)) = kind.shape(&resolved)
            {
                part.insert("seed".into(), seed.into());
                for (key, value) in shape {
                    part.insert(key.into(), value.into());
                }
            }
        }
        for attachment in object["attachments"]
            .as_array_mut()
            .expect("attachments array")
        {
            let attachment = attachment.as_object_mut().expect("attachment object");
            attachment.remove("material");
            attachment.remove("inputs");
        }
        // An absent object leaves the digest of a bare scalp or face unchanged.
        for kind in crate::hair::HairKind::ALL {
            object.remove(kind.field());
            if let Some(hair) = self.hair_of(kind) {
                let shape = serde_json::to_value(hair.shape()).map_err(serialization_error)?;
                object.insert(kind.field().into(), shape);
            }
        }
        canonical(&value).map(|text| ContentDigest::of(text.as_bytes()))
    }
}

fn merge(value: &mut Value, patch: Value) {
    let Value::Object(patch) = patch else {
        *value = patch;
        return;
    };
    if !value.is_object() {
        *value = Value::Object(Default::default());
    }
    if let Value::Object(value) = value {
        for (key, patch) in patch {
            if patch.is_null() {
                value.remove(&key);
            } else {
                merge(value.entry(key).or_insert(Value::Null), patch);
            }
        }
    }
}

impl HumanRecipe {
    /// Compare all runtime inputs. Name and metadata are host data. A caller that
    /// shares work must still validate each distinct submission, including its size.
    pub fn same_build_inputs(&self, other: &Self) -> bool {
        let Self {
            id: _,
            metadata: _,
            format,
            packages,
            model,
            profile,
            body,
            modifiers,
            surface,
            attachments,
            face,
            skin,
            hair,
            beard,
            makeup,
            geometry,
            rig,
            pose,
            physics,
        } = self;
        *format == other.format
            && *packages == other.packages
            && *model == other.model
            && *profile == other.profile
            && *body == other.body
            && *modifiers == other.modifiers
            && *surface == other.surface
            && *attachments == other.attachments
            && *face == other.face
            && *skin == other.skin
            && *hair == other.hair
            && *beard == other.beard
            && *makeup == other.makeup
            && *geometry == other.geometry
            && *rig == other.rig
            && *pose == other.pose
            && *physics == other.physics
    }

    pub fn from_json(text: &str) -> HumanResult<ValidatedRecipe> {
        Self::from_json_with_limits(text, &RecipeLimits::default())
    }

    /// This recipe with the values of a fragment: a part of a recipe as JSON, such as the bodies
    /// in `assets/humans/bodies`. An object of the fragment goes into the one of the recipe key by
    /// key, `null` removes a key, and every other value replaces that of the recipe (RFC 7396).
    pub fn with_fragment(&self, fragment: &str) -> HumanResult<ValidatedRecipe> {
        let limits = RecipeLimits::default();
        let mut recipe = serde_json::to_value(self).map_err(serialization_error)?;
        merge(&mut recipe, parsing::value(fragment, &limits)?);
        parsing::read(recipe)?.validate_with_limits(&limits)
    }

    pub fn from_json_with_limits(
        text: &str,
        limits: &RecipeLimits,
    ) -> HumanResult<ValidatedRecipe> {
        parsing::parse(text, limits)?.validate_with_limits(limits)
    }

    pub fn validate(self) -> HumanResult<ValidatedRecipe> {
        self.validate_with_limits(&RecipeLimits::default())
    }

    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }
}

fn serialization_error(error: serde_json::Error) -> crate::HumanError {
    crate::HumanError::new(crate::ErrorCode::HumanStructure, "", error.to_string())
}

/// Normalize numbers and colours to the values the painter receives.
pub(crate) fn paint_inputs(inputs: &BTreeMap<String, FaceInput>) -> BTreeMap<String, FaceInput> {
    inputs
        .iter()
        .map(|(name, value)| {
            (
                name.clone(),
                match value {
                    FaceInput::Number(n) => FaceInput::Number(f64::from(*n as f32)),
                    FaceInput::Color(text) => FaceInput::Color(text.to_ascii_lowercase()),
                },
            )
        })
        .collect()
}

pub(crate) fn canonical(value: &impl Serialize) -> HumanResult<String> {
    fn normalize(value: &mut Value) {
        match value {
            Value::Number(number) if number.as_f64() == Some(0.0) => *number = 0.into(),
            Value::Array(values) => values.iter_mut().for_each(normalize),
            Value::Object(object) => {
                object.sort_keys();
                object.values_mut().for_each(normalize);
            }
            _ => {}
        }
    }
    let mut value = serde_json::to_value(value).map_err(serialization_error)?;
    normalize(&mut value);
    // Explicit sorting remains stable if a host enables serde_json/preserve_order.
    serde_json::to_string(&value).map_err(serialization_error)
}

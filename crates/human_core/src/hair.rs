//! Scalp hair of a recipe after defaults, and the scalp that the hair supports. The
//! `bevy_human_hair` crate generates the hair.
use crate::{
    ContentDigest, ErrorCode, HumanError, HumanResult, ValidatedRecipe,
    face::parse_color,
    geometry::BaseModel,
    profile::hm08::BODY,
    recipe::{HairStyle, HumanRecipe},
};
use serde::Serialize;

/// The package ID of the hair. No package has it.
pub const PACKAGE: &str = "human.hair";

/// The topology of the body of `hm08`, as [`scalp_topology`] gives it: 18958 logical
/// vertices and 13378 body polygons. Its hexadecimal form is
/// `f4d50d0d91af95f9ab0d3d533f3dd75ca6f0b8b64f0c10e0bf7d59c0389b59c3`.
const HM08_SCALP: ContentDigest = ContentDigest([
    0xf4, 0xd5, 0x0d, 0x0d, 0x91, 0xaf, 0x95, 0xf9, 0xab, 0x0d, 0x3d, 0x53, 0x3f, 0x3d, 0xd7, 0x5c,
    0xa6, 0xf0, 0xb8, 0xb6, 0x4f, 0x0c, 0x10, 0xe0, 0xbf, 0x7d, 0x59, 0xc0, 0x38, 0x9b, 0x59, 0xc3,
]);

/// The hair of a recipe after defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct HairSpec {
    pub style: HairStyle,
    /// The seed of the hair, or of the face when the hair has none.
    pub seed: u32,
    pub length: f32,
    pub density: f32,
    /// The curl of the hair, or of its style when the hair has none.
    pub curl: f32,
    pub tint: Option<[u8; 3]>,
    pub gray: f32,
    pub motion: bool,
}

/// The inputs of the rest geometry of the hair. Colour and motion are not among them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct HairShape {
    pub style: HairStyle,
    pub seed: u32,
    pub length: f32,
    pub density: f32,
    pub curl: f32,
}

impl HairSpec {
    fn of(recipe: &HumanRecipe) -> Option<Self> {
        let hair = recipe.hair.as_ref()?;
        Some(Self {
            style: hair.style,
            seed: hair.seed.unwrap_or(recipe.face.seed),
            length: hair.length as f32,
            density: hair.density as f32,
            curl: hair.curl.unwrap_or(hair.style.default_curl()) as f32,
            tint: hair.tint.as_deref().and_then(parse_color),
            gray: hair.gray as f32,
            motion: hair.motion,
        })
    }

    pub fn shape(&self) -> HairShape {
        HairShape {
            style: self.style,
            seed: self.seed,
            length: self.length,
            density: self.density,
            curl: self.curl,
        }
    }
}

impl ValidatedRecipe {
    /// The hair after defaults, or `None` for a bare scalp.
    pub fn hair(&self) -> Option<HairSpec> {
        HairSpec::of(self.recipe())
    }
}

/// The identity of the topology that the scalp of the hair is made on: the number of
/// logical vertices and the logical vertex of each corner of each polygon of the body.
/// Positions and texture coordinates do not change it.
pub fn scalp_topology(model: &BaseModel) -> ContentDigest {
    let mut bytes = Vec::new();
    bytes.extend((model.logical_positions.len() as u32).to_le_bytes());
    for polygon in model.polygons.iter().filter(|p| p.group == BODY) {
        bytes.push(polygon.corners.len() as u8);
        for corner in &polygon.corners {
            bytes.extend(corner.logical_vertex.to_le_bytes());
        }
    }
    ContentDigest::of(&bytes)
}

/// Accept a model with the scalp of `hm08`, the only scalp of the hair.
pub fn check_scalp(model: &BaseModel) -> HumanResult<()> {
    if scalp_topology(model) == HM08_SCALP {
        Ok(())
    } else {
        Err(HumanError::new(
            ErrorCode::HumanIncompatibleAsset,
            "/hair",
            "the model has no supported scalp: hair needs the body topology of hm08",
        )
        .with_asset(&model.id))
    }
}

#![doc = include_str!("../README.md")]

use human_core::{
    ErrorCode, HumanError, HumanResult,
    face::FaceKind,
    recipe::{Face, FaceInput},
};
use std::{collections::BTreeMap, sync::OnceLock};

#[cfg(feature = "ips")]
mod ips;

/// One painted image: tight RGBA8 rows from the top, sRGB with straight alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl FaceImage {
    /// Encode the image as a PNG file.
    pub fn png(&self) -> HumanResult<Vec<u8>> {
        let failed =
            |error: png::EncodingError| failure(format!("cannot encode a face image: {error}"));
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(failed)?;
        writer.write_image_data(&self.rgba).map_err(failed)?;
        writer.finish().map_err(failed)?;
        Ok(bytes)
    }
}

/// Draws the image of one face part.
pub trait FacePainter: Send + Sync {
    fn paint(
        &self,
        kind: FaceKind,
        seed: u32,
        inputs: &BTreeMap<String, FaceInput>,
    ) -> HumanResult<FaceImage>;
}

static PAINTER: OnceLock<Box<dyn FacePainter>> = OnceLock::new();

/// Use this painter in place of the embedded runtime. It can be set one time, before
/// the first image is painted. Returns false if a painter was set before.
pub fn set_painter(painter: Box<dyn FacePainter>) -> bool {
    PAINTER.set(painter).is_ok()
}

/// The compiled Infinite Props program of one part. `human_core` contains the programs.
pub use human_core::face::program;

/// Paint one face part for a recipe.
pub fn paint(kind: FaceKind, face: &Face) -> HumanResult<FaceImage> {
    let part = kind.part(face);
    let seed = kind.seed(face);
    if let Some(painter) = PAINTER.get() {
        return painter.paint(kind, seed, &part.inputs);
    }
    #[cfg(feature = "ips")]
    {
        ips::paint(kind, seed, &part.inputs)
    }
    #[cfg(not(feature = "ips"))]
    {
        Err(HumanError::new(
            ErrorCode::HumanUnsupportedFeature,
            format!("/face/{}", kind.name()),
            "this build has no face painter: enable the `ips` feature or call set_painter",
        ))
    }
}

fn failure(message: String) -> HumanError {
    HumanError::new(ErrorCode::HumanInfrastructure, "/face", message)
}

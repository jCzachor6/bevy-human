#![doc = include_str!("../README.md")]

use human_core::{
    ContentDigest, ErrorCode, HumanError, HumanResult,
    face::{FaceKind, InputKind, parse_color, program_digest},
    recipe::{Face, FaceInput},
};
use std::{collections::BTreeMap, sync::OnceLock};

#[cfg(feature = "ips")]
mod ips;
mod maps;
pub mod skin;

pub use maps::{MapKind, MaterialMaps, Packed};

/// One run of a compiled Infinite Props program.
#[derive(Clone, Copy, Debug)]
pub struct PaintJob<'a> {
    /// The name of the program, for messages.
    pub name: &'a str,
    /// The compiled program.
    pub program: &'a [u8],
    /// The content digest of `program`. A painter can keep its loaded programs by it.
    pub digest: ContentDigest,
    pub seed: u32,
    /// The inputs that are set, by name. Each other input keeps the default of the program.
    pub inputs: &'a [(&'a str, PaintInput)],
    /// The mesh of a program that paints mesh regions: its triangles on the image, and
    /// the place of each on the canvas of its region.
    pub mesh: Option<&'a human_core::skin::mesh::RegionMesh>,
    /// Width and height of the image, in pixels. Without it the image has the size of
    /// the program.
    pub size: Option<(u32, u32)>,
}

/// The value of one program input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaintInput {
    /// Red, green, blue, alpha.
    Color([u8; 4]),
    Number(f32),
}

/// The images of one program run: tight RGBA8 rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Painted {
    pub width: u32,
    pub height: u32,
    /// The colour image: sRGB with straight alpha.
    pub rgba: Vec<u8>,
    /// The normal image of a program that has one, of the same size: red is x to the
    /// right, green is y up, blue is z to the viewer, and `(128, 128, 255)` is flat.
    pub normal: Option<Vec<u8>>,
    /// The material maps of a program that has them, at most one of each kind, each of
    /// the same size. See `MapKind` for the values.
    pub maps: Vec<(MapKind, Vec<u8>)>,
}

/// Runs compiled Infinite Props programs. Several threads call `run` at the same time.
pub trait Painter: Send + Sync {
    fn run(&self, job: &PaintJob<'_>) -> Result<Painted, String>;
}

/// The runtime that the feature `ips` embeds, as a painter. A host can wrap it, to time the
/// programs or to keep their images.
#[cfg(feature = "ips")]
#[derive(Clone, Copy, Debug, Default)]
pub struct EmbeddedPainter;

#[cfg(feature = "ips")]
impl Painter for EmbeddedPainter {
    fn run(&self, job: &PaintJob<'_>) -> Result<Painted, String> {
        ips::run(job)
    }
}

/// The version of the embedded runtime. Another version can paint other pixels, so it belongs to
/// the name of an image that a host keeps. Without the feature `ips` it is `[0, 0, 0]`.
pub fn runtime() -> [u32; 3] {
    #[cfg(feature = "ips")]
    return ips::version();
    #[cfg(not(feature = "ips"))]
    [0; 3]
}

static PAINTER: OnceLock<Box<dyn Painter>> = OnceLock::new();

/// Use this painter in place of the embedded runtime. It can be set one time, before
/// the first image is painted. Returns false if a painter was set before.
pub fn set_painter(painter: Box<dyn Painter>) -> bool {
    PAINTER.set(painter).is_ok()
}

/// Why a run gave no images.
enum Failure {
    /// The build has no runtime and the host gave no painter.
    #[cfg(not(feature = "ips"))]
    NoPainter,
    Run(String),
}

impl Failure {
    fn at(self, pointer: &str, name: &str) -> HumanError {
        match self {
            #[cfg(not(feature = "ips"))]
            Self::NoPainter => HumanError::new(
                ErrorCode::HumanUnsupportedFeature,
                pointer,
                "this build has no painter: enable the `ips` feature or call set_painter",
            ),
            Self::Run(message) => HumanError::new(
                ErrorCode::HumanInfrastructure,
                pointer,
                format!("the {name} program failed: {message}"),
            ),
        }
    }
}

/// Run one program with the painter of the host, or with the embedded runtime.
fn run(job: &PaintJob<'_>) -> Result<Painted, Failure> {
    let painted = if let Some(painter) = PAINTER.get() {
        painter.run(job).map_err(Failure::Run)?
    } else {
        #[cfg(feature = "ips")]
        {
            EmbeddedPainter.run(job).map_err(Failure::Run)?
        }
        #[cfg(not(feature = "ips"))]
        {
            return Err(Failure::NoPainter);
        }
    };
    let bytes = (painted.width as usize)
        .checked_mul(painted.height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|bytes| *bytes > 0);
    let sized = |image: &Vec<u8>| Some(image.len()) == bytes;
    if !sized(&painted.rgba)
        || !painted.normal.as_ref().is_none_or(sized)
        || !painted.maps.iter().all(|(_, map)| sized(map))
    {
        return Err(Failure::Run(
            "the painter returned an image of a wrong size".into(),
        ));
    }
    let mut kinds: Vec<MapKind> = painted.maps.iter().map(|(kind, _)| *kind).collect();
    kinds.sort();
    if kinds.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(Failure::Run(
            "the painter returned two maps of one kind".into(),
        ));
    }
    Ok(painted)
}

/// Run one compiled program outside a recipe, for offline baking of texture images.
/// The job names the program and gives its digest, seed and set inputs; each other
/// input keeps the default of the program. The error pointer is `/program/<name>`.
pub fn paint_program(job: &PaintJob<'_>) -> HumanResult<Painted> {
    let pointer = format!("/program/{}", job.name);
    run(job).map_err(|failure| failure.at(&pointer, job.name))
}

/// The mesh regions of a compiled program, by name, with the size of the canvas that it
/// paints each one on, in pixels. The error pointer is `/program/<name>`.
#[cfg(feature = "ips")]
pub fn program_regions(name: &str, bytes: &[u8]) -> HumanResult<Vec<(String, [u32; 2])>> {
    ips::regions(bytes).map_err(|reason| Failure::Run(reason).at(&format!("/program/{name}"), name))
}

/// Give the inputs of a recipe their kinds from the input table of the program.
/// `pointer` is the place of the `inputs` object in the recipe. A validated recipe has
/// only inputs of the table, with values of their kind. The checks here keep a
/// hand-made request from a silent fault.
fn typed_inputs<'a>(
    pointer: &str,
    table: &[(&'static str, InputKind)],
    inputs: &'a BTreeMap<String, FaceInput>,
) -> HumanResult<Vec<(&'a str, PaintInput)>> {
    inputs
        .iter()
        .map(|(name, value)| {
            let wrong = |code: ErrorCode, message: &str| {
                HumanError::new(code, format!("{pointer}/{name}"), message)
            };
            let (_, kind) = table
                .iter()
                .find(|(known, _)| known == name)
                .ok_or_else(|| {
                    wrong(
                        ErrorCode::HumanUnknownControl,
                        "the program has no such input",
                    )
                })?;
            let value = match (kind, value) {
                (InputKind::Color, FaceInput::Color(text)) => {
                    let [red, green, blue] = parse_color(text).ok_or_else(|| {
                        wrong(ErrorCode::HumanRange, "expected a colour as #rrggbb")
                    })?;
                    PaintInput::Color([red, green, blue, 255])
                }
                (InputKind::Number { min, max }, FaceInput::Number(number))
                    if (*min..=*max).contains(number) =>
                {
                    PaintInput::Number(*number as f32)
                }
                (InputKind::Color, _) => {
                    return Err(wrong(ErrorCode::HumanRange, "expected a colour as #rrggbb"));
                }
                (InputKind::Number { min, max }, _) => {
                    return Err(wrong(
                        ErrorCode::HumanRange,
                        &format!("expected a number from {min} to {max}"),
                    ));
                }
            };
            Ok((name.as_str(), value))
        })
        .collect()
}

/// One painted image: tight RGBA8 rows from the top, sRGB with straight alpha, and the
/// material maps of the part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Tangent-space normal pixels, in the same format as `Painted::normal`.
    pub normal: Option<Vec<u8>>,
    pub maps: MaterialMaps,
}

impl FaceImage {
    /// Encode the image as a PNG file.
    pub fn png(&self) -> HumanResult<Vec<u8>> {
        png(self.width, self.height, &self.rgba)
    }
}

/// Encode tight RGBA8 rows as a PNG file.
pub fn png(width: u32, height: u32, rgba: &[u8]) -> HumanResult<Vec<u8>> {
    let failed = |error: png::EncodingError| {
        HumanError::new(
            ErrorCode::HumanInfrastructure,
            "/face",
            format!("cannot encode a painted image: {error}"),
        )
    };
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(failed)?;
    writer.write_image_data(rgba).map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(bytes)
}

/// The compiled Infinite Props program of one part. `human_core` contains the programs.
pub use human_core::face::program;

/// Paint one face part for a recipe.
pub fn paint(kind: FaceKind, face: &Face) -> HumanResult<FaceImage> {
    let pointer = format!("/face/{}", kind.name());
    let mut inputs = typed_inputs(
        &format!("{pointer}/inputs"),
        kind.inputs(),
        &kind.part(face).inputs,
    )?;
    let painted = kind.painted_inputs();
    inputs.retain(|(name, _)| painted.iter().any(|(known, _)| known == name));
    let job = PaintJob {
        name: kind.name(),
        program: program(kind),
        digest: program_digest(kind),
        seed: kind.image_seed(face),
        inputs: &inputs,
        mesh: None,
        size: None,
    };
    let painted = run(&job).map_err(|failure| failure.at(&pointer, kind.name()))?;
    let pixels = painted.rgba.len() / 4;
    Ok(FaceImage {
        width: painted.width,
        height: painted.height,
        rgba: painted.rgba,
        normal: painted.normal,
        maps: MaterialMaps::pack(pixels, &painted.maps),
    })
}

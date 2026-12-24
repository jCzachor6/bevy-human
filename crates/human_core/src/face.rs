//! Eyes, eyelashes, eyebrows, teeth and tongue built in code on the fitted body.
//!
//! The eye helpers of the model give the center and the radius of each eye. The lashes grow on
//! the edges of the fitted lids and the brows on the skin above the eyes, each side on its own
//! anchors. Two helper strips supply the dental arches, and a separate helper the tongue. The
//! images of the eyes, the teeth and the tongue show the right half of the character from the
//! front, with the nose at the right edge.

pub mod eyebrows;
pub mod lashes;
mod lids;
pub mod strands;

use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::{BaseModel, Polygon, RenderGeometry},
    recipe::{Face, FaceInput, FacePart, HumanRecipe},
    rig::Influence,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// The package name of the parts and materials that this module makes.
pub const PACKAGE: &str = "human.face";
/// Iris radius in the eye image, as a part of the image width. `pupil.ips` draws an
/// iris of 256 pixels on a canvas of 1024.
pub const IRIS_UV_RADIUS: f32 = 256.0 / 1024.0;
/// The radius of the iris in meters. It is nearly the same in all people, but the eyeballs of hm08 have
/// from 27 mm in some East Asian faces to 32 mm.
const IRIS_RADIUS: f32 = 0.0059;
/// Angle from the gaze axis at the border of the eye image. The back of the eyeball shows it.
pub const EYE_IMAGE_ANGLE: f32 = 1.7;
/// How far the middle of the cornea stands out of the eyeball, in radii. The lids are thicker,
/// so a closed lid covers it.
pub const CORNEA_HEIGHT: f32 = 0.05;
/// The gum row and the row of the biting edge of the upper arch in the teeth image, as
/// a part of the image height. `teeth.ips` ends each upper crown at the row 60 of 128;
/// the edge is one row before that, where each crown is opaque. The lower arch is the
/// mirror image in the bottom half.
const TEETH_GUM_V: f32 = 0.02;
const TEETH_TIP_V: f32 = 59.0 / 128.0;
/// The biting face of a tooth shows the end of its crown again: this part of the
/// crown, measured from the biting edge.
const TEETH_FACE_V: f32 = 0.12;
/// The depth of the biting face, as a part of the distance from the biting edge to the
/// inner row of the helper: a thin edge for the incisors, a wide face for the molars.
const TEETH_FACE_FRONT: f32 = 0.2;
const TEETH_FACE_BACK: f32 = 0.7;
/// The lower front teeth pass behind the upper front teeth: their edge is above the
/// edge of the helper strip and nearer to the tongue. The two numbers are parts of
/// the height of the wall. Without this the lower lip hides the lower teeth of an
/// open mouth, because the two helper strips meet edge to edge below the lip line.
const TEETH_OVERBITE_UP: f32 = 0.17;
const TEETH_OVERBITE_IN: f32 = 0.07;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FaceKind {
    Eyes,
    Lashes,
    Eyebrows,
    Teeth,
    Tongue,
}

/// The value that a recipe can give to one input of a face part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputKind {
    /// A colour as `#rrggbb`.
    Color,
    /// A number in an inclusive range.
    Number { min: f64, max: f64 },
}

const fn number(min: f64, max: f64) -> InputKind {
    InputKind::Number { min, max }
}

// These tables agree with the inputs that the programs in `assets/ips` declare.
// A test of the `human_face` crate compares them.
const EYE_INPUTS: &[(&str, InputKind)] = &[
    ("iris", InputKind::Color),
    ("inner", InputKind::Color),
    ("pupil", number(0.15, 0.8)),
    ("limbus", number(0.0, 1.0)),
    ("redness", number(0.0, 1.0)),
];
// The first input of the lashes and the first two of the brows are those of their programs.
const LASH_INPUTS: &[(&str, InputKind)] = &[
    ("tint", InputKind::Color),
    ("length", number(0.5, 1.4)),
    ("fullness", number(0.5, 1.5)),
    ("lower", number(0.0, 1.5)),
];
const BROW_INPUTS: &[(&str, InputKind)] = &[
    ("tint", InputKind::Color),
    ("gray", number(0.0, 1.0)),
    ("thickness", number(0.5, 1.5)),
    ("arch", number(0.0, 1.5)),
    ("height", number(-1.0, 1.0)),
    ("fullness", number(0.5, 1.5)),
];
const TEETH_INPUTS: &[(&str, InputKind)] = &[("tint", InputKind::Color)];
const TONGUE_INPUTS: &[(&str, InputKind)] = &[("tint", InputKind::Color)];

/// The compiled Infinite Props program that paints one part. The sources are in
/// `assets/ips` of the repository; `scripts/build-ips.sh` compiles them. This crate
/// does not run a program: the crate `human_face` does.
pub fn program(kind: FaceKind) -> &'static [u8] {
    match kind {
        FaceKind::Eyes => include_bytes!("../programs/pupil.iprop"),
        FaceKind::Lashes => include_bytes!("../programs/lashes.iprop"),
        FaceKind::Eyebrows => include_bytes!("../programs/eyebrows.iprop"),
        FaceKind::Teeth => include_bytes!("../programs/teeth.iprop"),
        FaceKind::Tongue => include_bytes!("../programs/tongue.iprop"),
    }
}

/// The content digest of the compiled program of one part. It is part of the build
/// key of each human that has the part, as the content digest of each package is.
pub fn program_digest(kind: FaceKind) -> ContentDigest {
    static DIGESTS: OnceLock<[ContentDigest; 5]> = OnceLock::new();
    DIGESTS.get_or_init(|| FaceKind::ALL.map(|kind| ContentDigest::of(program(kind))))
        [kind as usize]
}

/// Identity of a painted image.
pub fn image_key(kind: FaceKind, face: &Face) -> HumanResult<ContentDigest> {
    let mut inputs = crate::recipe::paint_inputs(&kind.part(face).inputs);
    inputs.retain(|name, _| kind.painted_inputs().iter().any(|(known, _)| known == name));
    let text = crate::recipe::canonical(&(
        crate::build::PAINT_CACHE_VERSION,
        kind.name(),
        program_digest(kind),
        kind.image_seed(face),
        inputs,
    ))?;
    Ok(ContentDigest::of(text.as_bytes()))
}

/// The face of a recipe with the values that follow from its hair and its body: brows and
/// lashes in the colour of the hair, gray brows with gray hair, and the usual brows and lashes
/// of a man or a woman. What the recipe sets stays, except the shape of the brows: a recipe
/// measures it by the usual brows, and the result has the shape for the mesh.
pub fn resolved(recipe: &HumanRecipe) -> Face {
    let mut face = recipe.face.clone();
    let hair = recipe.hair.as_ref();
    let tint = hair
        .and_then(|hair| hair.tint.as_deref())
        .and_then(parse_color)
        .unwrap_or_else(|| crate::hair::default_tint(&recipe.face));
    // Brows and lashes are darker than light hair. Beside dark hair the eye sees no difference.
    let [r, g, b] = tint.map(|c| f64::from(c) / 255.0);
    let light = ((0.3 * r + 0.59 * g + 0.11 * b - 0.2) / 0.45).clamp(0.0, 1.0);
    let darker = |share: f64, black: f64| {
        let ink = [0.082, 0.055, 0.050];
        let [r, g, b] = [(r, 0), (g, 1), (b, 2)]
            .map(|(c, i)| ((c * share * (1.0 - black) + ink[i] * black) * 255.0).round() as u8);
        FaceInput::Color(format!("#{r:02x}{g:02x}{b:02x}"))
    };
    let male = recipe.body.gender;
    let between = |woman: f64, man: f64| woman + (man - woman) * male;
    // One face has fuller brows than the next one.
    let roll = strands::samples(FaceKind::Eyebrows.seed(&recipe.face), 0xb0);
    let vary = |i: usize, spread: f64| spread * (f64::from(roll[i] + roll[i + 1]) - 1.0);
    let brows = &mut face.eyebrows.inputs;
    // The brows turn gray later than the hair.
    let gray = hair.map_or(0.0, |hair| 0.7 * hair.gray.powf(1.5));
    for (name, value) in [
        ("tint", darker(1.0 - 0.36 * light, 0.0)),
        ("gray", FaceInput::Number(gray)),
    ] {
        brows.entry(name.into()).or_insert(value);
    }
    // The shape in a recipe is relative to the usual brows of the body: thin, high and arched for
    // a woman, and low and nearly straight for a man.
    let mut relative = |name: &str, usual: f64, own: f64, scale: bool| {
        let own = match brows.get(name) {
            Some(FaceInput::Number(value)) => *value,
            _ => own,
        };
        let value = if scale { usual * own } else { usual + own };
        brows.insert(name.into(), FaceInput::Number(value));
    };
    relative("thickness", between(0.55, 0.78), 1.0 + vary(0, 0.12), true);
    relative("arch", between(1.2, 0.5), 1.0 + vary(2, 0.2), true);
    relative("fullness", between(0.5, 0.85), 1.0 + vary(4, 0.1), true);
    relative("height", between(0.6, -0.15), vary(6, 0.2), false);
    // The lashes of a woman are long, dense and nearly black beside hair of any colour: from the
    // distance of a portrait they are the line that gives the eye its shape.
    let lash = darker(0.72 - 0.3 * light, 0.66 * (1.0 - male));
    for (name, value) in [
        ("tint", lash),
        ("length", FaceInput::Number(between(1.1, 0.78))),
        ("fullness", FaceInput::Number(between(1.2, 0.8))),
        ("lower", FaceInput::Number(between(0.8, 0.35))),
    ] {
        face.lashes.inputs.entry(name.into()).or_insert(value);
    }
    face
}

/// Read a colour as `#rrggbb`.
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut color = [0; 3];
    for (index, channel) in color.iter_mut().enumerate() {
        *channel = u8::from_str_radix(&digits[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(color)
}

impl FaceKind {
    pub const ALL: [Self; 5] = [
        Self::Eyes,
        Self::Lashes,
        Self::Eyebrows,
        Self::Teeth,
        Self::Tongue,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Eyes => "eyes",
            Self::Lashes => "lashes",
            Self::Eyebrows => "eyebrows",
            Self::Teeth => "teeth",
            Self::Tongue => "tongue",
        }
    }

    /// The identifier of the generated part.
    pub fn asset(self) -> AssetId {
        AssetId::new(format!("{PACKAGE}/parts/{}", self.name())).expect("constant identifier")
    }

    /// The identifier of the generated material. No package holds it.
    pub fn material(self) -> AssetId {
        AssetId::new(format!("{PACKAGE}/materials/{}", self.name())).expect("constant identifier")
    }

    pub fn from_material(id: &AssetId) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| &kind.material() == id)
    }

    pub fn part(self, face: &Face) -> &FacePart {
        match self {
            Self::Eyes => &face.eyes,
            Self::Lashes => &face.lashes,
            Self::Eyebrows => &face.eyebrows,
            Self::Teeth => &face.teeth,
            Self::Tongue => &face.tongue,
        }
    }

    /// The numbers and the seed that change the mesh of this part.
    pub fn shape(self, face: &Face) -> Option<(u32, Vec<(&'static str, f32)>)> {
        let values = match self {
            Self::Eyebrows => eyebrows::BrowShape::from_face(face).values(),
            Self::Lashes => lashes::LashShape::from_face(face).values(),
            _ => return None,
        };
        Some((self.seed(face), values))
    }

    /// Use the part seed or inherit the seed of the face.
    pub fn seed(self, face: &Face) -> u32 {
        self.part(face).seed.unwrap_or(face.seed)
    }

    /// The seed of the image. The brows and the lashes have one image for every seed: their
    /// variety is in the mesh.
    pub fn image_seed(self, face: &Face) -> u32 {
        match self {
            Self::Lashes | Self::Eyebrows => 0,
            _ => self.seed(face),
        }
    }

    /// The inputs of the program of this part. The mesh takes the others.
    pub fn painted_inputs(self) -> &'static [(&'static str, InputKind)] {
        match self {
            Self::Lashes => &LASH_INPUTS[..1],
            Self::Eyebrows => &BROW_INPUTS[..2],
            _ => self.inputs(),
        }
    }

    /// The inputs that a recipe can set for this part, by name. The others follow from the seed,
    /// or from the hair and the body: see [`resolved`].
    pub fn inputs(self) -> &'static [(&'static str, InputKind)] {
        match self {
            Self::Eyes => EYE_INPUTS,
            Self::Lashes => LASH_INPUTS,
            Self::Eyebrows => BROW_INPUTS,
            Self::Teeth => TEETH_INPUTS,
            Self::Tongue => TONGUE_INPUTS,
        }
    }
}

fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanIncompatibleAsset, "/face", message)
}

use crate::profile::hm08::{LOWER_TEETH, SIDES, TONGUE, UPPER_TEETH};

#[derive(Default)]
struct Surface {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    /// The body vertex each surface vertex takes its skin weights from.
    sources: Vec<u32>,
}

impl Surface {
    fn push(&mut self, position: Vec3, uv: Vec2, source: u32) -> u32 {
        self.positions.push(position);
        self.uvs.push(uv);
        self.sources.push(source);
        self.positions.len() as u32 - 1
    }

    /// Area-weighted normals of the vertices from `first` on.
    fn smooth(&mut self, first: usize) {
        self.normals.resize(self.positions.len(), Vec3::ZERO);
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| index as usize);
            if a < first {
                continue;
            }
            let face = (self.positions[b] - self.positions[a])
                .cross(self.positions[c] - self.positions[a]);
            for index in [a, b, c] {
                self.normals[index] += face;
            }
        }
        for normal in &mut self.normals[first..] {
            *normal = normal.normalize_or(Vec3::Z);
        }
    }

    fn part(
        self,
        kind: FaceKind,
        weights: Option<&[Vec<Influence>]>,
    ) -> HumanResult<GeneratedPart> {
        let skin_weights = match weights {
            Some(weights) => self
                .sources
                .iter()
                .map(|source| {
                    weights
                        .get(*source as usize)
                        .cloned()
                        .ok_or_else(|| error("a face anchor has no skin weights"))
                })
                .collect::<HumanResult<Vec<_>>>()?,
            None => Vec::new(),
        };
        Ok(self.finish(kind, skin_weights))
    }

    fn finish(self, kind: FaceKind, skin_weights: Vec<Vec<Influence>>) -> GeneratedPart {
        let count = self.positions.len() as u32;
        GeneratedPart {
            asset: kind.asset(),
            material: kind.material(),
            geometry: RenderGeometry {
                positions: self.positions,
                normals: self.normals,
                uvs: self.uvs,
                indices: self.indices,
                coarse: Vec::new(),
                render_to_logical: (0..count).collect(),
            },
            skin_weights,
        }
    }
}

/// True when the model has the anchors of this face part.
pub fn supported(model: &BaseModel, kind: FaceKind) -> bool {
    let has = |name: &str| model.groups.contains_key(name);
    match kind {
        FaceKind::Eyes | FaceKind::Eyebrows => SIDES.iter().all(|(side, _)| has(side)),
        FaceKind::Lashes => crate::skin::rest_face(model).is_some(),
        FaceKind::Teeth => has(UPPER_TEETH) && has(LOWER_TEETH),
        FaceKind::Tongue => has(TONGUE),
    }
}

/// One diagnostic for each set of enabled parts that the model has no anchors for.
/// `build` leaves these parts out.
pub fn missing_anchors(model: &BaseModel, face: &Face) -> Vec<HumanError> {
    let absent = |kind: FaceKind| kind.part(face).enabled && !supported(model, kind);
    let mut diagnostics = Vec::new();
    if [FaceKind::Eyes, FaceKind::Lashes, FaceKind::Eyebrows]
        .into_iter()
        .any(absent)
    {
        diagnostics.push(error(
            "the model has no eye anchors; the eyes, eyelashes and eyebrows were not built",
        ));
    }
    for (kind, message) in [
        (
            FaceKind::Teeth,
            "the model has no teeth anchors; the teeth were not built",
        ),
        (
            FaceKind::Tongue,
            "the model has no tongue anchor; the tongue was not built",
        ),
    ] {
        if absent(kind) {
            diagnostics.push(HumanError::new(
                ErrorCode::HumanIncompatibleAsset,
                format!("/face/{}", kind.name()),
                message,
            ));
        }
    }
    diagnostics
}

/// Build the enabled face parts that the model has anchors for, on the fitted body.
/// `positions` are the fitted logical positions; `weights` are the logical influences
/// of a fitted rig.
pub fn build(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
) -> HumanResult<Vec<GeneratedPart>> {
    if positions.len() != model.logical_positions.len() {
        return Err(error("the fitted body does not match the base model"));
    }
    let mut parts = Vec::new();
    for kind in FaceKind::ALL {
        if !kind.part(face).enabled || !supported(model, kind) {
            continue;
        }
        parts.push(build_part(model, positions, face, weights, kind)?);
    }
    Ok(parts)
}

pub(crate) fn build_part(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
    kind: FaceKind,
) -> HumanResult<GeneratedPart> {
    let surface = match kind {
        FaceKind::Eyes => eyes(model, positions)?,
        FaceKind::Lashes => return lashes::build(model, positions, face, weights),
        FaceKind::Eyebrows => {
            return eyebrows::build(model, positions, face, weights);
        }
        FaceKind::Teeth => teeth(model, positions)?,
        FaceKind::Tongue => tongue(model, positions)?,
    };
    surface.part(kind, weights)
}

fn group<'a>(model: &'a BaseModel, name: &str) -> HumanResult<&'a [u32]> {
    model
        .groups
        .get(name)
        .map(Vec::as_slice)
        .filter(|vertices| !vertices.is_empty())
        .ok_or_else(|| error(format!("the base model has no group {name}")))
}

/// The centres of the left and the right eye helper on the fitted body, which the eye parts
/// are built on. `None` when the model has no eye helpers. It does not depend on which face
/// parts a recipe turns on.
pub fn eye_anchors(model: &BaseModel, positions: &[Vec3]) -> Option<[Vec3; 2]> {
    let centre = |side: &str| {
        let helper = model.groups.get(side)?;
        let in_mesh = |index: &u32| (*index as usize) < positions.len();
        (!helper.is_empty() && helper.iter().all(in_mesh)).then(|| mean(positions, helper))
    };
    Some([centre(SIDES[1].0)?, centre(SIDES[0].0)?])
}

fn mean(positions: &[Vec3], vertices: &[u32]) -> Vec3 {
    vertices
        .iter()
        .map(|index| positions[*index as usize])
        .sum::<Vec3>()
        / vertices.len() as f32
}

/// All three surfaces use the same fitted globe, including asymmetric morphs.
pub(crate) fn globe(positions: &[Vec3], helper: &[u32]) -> (Vec3, f32) {
    let center = mean(positions, helper);
    let radius = helper
        .iter()
        .map(|&i| positions[i as usize].distance(center))
        .sum::<f32>()
        / helper.len() as f32;
    (center, radius)
}

/// One sphere for each eye, with more rings at the front. The image centre is on the
/// gaze axis.
const EYE_RINGS: usize = 20;
/// The ring at the edge of the iris.
pub(crate) const LIMBUS_RING: usize = 6;
pub(crate) const EYE_SEGMENTS: usize = 48;
pub(crate) const EYE_VERTICES: usize = (EYE_RINGS - 1) * EYE_SEGMENTS + 2;

/// The angle from the gaze axis to the edge of the iris on an eyeball of this radius, in radians.
fn iris_angle(radius: f32) -> f32 {
    (IRIS_RADIUS / radius.max(1e-5)).clamp(0.2, 0.7).asin()
}

/// The angle of a ring from the gaze axis. The rings of the cornea are even. Behind the limbus
/// they get wider toward the back.
fn ring_angle(ring: usize, iris: f32) -> f32 {
    if ring <= LIMBUS_RING {
        return iris * ring as f32 / LIMBUS_RING as f32;
    }
    let t = (ring - LIMBUS_RING) as f32 / (EYE_RINGS - LIMBUS_RING) as f32;
    iris + (std::f32::consts::PI - iris) * t.powf(1.35)
}

/// The height of the clear cornea over the eyeball at an angle from the gaze axis, in radii. It
/// leaves the sphere without an edge.
fn cornea(angle: f32, iris: f32) -> f32 {
    let t = (angle / iris).min(1.0);
    CORNEA_HEIGHT * (1.0 - t * t).powi(2)
}

/// The tangents of an eyeball: the direction to the left side of the character along the sphere.
/// The sign of the fourth value is the side of the image that shows the nose, and its size is the angle
/// from the gaze axis to the edge of the iris. With the normal and the place in the image they give
/// the eye shader the frame and the shape of the eyeball in every pose.
pub fn eye_tangents(eyes: &RenderGeometry) -> Vec<[f32; 4]> {
    // The normals at the edge of the iris stand at its angle. Every detail level keeps some of them.
    let iris = eyes
        .normals
        .iter()
        .zip(&eyes.uvs)
        .filter(|(_, uv)| (uv.distance(Vec2::splat(0.5)) - IRIS_UV_RADIUS).abs() < 1e-4)
        .map(|(normal, _)| normal.z.clamp(-1.0, 1.0).acos())
        .fold(0.0, f32::max);
    eyes.positions
        .iter()
        .zip(&eyes.normals)
        .map(|(p, n)| {
            let along = (Vec3::X - *n * n.x).normalize_or(Vec3::Z);
            along.extend(iris.copysign(p.x)).to_array()
        })
        .collect()
}

/// Recover the fitted centers of the eyes from the two poles of each sphere, before animation
/// or LOD reduction. This also works on prebuilt parts. The right sphere comes first in the draw,
/// but callers use left, right order, as in [`eye_anchors`].
pub fn fitted_eyes(parts: &[GeneratedPart]) -> Option<[Vec3; 2]> {
    let id = FaceKind::Eyes.asset();
    let part = parts.iter().find(|part| part.asset == id)?;
    let eyes = &part.geometry.positions;
    if eyes.len() != 2 * EYE_VERTICES {
        return None;
    }
    // The front pole is the top of the cornea.
    let center = |sphere: &[Vec3]| {
        let (front, back) = (sphere[0], sphere[EYE_VERTICES - 1]);
        (front.distance(back) > 2e-5).then(|| back + (front - back) / (2. + CORNEA_HEIGHT))
    };
    let (right, left) = eyes.split_at(EYE_VERTICES);
    Some([center(left)?, center(right)?])
}

fn eyes(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Surface> {
    const RINGS: usize = EYE_RINGS;
    const SEGMENTS: usize = EYE_SEGMENTS;
    let mut surface = Surface::default();
    for (side, sign) in SIDES {
        let helper = group(model, side)?;
        let (center, radius) = globe(positions, helper);
        let iris = iris_angle(radius);
        // All vertices of one helper have the same skin weights; the first names them.
        let pole = helper[0];
        // The eyes look straight to the front in the rest pose.
        let axis = Vec3::Z;
        let right = Vec3::Y.cross(axis).normalize_or(Vec3::X);
        let up = axis.cross(right);
        let vertex = |surface: &mut Surface, angle: f32, turn: f32| {
            let direction =
                axis * angle.cos() + (right * turn.cos() + up * turn.sin()) * angle.sin();
            // The iris takes `IRIS_UV_RADIUS` of the image; the white takes the rest.
            let reach = if angle <= iris {
                angle / iris * IRIS_UV_RADIUS
            } else {
                // Spread the warm rim of the sclera over the visible corners.
                let t = ((angle - iris) / (EYE_IMAGE_ANGLE - iris)).min(1.0);
                IRIS_UV_RADIUS + (t * (2. - t)) * (0.5 - IRIS_UV_RADIUS)
            };
            // `right` is the direction of +X, which is the right of the image for an
            // observer in front. The left eye shows the mirror image.
            let uv = Vec2::new(0.5 - sign * reach * turn.cos(), 0.5 - reach * turn.sin());
            // The normals are those of the sphere. The eye shader bends them for the cornea.
            surface.normals.push(direction);
            surface.push(
                center + direction * (radius * (1.0 + cornea(angle, iris))),
                uv,
                pole,
            )
        };
        let front = vertex(&mut surface, 0.0, 0.0);
        let mut rings = Vec::new();
        for ring in 1..RINGS {
            let angle = ring_angle(ring, iris);
            rings.push(
                (0..SEGMENTS)
                    .map(|segment| {
                        let turn = std::f32::consts::TAU * segment as f32 / SEGMENTS as f32;
                        vertex(&mut surface, angle, turn)
                    })
                    .collect::<Vec<_>>(),
            );
        }
        let back = vertex(&mut surface, std::f32::consts::PI, 0.0);
        for segment in 0..SEGMENTS {
            let next = (segment + 1) % SEGMENTS;
            surface
                .indices
                .extend([front, rings[0][segment], rings[0][next]]);
            for pair in rings.windows(2) {
                let (a, b, c, d) = (
                    pair[0][segment],
                    pair[0][next],
                    pair[1][next],
                    pair[1][segment],
                );
                surface.indices.extend([a, d, c, a, c, b]);
            }
            let last = &rings[RINGS - 2];
            surface.indices.extend([last[segment], back, last[next]]);
        }
    }
    Ok(surface)
}

/// The quads of a group as a grid of vertices, by walking from one corner.
fn grid(model: &BaseModel, name: &str) -> HumanResult<Vec<Vec<u32>>> {
    let bad = || error(format!("the group {name} is not a grid of quads"));
    let quads: Vec<[u32; 4]> = model
        .polygons
        .iter()
        .filter(|polygon| polygon.group == name)
        .map(|polygon: &Polygon| {
            let corners: Vec<u32> = polygon.corners.iter().map(|c| c.logical_vertex).collect();
            <[u32; 4]>::try_from(corners).map_err(|_| bad())
        })
        .collect::<HumanResult<_>>()?;
    if quads.is_empty() {
        return Err(error(format!("the base model has no group {name}")));
    }
    let mut uses: BTreeMap<u32, usize> = BTreeMap::new();
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (index, quad) in quads.iter().enumerate() {
        for corner in 0..4 {
            *uses.entry(quad[corner]).or_default() += 1;
            let (a, b) = (quad[corner], quad[(corner + 1) % 4]);
            edges.entry((a.min(b), a.max(b))).or_default().push(index);
        }
    }
    let start = *uses
        .iter()
        .find(|(_, count)| **count == 1)
        .ok_or_else(bad)?
        .0;
    // The first row runs along the boundary from one corner to the next corner.
    let boundary = |a: u32, b: u32| {
        edges
            .get(&(a.min(b), a.max(b)))
            .is_some_and(|q| q.len() == 1)
    };
    let neighbours = |vertex: u32| {
        edges
            .keys()
            .filter(move |(a, b)| *a == vertex || *b == vertex)
            .map(move |(a, b)| if *a == vertex { *b } else { *a })
    };
    let mut row = vec![start];
    let mut current = neighbours(start)
        .find(|next| boundary(start, *next))
        .ok_or_else(bad)?;
    loop {
        row.push(current);
        if uses[&current] == 1 {
            break;
        }
        let previous = row[row.len() - 2];
        current = neighbours(current)
            .find(|next| *next != previous && boundary(current, *next) && !row.contains(next))
            .ok_or_else(bad)?;
        if row.len() > quads.len() + 1 {
            return Err(bad());
        }
    }
    // Each next row lies across the unused quads of the row before it.
    let mut used = BTreeSet::new();
    let mut rows = vec![row];
    while used.len() < quads.len() {
        let row = rows.last().expect("one row");
        let mut next = vec![0u32; row.len()];
        for column in 0..row.len() - 1 {
            let (a, b) = (row[column], row[column + 1]);
            let quad = edges[&(a.min(b), a.max(b))]
                .iter()
                .copied()
                .find(|index| !used.contains(index))
                .ok_or_else(bad)?;
            used.insert(quad);
            let corners = quads[quad];
            let at = corners.iter().position(|v| *v == a).ok_or_else(bad)?;
            let (across_a, across_b) = if corners[(at + 1) % 4] == b {
                (corners[(at + 3) % 4], corners[(at + 2) % 4])
            } else {
                (corners[(at + 1) % 4], corners[(at + 2) % 4])
            };
            next[column] = across_a;
            next[column + 1] = across_b;
        }
        rows.push(next);
        if rows.len() > quads.len() + 1 {
            return Err(bad());
        }
    }
    Ok(rows)
}

/// Reverse the winding of the triangles from the index `first` on.
fn flip(indices: &mut [u32], first: usize) {
    for triangle in indices[first..].as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
}

/// The two dental arches. Each helper strip has four rows along the arch: three rows of
/// the outer wall, from the gum to the biting edge, and one row of the inner face. Each
/// arch gets three faces with normals of their own: the wall, the biting face, and the
/// inner face. The centre column maps to the right edge of the image on both sides,
/// and the last molar to the left edge. The upper arch uses the top half of the image
/// and the lower arch the bottom half; the biting face and the inner face show the
/// crowns again from the biting edge. The edge of the lower incisors and canines is
/// moved for the overbite; the molars keep the edge of the helper.
fn teeth(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Surface> {
    let rest = &model.logical_positions;
    let mut surface = Surface::default();
    for (arch, name) in [UPPER_TEETH, LOWER_TEETH].into_iter().enumerate() {
        let mut rows = grid(model, name)?;
        // Columns run along the arch: there are more of them than rows.
        if rows.len() > rows[0].len() {
            rows = (0..rows[0].len())
                .map(|column| rows.iter().map(|row| row[column]).collect())
                .collect();
        }
        let columns = rows[0].len();
        if rows.len() != 4 || columns < 3 {
            return Err(error(format!(
                "the group {name} is not a strip of four rows"
            )));
        }
        // The inner face is the narrowest row. It is the last row.
        let width = |row: &Vec<u32>| {
            row.iter()
                .map(|vertex| rest[*vertex as usize].x.abs())
                .fold(0.0f32, f32::max)
        };
        if width(&rows[0]) < width(&rows[3]) {
            rows.reverse();
        }
        let middle = (columns - 1) as f32 / 2.0;
        // The biting edge of each column, and the inner rim of its biting face.
        let edges: Vec<(Vec3, Vec3)> = (0..columns)
            .map(|column| {
                let [gum, edge, inner] = [0, 2, 3].map(|row| positions[rows[row][column] as usize]);
                // 0 for the incisors, 1 from the second premolar on.
                let fade =
                    (((column as f32 - middle).abs() / middle - 0.25) / 0.35).clamp(0.0, 1.0);
                let back = fade * fade * (3.0 - 2.0 * fade);
                let across = (inner - edge) * Vec3::new(1.0, 0.0, 1.0);
                let mut outer = edge;
                if arch == 1 {
                    outer += (Vec3::Y * TEETH_OVERBITE_UP
                        + across.normalize_or_zero() * TEETH_OVERBITE_IN)
                        * edge.distance(gum)
                        * (1.0 - back);
                }
                let depth = TEETH_FACE_FRONT + (TEETH_FACE_BACK - TEETH_FACE_FRONT) * back;
                (outer, outer + across * depth)
            })
            .collect();
        let first = surface.positions.len();
        let first_index = surface.indices.len();
        // Each entry is one row of vertices: the helper row that gives its skin weights,
        // its place in the image (0 at the gum, 1 at the biting edge), and its position
        // (a helper row, the biting edge, or the inner rim of the biting face).
        let face = 1.0 - TEETH_FACE_V;
        let bands = [
            // The wall.
            (0, 0.0, 0),
            (1, 0.5, 0),
            (2, 1.0, 1),
            // The biting face.
            (2, 1.0, 1),
            (2, face, 2),
            // The inner face.
            (2, face, 2),
            (3, 0.5, 0),
        ];
        for (row, down, place) in bands {
            let upper = TEETH_GUM_V + down * (TEETH_TIP_V - TEETH_GUM_V);
            let v = if arch == 0 { upper } else { 1.0 - upper };
            for (column, vertex) in rows[row].iter().enumerate() {
                let u = 1.0 - (column as f32 - middle).abs() / middle;
                let position = match place {
                    0 => positions[*vertex as usize],
                    1 => edges[column].0,
                    _ => edges[column].1,
                };
                surface.push(position, Vec2::new(u, v), *vertex);
            }
        }
        for row in [0, 1, 3, 5] {
            for column in 0..columns - 1 {
                let a = (first + row * columns + column) as u32;
                let (b, c, d) = (a + 1, a + columns as u32 + 1, a + columns as u32);
                surface.indices.extend([a, b, c, a, c, d]);
            }
        }
        // The outer wall faces away from the middle of the arch.
        let centre = surface.positions[first..].iter().sum::<Vec3>()
            / (surface.positions.len() - first) as f32;
        let wall = (first + 3 * columns) as u32;
        let outward: f32 = surface.indices[first_index..]
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|triangle| triangle.iter().all(|index| *index < wall))
            .map(|triangle| {
                let [a, b, c] = triangle.map(|index| surface.positions[index as usize]);
                (b - a).cross(c - a).dot((a + b + c) / 3.0 - centre)
            })
            .sum();
        if outward < 0.0 {
            flip(&mut surface.indices, first_index);
        }
        surface.smooth(first);
    }
    Ok(surface)
}

/// The helper volume of the tongue. The image is projected flat from above on the rest
/// body: the centre line maps to the right edge of the image on both sides, the tip to
/// the top and the root to the bottom.
fn tongue(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Surface> {
    let rest = &model.logical_positions;
    let vertices = group(model, TONGUE)?;
    let half = vertices
        .iter()
        .map(|vertex| rest[*vertex as usize].x.abs())
        .fold(0.0f32, f32::max);
    let (back, tip) = vertices
        .iter()
        .map(|vertex| rest[*vertex as usize].z)
        .fold((f32::MAX, f32::MIN), |(low, high), z| {
            (low.min(z), high.max(z))
        });
    if half <= 0.0 || tip <= back {
        return Err(error(format!("the group {TONGUE} has no size")));
    }
    let mut surface = Surface::default();
    let mut local: BTreeMap<u32, u32> = BTreeMap::new();
    for polygon in model.polygons.iter().filter(|p| p.group == TONGUE) {
        let ids: Vec<u32> = polygon
            .corners
            .iter()
            .map(|corner| {
                let vertex = corner.logical_vertex;
                *local.entry(vertex).or_insert_with(|| {
                    let point = rest[vertex as usize];
                    let uv = Vec2::new(1.0 - point.x.abs() / half, (tip - point.z) / (tip - back));
                    surface.push(positions[vertex as usize], uv, vertex)
                })
            })
            .collect();
        for corner in 1..ids.len() - 1 {
            surface
                .indices
                .extend([ids[0], ids[corner], ids[corner + 1]]);
        }
    }
    if surface.indices.is_empty() {
        return Err(error(format!("the group {TONGUE} has no polygons")));
    }
    // The volume is closed: its triangles face out when its signed volume is positive.
    let centre = surface.positions.iter().sum::<Vec3>() / surface.positions.len() as f32;
    let volume: f32 = surface
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|index| surface.positions[index as usize] - centre);
            a.dot(b.cross(c))
        })
        .sum();
    if volume < 0.0 {
        flip(&mut surface.indices, 0);
    }
    surface.smooth(0);
    Ok(surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContentDigest, geometry::Corner};

    fn model(
        positions: Vec<Vec3>,
        polygons: Vec<Polygon>,
        groups: &[(&str, Vec<u32>)],
    ) -> BaseModel {
        BaseModel {
            id: AssetId::new("test.pack/models/base").unwrap(),
            digest: ContentDigest([0; 32]),
            logical_positions: positions,
            uvs: vec![Vec2::ZERO],
            polygons,
            groups: groups
                .iter()
                .map(|(name, vertices)| ((*name).to_owned(), vertices.clone()))
                .collect(),
            visible_body_vertices: Vec::new(),
        }
    }

    fn quad(group: &str, corners: [u32; 4]) -> Polygon {
        Polygon {
            corners: corners
                .iter()
                .map(|vertex| Corner {
                    logical_vertex: *vertex,
                    uv: 0,
                })
                .collect(),
            group: group.to_owned(),
        }
    }

    #[test]
    fn part_and_material_identifiers_are_valid_and_distinct() {
        for kind in FaceKind::ALL {
            assert_eq!(FaceKind::from_material(&kind.material()), Some(kind));
            assert_eq!(FaceKind::from_material(&kind.asset()), None);
            assert_eq!(kind.asset().package(), PACKAGE);
        }
        let face = Face {
            seed: 3,
            ..Face::default()
        };
        assert_eq!(FaceKind::Eyes.seed(&face), 3);
        let mut own = face.clone();
        own.lashes.seed = Some(8);
        assert_eq!(FaceKind::Lashes.seed(&own), 8);
        assert_eq!(FaceKind::Eyebrows.seed(&own), 3);
    }

    /// Vertices 0..12 in a 3 by 4 grid; the quads are listed out of order and with
    /// mixed winding, as an imported mesh can have them.
    #[test]
    fn a_group_of_quads_is_walked_as_a_grid() {
        let at = |row: u32, column: u32| row * 4 + column;
        let mut polygons = Vec::new();
        for (row, column) in [(1, 2), (0, 0), (1, 0), (0, 2), (0, 1), (1, 1)] {
            let mut corners = [
                at(row, column),
                at(row, column + 1),
                at(row + 1, column + 1),
                at(row + 1, column),
            ];
            if (row + column) % 2 == 1 {
                corners.reverse();
            }
            polygons.push(quad("strip", corners));
        }
        let base = model(vec![Vec3::ZERO; 12], polygons, &[]);
        let rows = grid(&base, "strip").expect("grid");
        let (long, short) = (rows.len().max(rows[0].len()), rows.len().min(rows[0].len()));
        assert_eq!((long, short), (4, 3));
        let mut seen: Vec<u32> = rows.iter().flatten().copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..12).collect::<Vec<_>>());
        // Neighbours in the result are neighbours in the source grid.
        let place = |vertex: u32| ((vertex / 4) as i32, (vertex % 4) as i32);
        for row in &rows {
            for pair in row.windows(2) {
                let (a, b) = (place(pair[0]), place(pair[1]));
                assert_eq!((a.0 - b.0).abs() + (a.1 - b.1).abs(), 1);
            }
        }
        assert!(grid(&base, "absent").is_err());
        let triangle = Polygon {
            corners: quad("bad", [0, 1, 2, 3]).corners[..3].to_vec(),
            group: "bad".into(),
        };
        assert!(grid(&model(vec![Vec3::ZERO; 4], vec![triangle], &[]), "bad").is_err());
    }

    #[test]
    fn the_iris_has_one_size_on_small_and_on_large_eyes() {
        for radius in [0.0136, 0.0160] {
            let centers = [Vec3::new(-0.03, 1.6, 0.1), Vec3::new(0.03, 1.6, 0.1)];
            let axes = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
            let ball = |center: Vec3| axes.map(|axis| center + axis * radius);
            let positions = centers.map(ball).concat();
            let helpers = [
                ("helper-r-eye", (0..6).collect()),
                ("helper-l-eye", (6..12).collect()),
            ];
            let base = model(positions.clone(), Vec::new(), &helpers);
            let surface = eyes(&base, &positions).expect("eyes");
            let geometry = RenderGeometry {
                positions: surface.positions,
                normals: surface.normals,
                uvs: surface.uvs,
                indices: surface.indices,
                ..RenderGeometry::default()
            };
            let tangents = eye_tangents(&geometry);
            let mut rim = 0;
            for ((p, uv), [.., angle]) in
                geometry.positions.iter().zip(&geometry.uvs).zip(&tangents)
            {
                let center = centers[usize::from(p.x > 0.0)];
                assert!((radius * angle.abs().sin() - IRIS_RADIUS).abs() < 1e-6);
                assert_eq!(*angle > 0.0, p.x > 0.0);
                if (uv.distance(Vec2::splat(0.5)) - IRIS_UV_RADIUS).abs() < 1e-5 {
                    rim += 1;
                    let from_axis = (*p - center).truncate().length();
                    assert!((from_axis - IRIS_RADIUS).abs() < 1e-6, "{from_axis}");
                }
            }
            assert_eq!(rim, 2 * EYE_SEGMENTS);
        }
    }

    #[test]
    fn each_eye_is_a_ball_on_its_helper_with_the_gaze_axis_at_the_image_centre() {
        // Six points on a sphere of radius 0.012 around each eye centre.
        let ball = |center: Vec3| {
            [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z]
                .map(|axis| center + axis * 0.012)
        };
        let right = Vec3::new(-0.03, 1.6, 0.1);
        let left = Vec3::new(0.03, 1.6, 0.1);
        let positions: Vec<Vec3> = ball(right).into_iter().chain(ball(left)).collect();
        let base = model(
            positions.clone(),
            Vec::new(),
            &[
                ("helper-r-eye", (0..6).collect()),
                ("helper-l-eye", (6..12).collect()),
            ],
        );
        assert!(supported(&base, FaceKind::Eyes));
        assert!(!supported(&base, FaceKind::Teeth));
        assert!(!supported(&base, FaceKind::Tongue));
        let surface = eyes(&base, &positions).expect("eyes");
        let half = surface.positions.len() / 2;
        for (first, center, source) in [(0, right, 0), (half, left, 6)] {
            // The first vertex is the front pole: straight ahead, at the image centre.
            let apex = 0.012 * (1.0 + CORNEA_HEIGHT);
            assert!(surface.positions[first].distance(center + Vec3::Z * apex) < 1e-6);
            assert_eq!(surface.uvs[first], Vec2::splat(0.5));
            for index in first..first + half {
                // Only the cornea stands out of the ball.
                let height = surface.positions[index].distance(center) - 0.012;
                let clear =
                    (surface.uvs[index] - Vec2::splat(0.5)).length() < 0.99 * IRIS_UV_RADIUS;
                assert_eq!(height > 1e-6, clear, "{index} {height}");
                assert!(height < 0.012 * CORNEA_HEIGHT + 1e-6);
                assert!((surface.normals[index].length() - 1.0).abs() < 1e-5);
                assert_eq!(surface.sources[index], source);
                assert!((0.0..=1.0).contains(&surface.uvs[index].x));
                assert!((0.0..=1.0).contains(&surface.uvs[index].y));
            }
        }
        // Each triangle faces out of its ball.
        for triangle in surface.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| surface.positions[index as usize]);
            let center = if triangle[0] < half as u32 {
                right
            } else {
                left
            };
            assert!((b - a).cross(c - a).dot((a + b + c) / 3.0 - center) > 0.0);
        }
        // A vertex toward the character's left of the right eye is on the image side
        // that the same vertex of the left eye mirrors.
        for index in 0..half {
            assert!((surface.uvs[index].x + surface.uvs[index + half].x - 1.0).abs() < 1e-6);
        }
        // The edge of the iris is at its fixed radius in the image.
        let ring = surface
            .uvs
            .iter()
            .map(|uv| (*uv - Vec2::splat(0.5)).length())
            .fold(0.0f32, f32::max);
        assert!(ring <= 0.5 + 1e-6 && ring > IRIS_UV_RADIUS);
        let one_eye = model(positions, Vec::new(), &[("helper-r-eye", vec![0])]);
        assert!(!supported(&one_eye, FaceKind::Eyes));
        // Each set of enabled parts without anchors gives one diagnostic.
        let pointers: Vec<String> = missing_anchors(&one_eye, &Face::default())
            .into_iter()
            .map(|diagnostic| diagnostic.pointer)
            .collect();
        assert_eq!(pointers, ["/face", "/face/teeth", "/face/tongue"]);
        let mut face = Face::default();
        face.teeth.enabled = false;
        assert_eq!(missing_anchors(&one_eye, &face).len(), 2);
        assert!(
            build(&one_eye, &one_eye.logical_positions, &Face::default(), None)
                .expect("no parts")
                .is_empty()
        );
    }

    // On a flat forehead the height above the skin and the blend of the two
    // bones that move the skin can both be checked independently.
    fn forehead() -> BaseModel {
        model(
            vec![
                Vec3::new(-0.065, 0.0, 0.0),
                Vec3::new(0.065, 0.0, 0.0),
                Vec3::new(0.065, 0.04, 0.0),
                Vec3::new(-0.065, 0.04, 0.0),
                Vec3::new(-0.032, 0.0, -0.01),
                Vec3::new(0.032, 0.0, -0.01),
            ],
            vec![quad("body", [0, 1, 2, 3])],
            &[("helper-r-eye", vec![4]), ("helper-l-eye", vec![5])],
        )
    }

    #[test]
    fn brow_hairs_stand_on_the_fitted_skin_and_move_with_it() {
        let model = forehead();
        let weights = [0, 0, 1, 1].map(|bone| vec![Influence { bone, weight: 1.0 }]);
        let mut fitted = model.logical_positions.clone();
        for p in &mut fitted {
            p.y *= 1.25;
        }
        let part = eyebrows::build(&model, &fitted, &Face::default(), Some(&weights)).unwrap();
        let g = part.geometry;
        assert_eq!(g.positions.len(), part.skin_weights.len());
        let (mut bed, mut tips) = (0, 0.0_f32);
        for ((p, uv), influences) in g.positions.iter().zip(&g.uvs).zip(&part.skin_weights) {
            assert_eq!(influences.len(), 2);
            assert_eq!((influences[0].bone, influences[1].bone), (0, 1));
            // Both sides of a ribbon have the influences of its middle.
            let top = p.y / 0.05;
            assert!((influences[0].weight - (1.0 - top)).abs() < 2e-3);
            assert!((influences[1].weight - top).abs() < 2e-3);
            // The skin is at z = 0.
            if uv.y <= 0.5 {
                bed += 1;
                assert!((p.z - 0.0002).abs() < 1e-6);
            } else {
                assert!((0.00014..0.0016).contains(&p.z), "{p}");
                tips = tips.max(p.z);
            }
        }
        assert!(bed > 0 && tips > 0.001);
    }

    #[test]
    fn brow_controls_change_the_shape_and_keep_triangles_facing_out() {
        let model = forehead();
        let generate = |face: &Face| {
            let part = eyebrows::build(&model, &model.logical_positions, face, None).unwrap();
            assert!(part.skin_weights.is_empty());
            let g = part.geometry;
            for tri in g.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| g.positions[i as usize]);
                assert!((b - a).cross(c - a).z > 0.0, "{face:?} {tri:?}");
            }
            assert!(g.normals.iter().all(|n| n.is_normalized() && n.z > 0.0));
            g.positions
        };
        let mut face = Face::default();
        let natural = generate(&face);
        face.eyebrows
            .inputs
            .insert("tint".into(), FaceInput::Color("#503025".into()));
        assert_eq!(natural, generate(&face));
        face.seed = 7;
        assert_ne!(natural, generate(&face));
        face.eyebrows.seed = Some(0);
        assert_eq!(natural, generate(&face));
        // The hairs of the left side are not those of the right side.
        let (right, left) = natural.split_at(natural.len() / 2);
        assert_eq!(right.len(), left.len());
        let mirrored = |(a, b): (&Vec3, &Vec3)| (*a * Vec3::new(-1.0, 1.0, 1.0)).distance(*b);
        assert!(right.iter().zip(left).map(mirrored).fold(0.0, f32::max) > 0.002);
        for seed in [0, 7, 12, 31, u32::MAX] {
            face.eyebrows.seed = Some(seed);
            let mut shape = |values: [(&str, f64); 4]| {
                for (name, value) in values {
                    face.eyebrows
                        .inputs
                        .insert(name.into(), FaceInput::Number(value));
                }
                generate(&face)
            };
            let mut brow = |arch, thickness, height, fullness| {
                shape([
                    ("arch", arch),
                    ("thickness", thickness),
                    ("height", height),
                    ("fullness", fullness),
                ])
            };
            let (flat, arched) = (brow(0.0, 0.5, 0.0, 1.0), brow(1.5, 0.5, 0.0, 1.0));
            let (wide, high) = (brow(0.0, 1.5, 0.0, 1.0), brow(0.0, 0.5, 1.0, 1.0));
            let (thin, full) = (brow(0.0, 0.5, 0.0, 0.5), brow(1.5, 1.5, 1.0, 1.5));
            let top = |p: &[Vec3]| p.iter().map(|p| p.y).fold(0.0, f32::max);
            assert!(top(&arched) > top(&flat) + 0.002);
            assert!(top(&wide) > top(&flat) + 0.002);
            assert!(top(&high) > top(&flat) + 0.002);
            assert!(thin.len() < flat.len() && flat.len() < full.len());
        }
    }

    /// The strand material reads each hair back from its ribbon, at full and at reduced detail.
    #[test]
    fn every_detail_level_keeps_whole_hairs() {
        use crate::lod::{DetailLevel, SurfaceKind, reduce};
        let model = forehead();
        let part = eyebrows::build(&model, &model.logical_positions, &Face::default(), None)
            .unwrap()
            .geometry;
        let kind = SurfaceKind::Face(FaceKind::Eyebrows);
        let mut last = usize::MAX;
        for level in DetailLevel::ALL {
            let g = reduce(&part, &[], kind, level).unwrap().geometry;
            // The most distant level has the bed of the one before.
            assert!(
                g.indices.len() < last || level == DetailLevel::L3,
                "{level:?}"
            );
            last = g.indices.len();
            let strands = strands::Strands::of(&g);
            let (hairs, bed): (Vec<usize>, Vec<usize>) =
                (0..g.uvs.len()).partition(|i| g.uvs[*i].y > 0.5);
            for i in bed {
                assert_eq!(strands.widths[i][0], 0.0);
                assert_eq!(strands.positions[i], g.positions[i]);
            }
            for knot in hairs.chunks(2) {
                // Both sides of a knot meet in the middle of the hair.
                let [i, j] = [knot[0], knot[1]];
                let [half, row] = strands.widths[i];
                assert_eq!(half, -strands.widths[j][0]);
                assert!((2e-6..6e-5).contains(&half.abs()), "{half}");
                assert_eq!(strands.positions[i], strands.positions[j]);
                let row = (row - 0.5) * 16.0 - 0.5;
                assert!((row - row.round()).abs() < 1e-3, "{row}");
                let along = Vec3::from_slice(&strands.tangents[i]);
                assert!(along.is_normalized() && along.dot(strands.normals[i]).abs() < 1e-5);
            }
            // Far away only the bed is left.
            assert_eq!(!hairs.is_empty(), level < DetailLevel::L2, "{level:?}");
        }
    }

    /// A strip of four rows by five columns around a half circle: three rows of the
    /// outer wall and one inner row of a smaller radius. `gum` is the height of the gum
    /// row and `edge` the height of the biting edge.
    fn arch(
        positions: &mut Vec<Vec3>,
        polygons: &mut Vec<Polygon>,
        name: &str,
        gum: f32,
        edge: f32,
    ) {
        let first = positions.len() as u32;
        for row in 0..4u32 {
            let (radius, height) = match row {
                0 => (0.03, gum),
                1 => (0.03, (gum + edge) / 2.0),
                2 => (0.03, edge),
                _ => (0.02, (gum + edge) / 2.0),
            };
            for column in 0..5 {
                let angle = std::f32::consts::PI * column as f32 / 4.0;
                positions.push(Vec3::new(
                    radius * angle.cos(),
                    height,
                    0.1 + radius * angle.sin(),
                ));
            }
        }
        for row in 0..3u32 {
            for column in 0..4u32 {
                let a = first + row * 5 + column;
                let mut corners = [a, a + 1, a + 6, a + 5];
                // Mixed winding, as an imported mesh can have it.
                if (row + column) % 2 == 1 {
                    corners.reverse();
                }
                polygons.push(quad(name, corners));
            }
        }
    }

    #[test]
    fn each_dental_arch_is_a_strip_with_the_centre_at_the_right_edge_of_the_image() {
        let (mut positions, mut polygons) = (Vec::new(), Vec::new());
        arch(&mut positions, &mut polygons, UPPER_TEETH, 1.62, 1.60);
        arch(&mut positions, &mut polygons, LOWER_TEETH, 1.58, 1.60);
        let base = model(
            positions.clone(),
            polygons,
            &[
                (UPPER_TEETH, (0..20).collect()),
                (LOWER_TEETH, (20..40).collect()),
            ],
        );
        assert!(supported(&base, FaceKind::Teeth));
        let surface = teeth(&base, &positions).expect("teeth");
        // Seven rows for each arch: three of the wall, two of the biting face, two of
        // the inner face. Four bands of four quads.
        assert_eq!(surface.positions.len(), 2 * 7 * 5);
        assert_eq!(surface.indices.len(), 2 * 4 * 4 * 6);
        let face = 1.0 - TEETH_FACE_V;
        for (index, (position, uv)) in surface.positions.iter().zip(&surface.uvs).enumerate() {
            let (arch, band, column) = (index / 35, (index % 35) / 5, index % 5);
            // The helper row that gives the skin weights, and the place in the image.
            let (row, down) = [
                (0, 0.0),
                (1, 0.5),
                (2, 1.0),
                (2, 1.0),
                (2, face),
                (2, face),
                (3, 0.5),
            ][band];
            let source = surface.sources[index] as usize;
            assert_eq!(source, arch * 20 + row * 5 + column, "{index}");
            // The centre column is at the right edge, each end of the arch at the left edge.
            let u = 1.0 - (column as f32 - 2.0).abs() / 2.0;
            // The upper arch uses the top half of the image, the lower arch the bottom
            // half. The gum row is at the outer edge of its half, the biting edge at
            // the middle.
            let upper = TEETH_GUM_V + down * (TEETH_TIP_V - TEETH_GUM_V);
            let v = if arch == 0 { upper } else { 1.0 - upper };
            assert!(uv.distance(Vec2::new(u, v)) < 1e-6, "{index}: {uv}");
            assert!((surface.normals[index].length() - 1.0).abs() < 1e-5);

            // The edge of the lower front teeth is higher and nearer to the middle of
            // the arch: the centre column has all of the overbite, the two end columns
            // have none.
            let front = [0.0, 0.19825, 1.0, 0.19825, 0.0][column] * arch as f32;
            let lift = TEETH_OVERBITE_UP * 0.02 * front;
            let helper = positions[source];
            let radius = |point: Vec3| Vec2::new(point.x, point.z - 0.1).length();
            match band {
                // The rows of the helper.
                0 | 1 | 6 => assert_eq!(*position, helper, "{index}"),
                // The biting edge.
                2 | 3 => {
                    assert!((position.y - helper.y - lift).abs() < 2e-6, "{index}");
                    let inward = TEETH_OVERBITE_IN * 0.02 * front;
                    assert!(
                        (radius(*position) - (0.03 - inward)).abs() < 2e-6,
                        "{index}"
                    );
                }
                // The inner rim of the biting face: at the height of the edge, and
                // nearer to the inner row by a part of the distance of 0.01.
                _ => {
                    assert!((position.y - helper.y - lift).abs() < 2e-6, "{index}");
                    let depth = [0.7, 0.600875, 0.2, 0.600875, 0.7][column];
                    let inward = TEETH_OVERBITE_IN * 0.02 * front + 0.01 * depth;
                    assert!(
                        (radius(*position) - (0.03 - inward)).abs() < 2e-5,
                        "{index}"
                    );
                }
            }
            // The wall of the upper arch is upright: its normals do not turn to the
            // biting face at the edge. The biting face of the upper arch faces down.
            // The biting face of the lower arch faces up; the overbite gives it a
            // small slope along the arch.
            let normal = surface.normals[index];
            match (arch, band) {
                (0, 0..=2) => assert!(normal.y.abs() < 1e-4, "{index}"),
                (0, 3 | 4) => assert!(normal.y < -0.999, "{index}"),
                (1, 3 | 4) => assert!(normal.y > 0.95, "{index}"),
                _ => {}
            }
        }
        // Each triangle of the outer wall faces away from the middle of the arch.
        for triangle in surface.indices.as_chunks::<3>().0 {
            if triangle.iter().any(|index| *index % 35 >= 15) {
                continue;
            }
            let [a, b, c] = triangle.map(|index| surface.positions[index as usize]);
            let out = (a + b + c) / 3.0 - Vec3::new(0.0, a.y, 0.1);
            assert!((b - a).cross(c - a).dot(out) > 0.0);
        }
        // A strip of another shape is an error, not a wrong mesh.
        let mut wide = Vec::new();
        for (row, column) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let a = row * 3 + column;
            wide.push(quad(UPPER_TEETH, [a, a + 1, a + 4, a + 3]));
        }
        let bad = model(
            vec![Vec3::ZERO; 9],
            wide,
            &[(UPPER_TEETH, (0..9).collect())],
        );
        assert!(teeth(&bad, &bad.logical_positions).is_err());
    }

    #[test]
    fn the_tongue_is_its_helper_volume_with_the_image_projected_from_above() {
        // A double pyramid: tip, root, and a ring of four points around the middle.
        let positions = vec![
            Vec3::new(0.0, 1.6, 0.14),
            Vec3::new(0.0, 1.6, 0.06),
            Vec3::new(0.02, 1.6, 0.10),
            Vec3::new(0.0, 1.61, 0.10),
            Vec3::new(-0.02, 1.6, 0.10),
            Vec3::new(0.0, 1.59, 0.10),
        ];
        let triangle = |corners: [u32; 3]| Polygon {
            corners: quad(TONGUE, [corners[0], corners[1], corners[2], 0]).corners[..3].to_vec(),
            group: TONGUE.into(),
        };
        let mut polygons = Vec::new();
        for side in 0..4u32 {
            let (a, b) = (2 + side, 2 + (side + 1) % 4);
            // Inward winding: the builder must turn the faces out.
            polygons.push(triangle([0, a, b]));
            polygons.push(triangle([1, b, a]));
        }
        let base = model(positions.clone(), polygons, &[(TONGUE, (0..6).collect())]);
        assert!(supported(&base, FaceKind::Tongue));
        let surface = tongue(&base, &positions).expect("tongue");
        assert_eq!(surface.positions.len(), 6);
        let uv = |vertex: u32| {
            let index = surface.sources.iter().position(|s| *s == vertex).unwrap();
            surface.uvs[index]
        };
        // Tip at the top, root at the bottom, centre line at the right edge, each side
        // at the left edge.
        assert_eq!(uv(0), Vec2::new(1.0, 0.0));
        assert_eq!(uv(1), Vec2::new(1.0, 1.0));
        assert_eq!(uv(2), Vec2::new(0.0, 0.5));
        assert_eq!(uv(4), Vec2::new(0.0, 0.5));
        assert_eq!(uv(3).x, 1.0);
        let centre = Vec3::new(0.0, 1.6, 0.10);
        for triangle in surface.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| surface.positions[index as usize]);
            assert!((b - a).cross(c - a).dot((a + b + c) / 3.0 - centre) > 0.0);
        }
        let empty = model(positions, Vec::new(), &[(TONGUE, (0..6).collect())]);
        assert!(tongue(&empty, &empty.logical_positions).is_err());
    }
}

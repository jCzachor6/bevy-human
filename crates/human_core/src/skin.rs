//! The painted skin of the body.
//!
//! The skin image has the texture layout of the base model. That layout has nine
//! islands: the body, the head, two hands, two feet, the mouth cavity, and two eye
//! sockets. A program paints one region for the right side of the human. The layout
//! here says which region and which side owns each pixel of the skin image, and where
//! that pixel is on the canvas of the region. The left side shows the mirror image. A
//! polygon is on the side of the body that has its middle.

mod atlas;
mod decal;
mod details;
pub mod expression;
mod eyes;
mod lips;
pub mod mesh;
pub mod paint;

use crate::{
    AssetId, ContentDigest, Vec2, Vec3,
    face::InputKind,
    geometry::{BaseModel, Polygon},
    recipe::Skin,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
};

/// The package name of the materials that the painted skin makes. No package holds them.
pub const PACKAGE: &str = "human.skin";
pub use crate::profile::hm08::layout::{PLACEMENTS, SIZE};
use crate::profile::hm08::{
    BODY,
    layout::{self, BOX_TOLERANCE, FOOT_ISLAND, HAND_ISLAND, HEAD_ISLAND, ISLANDS},
};
/// Each island owns this number of pixels around it. A renderer that reads between
/// pixels at a border of an island thus reads skin.
pub const BLEED: u32 = 8;
/// The number of rows that two bands of a region have in common. Each band owns the
/// rows to the middle of them.
pub const BAND_OVERLAP: u32 = 4;
/// A layer over the base fades to nothing in this number of pixels before a border of
/// an island. A mark thus does not stop at a seam of the body with a hard edge.
pub const FADE: u8 = 6;
/// The width of the band at each side of a seam of the body, in pixels. In the band the
/// colour of the base goes to the mean of the colours of both sides of the seam, and its
/// relief goes to flat.
pub const STITCH: u8 = 8;

/// A pixel near a seam of the body: a place of the skin that has two places in the
/// image, one at each side of the seam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeamPixel {
    /// The index of the pixel in the skin image, in rows from the top.
    pub pixel: u32,
    /// The nearest point of the seam at the side of the pixel, in pixels of the image.
    pub own: Vec2,
    /// The same point of the seam at the other side.
    pub twin: Vec2,
    /// How much the pixel goes to the mean of both sides: 255 at the seam and in the
    /// margin around the island, 0 at `STITCH` pixels from the seam.
    pub weight: u8,
}
/// The value of a pixel that no island owns in `Layout::owners`.
pub const NO_OWNER: u8 = u8::MAX;

/// One canvas: a part of the right side of the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Region {
    /// The right half of the head, upright, with the centre line of the face at the
    /// right edge.
    Head,
    /// The right half of the torso with the right arm and the right leg.
    Body,
    Hand,
    Foot,
    /// The right half of the mouth cavity.
    Mouth,
    /// The eye socket behind the right eye.
    Socket,
    /// The right half of the lips and of the skin around them, larger than on the head.
    Lips,
    /// The eyelids of the right eye and the skin around them, larger than on the head.
    Lids,
}

impl Region {
    pub const ALL: [Self; 8] = [
        Self::Head,
        Self::Body,
        Self::Hand,
        Self::Foot,
        Self::Mouth,
        Self::Socket,
        Self::Lips,
        Self::Lids,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Body => "body",
            Self::Hand => "hand",
            Self::Foot => "foot",
            Self::Mouth => "mouth",
            Self::Socket => "socket",
            Self::Lips => "lips",
            Self::Lids => "lids",
        }
    }

    /// The inputs of the base layer that only some regions use. The three
    /// face charts share the controls for light that passes through skin.
    pub fn inputs(self) -> &'static [&'static str] {
        match self {
            Self::Head => &["subsurface", "thickness"],
            Self::Lips => &["lip_fullness", "lip_gloss", "subsurface", "thickness"],
            Self::Lids => &["lid_shade", "under_eye", "subsurface", "thickness"],
            _ => &[],
        }
    }

    /// Width and height of the canvas, in pixels. A canvas has the pixels of its island
    /// in the skin image and a margin of 4 pixels.
    pub fn size(self) -> (u32, u32) {
        layout::canvas_size(self)
    }
}

/// What a program paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paints {
    /// The colour alone. Such a program has a canvas with twice the pixels of its region along
    /// each edge, for the colour image of a human near the camera.
    Color,
    /// The relief and the material maps. A program of the base also fills its canvas with one
    /// colour, which marks the pixels that it paints.
    Maps,
    All,
}

/// One compiled program of a layer. The sources are in `assets/ips/skin` of the
/// repository; `scripts/build-ips.sh` compiles them. This crate does not run a
/// program: the crate `human_face` does. A program paints through mesh regions: each
/// run gets its mesh on a rectangle of the skin image (`Layout::paint`), and its image
/// has the size of that rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    pub name: &'static str,
    pub region: Region,
    /// The first canvas row that the program paints. Its image has the width of the
    /// canvas. Two programs of a layer can share a region: each paints a band of rows,
    /// and two bands that follow have some rows in common.
    pub top: u32,
    pub paints: Paints,
    pub bytes: &'static [u8],
}

/// One layer of the skin: the base, or a layer that is painted over it.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub name: &'static str,
    /// The layer is painted for each side, with a different `side` input. A layer that
    /// is not is painted one time, and the left side shows its mirror image.
    pub each_side: bool,
    /// The paint goes on over the seams of the body. Any other layer fades there.
    pub over_seams: bool,
    /// The layer lies on the skin, as dirt and the roots of a beard do, and takes its shine away:
    /// its roughness map multiplies what is left of the smoothness. In any other layer the map
    /// multiplies the roughness.
    pub dulls: bool,
    /// The layer is on only when a skin names it. Any other layer is on unless a skin
    /// disables it.
    pub on_request: bool,
    /// The inputs that a recipe can set, by name. The layer rolls each input that the
    /// recipe does not set from its seed.
    pub inputs: &'static [(&'static str, InputKind)],
    pub programs: &'static [Program],
}

impl Layer {
    /// Whether the layer paints, for what a skin says about it.
    pub fn paints(&self, chosen: Option<&crate::recipe::SkinLayer>) -> bool {
        chosen.map_or(!self.on_request, |chosen| chosen.enabled)
    }
}

/// The inputs that each program of a layer has, before the inputs of its layer: the
/// skin tone (a colour), the side (0 for the right side, 1 for the left side), and the
/// age and the gender of the body (0 to 1; a gender of 1 is a man).
pub const COMMON_INPUTS: [&str; 4] = ["tone", "side", "age", "gender"];

/// The layer that shows a shaved beard, on the chart of the beards (`hair::BeardChart`).
pub const STUBBLE: &str = "stubble";

/// The layer of the grime on the head, the neck, the arms and the hands. It also lies on the nails.
pub const DIRT: &str = "dirt";

/// The program that rolls the skin tone from the seed and the `gender`, or takes it from its
/// input `tone`. Its image is one pixel. Each other program gets that colour as `tone`.
pub const TONE: &[u8] = include_bytes!("../programs/skin/tone.iprop");

/// The programs of the fine relief, which the shader of the skin repeats over the body in two
/// tiles: the pores of a face, and the crossed lines of the neck and the hands. The maps of the
/// skin say how deep each one is at each place. The third program has slow bumps, which are a
/// part of both tiles. All humans share them.
pub const RELIEF: [(&str, &[u8]); 3] = [
    ("skin/pores", include_bytes!("../programs/skin/pores.iprop")),
    (
        "skin/furrows",
        include_bytes!("../programs/skin/furrows.iprop"),
    ),
    ("skin/swell", include_bytes!("../programs/skin/swell.iprop")),
];
/// The length of an edge of a relief tile on the skin, in meters.
pub const RELIEF_EDGE: f32 = 0.04;

/// The inputs that a recipe can set in `skin.inputs`: the tone, and the inputs of the
/// base layer.
pub const INPUTS: &[(&str, InputKind)] = &[
    ("tone", InputKind::Color),
    ("lips", InputKind::Color),
    ("lip_fullness", PART),
    ("lip_gloss", PART),
    ("lid_shade", PART),
    ("under_eye", PART),
    ("subsurface", PART),
    ("thickness", PART),
];

macro_rules! program {
    ($name:literal, $region:ident, $top:literal) => {
        program!($name, $region, $top, All)
    };
    ($name:literal, $region:ident, $top:literal, $paints:ident) => {
        Program {
            name: $name,
            region: Region::$region,
            top: $top,
            paints: Paints::$paints,
            bytes: include_bytes!(concat!("../programs/skin/", $name, ".iprop")),
        }
    };
}

/// A number input of a layer from 0 to 1. The program rolls a value that the recipe
/// does not set.
pub(crate) const PART: InputKind = InputKind::Number { min: 0.0, max: 1.0 };

/// The layers in the order that they are painted. The first layer is the base: it is
/// always on, it paints each region, and a recipe sets its inputs in `skin.inputs`.
pub const LAYERS: &[Layer] = &[
    Layer {
        name: "base",
        each_side: false,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("lips", InputKind::Color)],
        programs: &[
            program!("head", Head, 0, Color),
            program!("head_maps", Head, 0, Maps),
            // The body is two bands, so that the two runs are at the same time. The cut is
            // between navel and crotch.
            program!("torso", Body, 0),
            program!("legs", Body, 1047),
            program!("hand", Hand, 0, Color),
            program!("hand_maps", Hand, 0, Maps),
            program!("foot", Foot, 0),
            program!("mouth", Mouth, 0),
            program!("socket", Socket, 0),
            program!("lips", Lips, 0),
            program!("lids", Lids, 0),
        ],
    },
    // Fine detail follows the face chart. The two sides share the complexion
    // settings but have different pores, pigment and capillary branches.
    Layer {
        name: "complexion",
        each_side: true,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[
            ("pores", PART),
            ("oiliness", PART),
            ("capillaries", PART),
            ("pigmentation", PART),
            ("cavity", PART),
            ("fine_wrinkles", PART),
        ],
        programs: &[
            program!("complexion_head", Head, 0, Color),
            program!("complexion_head_maps", Head, 0, Maps),
        ],
    },
    // Redder cheeks, nose, ears, knuckles, elbows and knees: the same on both sides.
    Layer {
        name: "blush",
        each_side: false,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("strength", PART), ("tint", InputKind::Color)],
        programs: &[
            program!("blush_head", Head, 0),
            program!("blush_body", Body, 0),
            program!("blush_hand", Hand, 0),
        ],
    },
    // Wrinkles and age spots. Without `strength` they follow the age of the body.
    Layer {
        name: "age",
        each_side: true,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("strength", PART)],
        programs: &[
            program!("age_head", Head, 0, Color),
            program!("age_head_maps", Head, 0, Maps),
            program!("age_hand", Hand, 0),
        ],
    },
    Layer {
        name: "freckles",
        each_side: true,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("amount", PART), ("tint", InputKind::Color)],
        programs: &[
            program!("freckles_head", Head, 0, Color),
            program!("freckles_body", Body, 0),
            program!("freckles_hand", Hand, 0),
        ],
    },
    // Moles, and rarely a birthmark.
    Layer {
        name: "moles",
        each_side: true,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("amount", PART)],
        programs: &[
            program!("moles_head", Head, 0),
            program!("moles_body", Body, 0),
        ],
    },
    // A shaved beard on the chart of the beards, which lies on the head, the lips and the neck.
    // It is also the ground of a grown beard.
    Layer {
        name: STUBBLE,
        each_side: false,
        over_seams: true,
        dulls: true,
        on_request: true,
        inputs: &[
            ("amount", PART),
            ("lip", PART),
            ("chin", PART),
            ("length", PART),
            ("tint", InputKind::Color),
            ("gray", PART),
        ],
        programs: &[
            program!("stubble", Head, 0, Color),
            program!("stubble_maps", Head, 0, Maps),
        ],
    },
    // The roots of the hair, in its colour. `hair::rooted_skin` sets what the recipe does
    // not. Both sides are one run on the chart of the scalp.
    Layer {
        name: crate::hair::SCALP,
        each_side: false,
        over_seams: true,
        dulls: false,
        on_request: true,
        inputs: &[
            ("strength", PART),
            ("tint", InputKind::Color),
            ("gray", PART),
            ("part", PART),
            ("bald", PART),
            ("temples", PART),
            ("bays", PART),
        ],
        programs: &[program!("scalp", Head, 0, Color)],
    },
    // Dirt lies on everything. It goes on over the seams of the neck and of the wrist.
    Layer {
        name: DIRT,
        each_side: true,
        over_seams: true,
        dulls: true,
        on_request: true,
        inputs: &[("amount", PART), ("tint", InputKind::Color)],
        programs: &[
            program!("dirt_head", Head, 0, Color),
            program!("dirt_head_maps", Head, 0, Maps),
            program!("dirt_body", Body, 0),
            program!("dirt_hand", Hand, 0, Color),
            program!("dirt_hand_maps", Hand, 0, Maps),
        ],
    },
];

/// A layer that a recipe can name in `skin.layers`: each layer but the base.
pub fn layer(name: &str) -> Option<&'static Layer> {
    LAYERS[1..].iter().find(|layer| layer.name == name)
}

/// Every layer in the order in which they are painted: those of the skin, then the makeup.
pub fn layers() -> impl Iterator<Item = &'static Layer> + Clone {
    LAYERS.iter().chain(crate::makeup::LAYERS)
}

/// The skin of a recipe as it is painted: with the roots of its hair and its makeup.
pub fn resolved(recipe: &crate::recipe::HumanRecipe) -> Skin {
    crate::makeup::put_on(crate::hair::rooted_skin(recipe), recipe.makeup.as_ref())
}

/// The identifier of the material of the painted skin. No package holds it.
pub fn material() -> AssetId {
    AssetId::new(format!("{PACKAGE}/materials/body")).expect("constant identifier")
}

/// The seed of the skin: its own, or the seed of the face.
pub fn seed(skin: &Skin, face_seed: u32) -> u32 {
    skin.seed.unwrap_or(face_seed)
}

/// One content digest of all skin programs. It is part of the build key of each human
/// that has the painted skin, as the content digest of each package is.
pub fn programs_digest() -> ContentDigest {
    static DIGEST: OnceLock<ContentDigest> = OnceLock::new();
    *DIGEST.get_or_init(|| {
        let mut bytes = ContentDigest::of(TONE).0.to_vec();
        for program in layers().flat_map(|layer| layer.programs) {
            bytes.extend(ContentDigest::of(program.bytes).0);
        }
        ContentDigest::of(&bytes)
    })
}

/// The identity of the images of one painted skin: the programs, the layout, each value that
/// a program gets, and whether the colour is fine. `body` is the identity of the body that
/// makeup is fitted to: see `ResolvedHuman::makeup_body`.
pub fn image_key(
    skin: &Skin,
    face_seed: u32,
    age: f64,
    gender: f64,
    layout: &Layout,
    fine: bool,
    body: Option<ContentDigest>,
) -> crate::HumanResult<ContentDigest> {
    let base = seed(skin, face_seed);
    let layers: Vec<_> = layers()
        .skip(1)
        .filter_map(|layer| {
            let chosen = skin.layers.get(layer.name);
            if !layer.paints(chosen) {
                return None;
            }
            Some((
                layer.name,
                chosen.and_then(|s| s.seed).unwrap_or(base),
                chosen
                    .map(|s| crate::recipe::paint_inputs(&s.inputs))
                    .unwrap_or_default(),
            ))
        })
        .collect();
    let text = crate::recipe::canonical(&(
        crate::build::PAINT_CACHE_VERSION,
        programs_digest(),
        layout.key(),
        base,
        [age as f32, gender as f32],
        crate::recipe::paint_inputs(&skin.inputs),
        layers,
        fine,
        body,
    ))?;
    Ok(ContentDigest::of(text.as_bytes()))
}

/// One place of a region in the skin image: the right side, or the left side, which
/// shows the mirror image of the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub region: Region,
    pub left: bool,
    /// The canvas x axis runs along the y axis of the skin image.
    swap: bool,
    /// The offset and the sign (1 or -1) of each canvas coordinate.
    x: (i32, i32),
    y: (i32, i32),
}

pub(crate) const fn place(
    region: Region,
    left: bool,
    swap: bool,
    x: (i32, i32),
    y: (i32, i32),
) -> Placement {
    Placement {
        region,
        left,
        swap,
        x,
        y,
    }
}

/// The placement of one side of a region.
fn side(region: Region, left: bool) -> &'static Placement {
    PLACEMENTS
        .iter()
        .find(|placement| placement.region == region && placement.left == left)
        .expect("both sides of each region")
}

impl Placement {
    /// The canvas position of a point of the skin image, both in pixels.
    pub fn canvas_point(&self, point: Vec2) -> Vec2 {
        let (along, across) = if self.swap {
            (point.y, point.x)
        } else {
            (point.x, point.y)
        };
        // The pixel `a` of the skin image is the canvas pixel `offset - a` of a mirrored
        // axis: the two pixels have the same extent.
        let axis = |(offset, sign): (i32, i32), value: f32| {
            if sign > 0 {
                offset as f32 + value
            } else {
                (offset + 1) as f32 - value
            }
        };
        Vec2::new(axis(self.x, along), axis(self.y, across))
    }

    /// The point of the skin image at a canvas position: the inverse of `canvas_point`.
    pub fn image_point(&self, canvas: Vec2) -> Vec2 {
        let axis = |(offset, sign): (i32, i32), value: f32| {
            if sign > 0 {
                value - offset as f32
            } else {
                (offset + 1) as f32 - value
            }
        };
        let (along, across) = (axis(self.x, canvas.x), axis(self.y, canvas.y));
        if self.swap {
            Vec2::new(across, along)
        } else {
            Vec2::new(along, across)
        }
    }

    /// Turn the direction of a normal image of the canvas to the skin image. The two
    /// values are the red byte (x to the right) and the green byte (y up). `255 - b` is
    /// the exact negation of a byte of a normal image.
    pub fn turn(&self, [red, green]: [u8; 2]) -> [u8; 2] {
        let sign = |sign: i32, byte: u8| if sign > 0 { byte } else { 255 - byte };
        if self.swap {
            // The canvas x axis is the image y axis, which points down; the canvas y
            // axis is the image x axis.
            [sign(-self.y.1, green), sign(-self.x.1, red)]
        } else {
            [sign(self.x.1, red), sign(self.y.1, green)]
        }
    }

    /// Turn a direction of the skin image back to the canvas: the inverse of `turn`.
    pub fn unturn(&self, [red, green]: [u8; 2]) -> [u8; 2] {
        let sign = |sign: i32, byte: u8| if sign > 0 { byte } else { 255 - byte };
        if self.swap {
            [sign(-self.x.1, green), sign(-self.y.1, red)]
        } else {
            [sign(self.x.1, red), sign(self.y.1, green)]
        }
    }
}

/// The placement of a polygon of an island of a region. The side of a polygon is the
/// side of the body that has its middle: the right side of the body is at negative x.
fn placement_of(model: &BaseModel, polygon: &Polygon, region: Region) -> &'static Placement {
    let middle: f32 = polygon
        .corners
        .iter()
        .map(|corner| model.logical_positions[corner.logical_vertex as usize].x)
        .sum();
    side(region, middle > 0.0)
}

/// The box of each texture island that the body of a model must have for the painted
/// skin, in pixels of the skin image: left, top, right, bottom. These are the islands
/// of the base model `hm08`.
pub fn island_boxes() -> [[f32; 4]; 12] {
    ISLANDS.map(|(bounds, _)| bounds)
}

/// Which placement owns each pixel of the skin image.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    owners: Vec<u8>,
    edge: Vec<u8>,
    seams: Vec<SeamPixel>,
    paints: BTreeMap<(&'static str, paint::Side), paint::Paint>,
    fade: Vec<u8>,
    reduced: Vec<paint::Reduced>,
    near_eyes: Vec<NearEye>,
    key: ContentDigest,
}

/// A polygon of the lids or of the head near an eye.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NearEye {
    /// The corners in pixels of the skin image, and the vertex of the body of each.
    pub points: Vec<Vec2>,
    pub vertices: Vec<u32>,
    pub region: Region,
    pub left: bool,
}

/// The polygons that the makeup around the eyes can reach: those within this distance of the
/// middle of an eye of the model, in meters.
const EYE_REACH: f32 = 0.055;

fn near_eyes(model: &BaseModel, places: &[paint::Place]) -> Vec<NearEye> {
    let Some(eyes) = crate::face::eye_anchors(model, &model.logical_positions) else {
        return Vec::new();
    };
    places
        .iter()
        .filter(|place| matches!(place.placement.region, Region::Head | Region::Lids))
        .filter(|place| {
            let eye = eyes[usize::from(!place.placement.left)];
            let near = |v: &u32| model.logical_positions[*v as usize].distance(eye) < EYE_REACH;
            place.vertices.iter().all(near)
        })
        .map(|place| NearEye {
            points: place.points.clone(),
            vertices: place.vertices.clone(),
            region: place.placement.region,
            left: place.placement.left,
        })
        .collect()
}

/// UV islands and their logical vertex identities. UV copies of a vertex must
/// follow the same displacement when the eyelid and lip rings move.
fn layout_key(model: &BaseModel) -> ContentDigest {
    let mut bytes = Vec::new();
    for polygon in model.polygons.iter().filter(|p| p.group == BODY) {
        bytes.push(polygon.corners.len() as u8);
        for corner in &polygon.corners {
            bytes.extend(corner.logical_vertex.to_le_bytes());
            bytes.extend(corner.uv.to_le_bytes());
            let uv = model.uvs[corner.uv as usize];
            bytes.extend(uv.x.to_le_bytes());
            bytes.extend(uv.y.to_le_bytes());
        }
    }
    ContentDigest::of(&bytes)
}

/// The texture islands of the body: the polygons of each island, and its box.
struct Islands {
    /// For each polygon of the model: its island, or `usize::MAX` for a polygon that is
    /// not of the body.
    of_polygon: Vec<usize>,
    boxes: Vec<[f32; 4]>,
}

fn islands(model: &BaseModel) -> Islands {
    // Polygons that share a texture coordinate are in one island.
    let mut parent: Vec<u32> = (0..model.uvs.len() as u32).collect();
    fn root(parent: &mut [u32], mut node: u32) -> u32 {
        while parent[node as usize] != node {
            parent[node as usize] = parent[parent[node as usize] as usize];
            node = parent[node as usize];
        }
        node
    }
    let body = |index: &usize| model.polygons[*index].group == BODY;
    for polygon in (0..model.polygons.len()).filter(body) {
        let corners = &model.polygons[polygon].corners;
        let first = root(&mut parent, corners[0].uv);
        for corner in &corners[1..] {
            let other = root(&mut parent, corner.uv);
            parent[other as usize] = first;
        }
    }
    let mut index_of: BTreeMap<u32, usize> = BTreeMap::new();
    let mut result = Islands {
        of_polygon: vec![usize::MAX; model.polygons.len()],
        boxes: Vec::new(),
    };
    for polygon in (0..model.polygons.len()).filter(body) {
        let corners = &model.polygons[polygon].corners;
        let island = root(&mut parent, corners[0].uv);
        let index = *index_of.entry(island).or_insert_with(|| {
            result.boxes.push([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
            result.boxes.len() - 1
        });
        result.of_polygon[polygon] = index;
        let bounds = &mut result.boxes[index];
        for corner in corners {
            let point = model.uvs[corner.uv as usize] * SIZE as f32;
            *bounds = [
                bounds[0].min(point.x),
                bounds[1].min(point.y),
                bounds[2].max(point.x),
                bounds[3].max(point.y),
            ];
        }
    }
    result
}

/// The island of the table for each island of the model, or the reason that the model
/// does not have the layout of the table.
fn matched(found: &Islands, table: &[([f32; 4], Region)]) -> Result<Vec<usize>, String> {
    if found.boxes.len() != table.len() {
        return Err(format!(
            "the body has {} texture islands; the skin layout has {}",
            found.boxes.len(),
            table.len()
        ));
    }
    let mut used = [false; ISLANDS.len()];
    found
        .boxes
        .iter()
        .map(|bounds| {
            let index = table
                .iter()
                .position(|(expected, _)| {
                    bounds
                        .iter()
                        .zip(expected)
                        .all(|(a, b)| (a - b).abs() < BOX_TOLERANCE)
                })
                .filter(|index| !std::mem::replace(&mut used[*index], true))
                .ok_or_else(|| {
                    format!(
                        "a texture island of the body at x {:.1} to {:.1}, y {:.1} to {:.1} is not in the skin layout",
                        bounds[0], bounds[2], bounds[1], bounds[3]
                    )
                })?;
            Ok(index)
        })
        .collect()
}

/// Reuse the painter's island lookup without rasterizing the skin. A custom
/// material or an unpainted build only needs the three small vertex grids.
pub(crate) fn rest_face(model: &BaseModel) -> Option<Arc<crate::profile::hm08::face::RestFace>> {
    use crate::profile::hm08::{MODEL, face::RestFace, layout};
    static FACES: Mutex<BTreeMap<ContentDigest, Option<Arc<RestFace>>>> =
        Mutex::new(BTreeMap::new());
    if model.id.as_str() != MODEL {
        return None;
    }
    let key = layout_key(model);
    let mut faces = FACES.lock().unwrap_or_else(|e| e.into_inner());
    faces
        .entry(key)
        .or_insert_with(|| {
            let found = islands(model);
            let table = matched(&found, &ISLANDS).ok()?;
            let island = |index| table.iter().position(|&i| i == index);
            let lips = lips::grid(
                model,
                &found,
                island(lips::ISLAND)?,
                layout::lips::OPENING_MOVED,
            )
            .ok()?;
            let right =
                eyes::opening_grid(model, &found, island(eyes::RIGHT_ISLAND)?, false).ok()?;
            let left =
                eyes::opening_grid(model, &found, island(eyes::RIGHT_ISLAND + 1)?, true).ok()?;
            Some(Arc::new(RestFace::new(model, lips, [right, left])))
        })
        .clone()
}

impl Layout {
    /// Find the layout of a base model. The texture islands of its body must be the
    /// islands of the base model `hm08`.
    pub fn of(model: &BaseModel) -> Result<Self, String> {
        let found = islands(model);
        let table = matched(&found, &ISLANDS)?;
        let size = SIZE as usize;
        let mut owners = vec![NO_OWNER; size * size];
        // Give each pixel that has its centre in a triangle of the body to the placement
        // of that triangle.
        let places = paint::places(model, &found, &table);
        // The island of the table that each placement is a part of.
        let mut islands_of = [usize::MAX; PLACEMENTS.len()];
        for paint::Place {
            points,
            placement,
            island,
            ..
        } in &places
        {
            let index = PLACEMENTS
                .iter()
                .position(|other| other == *placement)
                .expect("a placement of the table");
            islands_of[index] = *island;
            for corner in 1..points.len() - 1 {
                let [a, b, c] = [points[0], points[corner], points[corner + 1]];
                let area = (b - a).perp_dot(c - a);
                if area == 0.0 {
                    continue;
                }
                let low = a.min(b).min(c).floor().max(Vec2::ZERO);
                let high = a.max(b).max(c).ceil().min(Vec2::splat(SIZE as f32));
                for y in low.y as usize..high.y as usize {
                    for x in low.x as usize..high.x as usize {
                        let point = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        // A point on an edge is in the triangle: two triangles that
                        // share the edge leave no pixel out.
                        let inside = [(a, b), (b, c), (c, a)]
                            .into_iter()
                            .all(|(from, to)| (to - from).perp_dot(point - from) * area >= 0.0);
                        if inside {
                            owners[y * size + x] = index as u8;
                        }
                    }
                }
            }
        }
        // The distance of each pixel of an island to the border of its island, in steps
        // over the eight neighbours, and not more than 255. The islands do not touch,
        // so the border of an island is where its pixels stop.
        let mut edge: Vec<u8> = owners
            .iter()
            .map(|owner| if *owner == NO_OWNER { 0 } else { u8::MAX })
            .collect();
        let near = |edge: &[u8], x: usize, y: usize, dx: isize, dy: isize| {
            let (nx, ny) = (x as isize + dx, y as isize + dy);
            if nx < 0 || ny < 0 || nx >= size as isize || ny >= size as isize {
                // The outside of the image is not skin.
                return 0;
            }
            edge[ny as usize * size + nx as usize]
        };
        for y in 0..size {
            for x in 0..size {
                let least = [(-1, 0), (-1, -1), (0, -1), (1, -1)]
                    .into_iter()
                    .map(|(dx, dy)| near(&edge, x, y, dx, dy))
                    .min()
                    .expect("four neighbours");
                let own = &mut edge[y * size + x];
                *own = (*own).min(least.saturating_add(1));
            }
        }
        for y in (0..size).rev() {
            for x in (0..size).rev() {
                let least = [(1, 0), (1, 1), (0, 1), (-1, 1)]
                    .into_iter()
                    .map(|(dx, dy)| near(&edge, x, y, dx, dy))
                    .min()
                    .expect("four neighbours");
                let own = &mut edge[y * size + x];
                *own = (*own).min(least.saturating_add(1));
            }
        }
        // Widen each island by the bleed. A pixel between two islands goes to the
        // nearer island. `outside` has the step that gave a pixel of the margin to its
        // island: its distance to the island.
        let mut outside = vec![0u8; owners.len()];
        let mut border: Vec<usize> = (0..owners.len())
            .filter(|index| owners[*index] != NO_OWNER)
            .collect();
        for step in 1..=BLEED as u8 {
            let mut next = Vec::new();
            for index in border {
                let (x, y) = ((index % size) as i32, (index / size) as i32);
                for (dx, dy) in [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (1, -1),
                    (-1, 1),
                    (1, 1),
                ] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                        continue;
                    }
                    let neighbour = ny as usize * size + nx as usize;
                    if owners[neighbour] == NO_OWNER {
                        owners[neighbour] = owners[index];
                        outside[neighbour] = step;
                        next.push(neighbour);
                    }
                }
            }
            border = next;
        }
        let seams = seams(model, &found, &table, &islands_of, &owners, &edge, &outside);
        let paints = paint::paints(model, &found, &table, &places);
        let reduced = paint::reduced(&places);
        let near_eyes = near_eyes(model, &places);
        let fade = (0..owners.len())
            .map(|pixel| {
                let Some(placement) = PLACEMENTS.get(owners[pixel] as usize) else {
                    return 0;
                };
                let centre = Vec2::new((pixel % size) as f32 + 0.5, (pixel / size) as f32 + 0.5);
                let Some(at) = on_head(placement, centre) else {
                    return edge[pixel].min(FADE);
                };
                let (x, y) = (
                    (at.x.max(0.0) as usize).min(size - 1),
                    (at.y.max(0.0) as usize).min(size - 1),
                );
                let there = y * size + x;
                match PLACEMENTS.get(owners[there] as usize) {
                    Some(other) if other.region == Region::Head => edge[there].min(FADE),
                    _ => 0,
                }
            })
            .collect();
        Ok(Self {
            owners,
            edge,
            seams,
            paints,
            reduced,
            near_eyes,
            fade,
            key: layout_key(model),
        })
    }

    /// The pixels of the head island that show the mean of the pixels of a larger island.
    pub fn reduced(&self) -> &[paint::Reduced] {
        &self.reduced
    }

    /// The polygons for the chart of the makeup around the eyes.
    pub(crate) fn near_eyes(&self) -> &[NearEye] {
        &self.near_eyes
    }

    /// What a run of a program paints through, by the name of the program and the side
    /// of the run. The makeup around the eyes has a chart of its own: see
    /// [`crate::makeup::EyeChart`].
    pub fn paint(&self, program: &str, side: paint::Side) -> Option<&paint::Paint> {
        self.paints
            .iter()
            .find(|((name, known), _)| *name == program && *known == side)
            .map(|(_, paint)| paint)
    }

    /// For each pixel of the skin image, in rows from the top: how much of a layer over
    /// the base shows there, from 0 to `FADE`. It is the number of pixels to the border of
    /// the island. On an island that has a part of the head at a larger size, it is the
    /// value of the same place of the head island, so a layer does not fade where that
    /// island meets the head.
    pub fn fade(&self) -> &[u8] {
        &self.fade
    }

    /// The pixels near the seams of the body, in the order of their index.
    pub fn seams(&self) -> &[SeamPixel] {
        &self.seams
    }

    /// For each pixel of the skin image, in rows from the top: the number of pixels
    /// from the pixel to the border of its island, and not more than 255. A pixel that
    /// is not in an island has 0, also when a placement owns it.
    pub fn edge(&self) -> &[u8] {
        &self.edge
    }

    /// The identity of this layout. Two models with the same texture coordinates of
    /// the body have the same layout.
    pub fn key(&self) -> ContentDigest {
        self.key
    }

    /// For each pixel of the skin image, in rows from the top: the index of its
    /// placement in `PLACEMENTS`, or `NO_OWNER`.
    pub fn owners(&self) -> &[u8] {
        &self.owners
    }

    /// The placement that owns a pixel of the skin image.
    pub fn placement(&self, x: u32, y: u32) -> Option<&'static Placement> {
        let index = *self.owners.get((y * SIZE + x) as usize)?;
        PLACEMENTS.get(index as usize)
    }
}

/// One place of an edge of the body in the image: the island of the table, and the
/// points of the lower and the higher vertex of the edge.
type EdgePlace = (usize, Vec2, Vec2);

/// The pixels near the seams of the body. A seam is an edge of the body that two
/// polygons share with other texture coordinates: the edge has a place in the image at
/// each side. Each pixel of an island near a seam, and each pixel of the margin around
/// it, gets the nearest point of the seam at its side and the same point at the other
/// side. A seam that is not the nearest border of a pixel is not used for it: two
/// fingers that are near each other in the image do not mix.
fn seams(
    model: &BaseModel,
    found: &Islands,
    table: &[usize],
    islands: &[usize],
    owners: &[u8],
    edge: &[u8],
    outside: &[u8],
) -> Vec<SeamPixel> {
    let size = SIZE as usize;
    // For each edge of the body, by its two vertices: each place of it in the image.
    let mut places: BTreeMap<(u32, u32), Vec<EdgePlace>> = BTreeMap::new();
    for (polygon, island) in model.polygons.iter().zip(&found.of_polygon) {
        if *island == usize::MAX {
            continue;
        }
        let count = polygon.corners.len();
        for index in 0..count {
            let (a, b) = (polygon.corners[index], polygon.corners[(index + 1) % count]);
            if a.logical_vertex == b.logical_vertex {
                continue;
            }
            let (low, high) = if a.logical_vertex < b.logical_vertex {
                (a, b)
            } else {
                (b, a)
            };
            places
                .entry((low.logical_vertex, high.logical_vertex))
                .or_default()
                .push((
                    table[*island],
                    model.uvs[low.uv as usize] * SIZE as f32,
                    model.uvs[high.uv as usize] * SIZE as f32,
                ));
        }
    }
    let width = f32::from(STITCH);
    // The nearest seam of each pixel: its distance, and the two points.
    let mut nearest: BTreeMap<u32, (f32, Vec2, Vec2)> = BTreeMap::new();
    for sides in places.values() {
        let [first, second] = sides.as_slice() else {
            continue;
        };
        // An edge inside an island has the same points at both polygons.
        if first.1.distance(second.1) < 0.5 && first.2.distance(second.2) < 0.5 {
            continue;
        }
        for (own, twin) in [(first, second), (second, first)] {
            let (island, from, to) = *own;
            let along = to - from;
            let length = along.length_squared();
            if length == 0.0 {
                continue;
            }
            let low = (from.min(to) - width).floor().max(Vec2::ZERO);
            let high = (from.max(to) + width).ceil().min(Vec2::splat(SIZE as f32));
            for y in low.y as usize..high.y as usize {
                for x in low.x as usize..high.x as usize {
                    let pixel = y * size + x;
                    let owner = owners[pixel];
                    if owner == NO_OWNER || islands[owner as usize] != island {
                        continue;
                    }
                    let point = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let t = ((point - from).dot(along) / length).clamp(0.0, 1.0);
                    let on = from + along * t;
                    let distance = point.distance(on);
                    let border = if edge[pixel] > 0 {
                        edge[pixel]
                    } else {
                        outside[pixel]
                    };
                    if distance > width || distance > f32::from(border) + 1.5 {
                        continue;
                    }
                    let entry = nearest.entry(pixel as u32).or_insert((
                        f32::INFINITY,
                        Vec2::ZERO,
                        Vec2::ZERO,
                    ));
                    if distance < entry.0 {
                        *entry = (distance, on, twin.1 + (twin.2 - twin.1) * t);
                    }
                }
            }
        }
    }
    nearest
        .into_iter()
        .map(|(pixel, (distance, own, twin))| {
            let weight = if edge[pixel as usize] == 0 {
                255
            } else {
                ((1.0 - distance / width).clamp(0.0, 1.0) * 255.0).round() as u8
            };
            SeamPixel {
                pixel,
                own,
                twin,
                weight,
            }
        })
        .filter(|seam| seam.weight > 0)
        .collect()
}

/// The place in the head island of a point of an island that has a part of the head at
/// a larger size, in pixels of the skin image; `None` for a point of another island. An
/// island with both halves of a part, as the island of the lips, maps through its right
/// side, which goes on over the centre line: its halves meet on the centre line of the
/// head island.
pub fn on_head(placement: &Placement, point: Vec2) -> Option<Vec2> {
    let part = atlas::part(placement.region)?;
    let islands = ISLANDS
        .iter()
        .filter(|(_, region)| *region == placement.region)
        .count();
    let own = if islands == 1 {
        side(placement.region, false)
    } else {
        placement
    };
    Some(side(Region::Head, own.left).image_point(part.on_head(own.canvas_point(point))))
}

/// Move the parts of the head that get an island of their own (see `lips` and `eyes`)
/// in a model with the texture layout of `hm08`. Returns false, and changes nothing,
/// for each other model: also for a model that has the islands.
pub fn remap(model: &mut BaseModel) -> bool {
    // Each part moves, also after a part that did not.
    let moved = atlas::PARTS.map(|part| atlas::enlarge(model, &part));
    moved.contains(&true)
}

/// The region of the skin at a place of the texture of the body, for a model with the layout of
/// the painted skin. The boxes of the larger islands go around those of the smaller ones.
pub fn region_at(uv: Vec2) -> Option<Region> {
    let point = uv * SIZE as f32;
    let inside = ISLANDS.iter().filter(|([left, top, right, bottom], _)| {
        (*left..=*right).contains(&point.x) && (*top..=*bottom).contains(&point.y)
    });
    let area = |[left, top, right, bottom]: [f32; 4]| (right - left) * (bottom - top);
    inside
        .min_by(|a, b| area(a.0).total_cmp(&area(b.0)))
        .map(|(_, region)| *region)
}

/// Whether a base model can have the painted skin, or the reason that it cannot. This is the check
/// of [`layout`] without its images, which take a hundred times as long.
pub fn check(model: &BaseModel) -> Result<(), String> {
    static CHECKS: Mutex<BTreeMap<ContentDigest, Result<(), String>>> = Mutex::new(BTreeMap::new());
    let key = layout_key(model);
    let mut checks = CHECKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let check = checks.entry(key);
    check
        .or_insert_with(|| matched(&islands(model), &ISLANDS).map(drop))
        .clone()
}

/// The layout of a base model, or the reason that the model has no painted skin. A
/// layout is found one time for each different body layout and then kept.
pub fn layout(model: &BaseModel) -> Arc<Result<Layout, String>> {
    static LAYOUTS: Mutex<BTreeMap<ContentDigest, Arc<Result<Layout, String>>>> =
        Mutex::new(BTreeMap::new());
    // Share topology across changes to the fitted positions.
    let key = layout_key(model);
    let mut layouts = LAYOUTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(
        layouts
            .entry(key)
            .or_insert_with(|| Arc::new(Layout::of(model))),
    )
}

/// One triangle of a region on its canvas, with the place and the direction of the
/// surface at each corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideTriangle {
    /// The corners on the canvas, in pixels.
    pub canvas: [Vec2; 3],
    /// The corners of the body at rest, in meters.
    pub position: [Vec3; 3],
    /// The direction away from the surface at each corner: a unit vector.
    pub normal: [Vec3; 3],
}

/// The triangles of one region on its canvas, for a guide image that shows the shape
/// of the body: the polygons of the right side.
pub fn guide_triangles(model: &BaseModel, region: Region) -> Result<Vec<GuideTriangle>, String> {
    let found = islands(model);
    let table = matched(&found, &ISLANDS)?;
    // The direction at a vertex is the sum of the directions of its polygons, each
    // with the weight of its area.
    let mut normals = vec![Vec3::ZERO; model.logical_positions.len()];
    let position =
        |corner: &crate::geometry::Corner| model.logical_positions[corner.logical_vertex as usize];
    for (polygon, island) in model.polygons.iter().zip(&found.of_polygon) {
        if *island == usize::MAX {
            continue;
        }
        let first = position(&polygon.corners[0]);
        for corner in 1..polygon.corners.len() - 1 {
            let area = (position(&polygon.corners[corner]) - first)
                .cross(position(&polygon.corners[corner + 1]) - first);
            for used in [0, corner, corner + 1] {
                normals[polygon.corners[used].logical_vertex as usize] += area;
            }
        }
    }
    let mut triangles = Vec::new();
    for (polygon, island) in model.polygons.iter().zip(&found.of_polygon) {
        if *island == usize::MAX {
            continue;
        }
        let placement = placement_of(model, polygon, ISLANDS[table[*island]].1);
        if placement.region != region || placement.left {
            continue;
        }
        let points: Vec<Vec2> = polygon
            .corners
            .iter()
            .map(|corner| model.uvs[corner.uv as usize] * SIZE as f32)
            .collect();
        for corner in 1..polygon.corners.len() - 1 {
            let corners = [0, corner, corner + 1];
            triangles.push(GuideTriangle {
                canvas: corners.map(|corner| placement.canvas_point(points[corner])),
                position: corners.map(|corner| position(&polygon.corners[corner])),
                normal: corners.map(|corner| {
                    normals[polygon.corners[corner].logical_vertex as usize].normalize_or_zero()
                }),
            });
        }
    }
    Ok(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AssetId,
        geometry::{Corner, Polygon},
    };

    /// How the box model divides an island of the table into its sides: at a column with
    /// the right side before it, at a row with the left side before it (the head island
    /// lies on its side), or not.
    #[derive(Clone, Copy)]
    pub(crate) enum Split {
        Column(f32),
        Row(f32),
        Right,
        Left,
    }

    pub(crate) const SPLITS: [Split; 12] = [
        Split::Column(780.0),
        Split::Row(1058.0),
        Split::Right,
        Split::Left,
        Split::Right,
        Split::Left,
        Split::Column(1722.0),
        Split::Right,
        Split::Left,
        Split::Column(1788.0),
        Split::Right,
        Split::Left,
    ];

    /// A model with one quad for each side of each island of the table, as large as its
    /// box. The vertex 0 is on the right side of the body, 1 on the left side, and 2 on the
    /// centre line. `shift` moves the box of one island.
    pub(crate) fn boxes(shift: Option<(usize, f32)>) -> BaseModel {
        let mut uvs = Vec::new();
        let mut polygons = Vec::new();
        for (index, ((bounds, _), split)) in ISLANDS.iter().zip(SPLITS).enumerate() {
            let moved = shift
                .filter(|(island, _)| *island == index)
                .map_or(0.0, |(_, by)| by);
            let [x0, y0, x1, y1] = [bounds[0] + moved, bounds[1], bounds[2] + moved, bounds[3]];
            let (right, left, centre) = (0, 1, 2);
            // The corners of each quad, with their vertex.
            let quads = match split {
                Split::Right | Split::Left => {
                    let side = if matches!(split, Split::Right) {
                        right
                    } else {
                        left
                    };
                    vec![[
                        (x0, y0, side),
                        (x1, y0, side),
                        (x1, y1, side),
                        (x0, y1, side),
                    ]]
                }
                Split::Column(line) => vec![
                    [
                        (x0, y0, right),
                        (line, y0, centre),
                        (line, y1, centre),
                        (x0, y1, right),
                    ],
                    [
                        (line, y0, centre),
                        (x1, y0, left),
                        (x1, y1, left),
                        (line, y1, centre),
                    ],
                ],
                Split::Row(line) => vec![
                    [
                        (x0, y0, left),
                        (x1, y0, left),
                        (x1, line, centre),
                        (x0, line, centre),
                    ],
                    [
                        (x0, line, centre),
                        (x1, line, centre),
                        (x1, y1, right),
                        (x0, y1, right),
                    ],
                ],
            };
            // The quads of an island share their texture coordinates.
            let first = uvs.len();
            for quad in quads {
                let corners = quad
                    .into_iter()
                    .map(|(x, y, logical_vertex)| {
                        let place = Vec2::new(x, y) / SIZE as f32;
                        let uv = match uvs[first..].iter().position(|known| *known == place) {
                            Some(at) => first + at,
                            None => {
                                uvs.push(place);
                                uvs.len() - 1
                            }
                        };
                        Corner {
                            logical_vertex,
                            uv: uv as u32,
                        }
                    })
                    .collect();
                polygons.push(Polygon {
                    corners,
                    group: "body".into(),
                });
            }
        }
        // A helper polygon is not a part of the body: its island does not count.
        uvs.extend([Vec2::ZERO, Vec2::new(0.001, 0.0), Vec2::new(0.0, 0.001)]);
        polygons.push(Polygon {
            corners: (0..3)
                .map(|corner| Corner {
                    logical_vertex: 0,
                    uv: uvs.len() as u32 - 3 + corner,
                })
                .collect(),
            group: "helper-skirt".into(),
        });
        BaseModel {
            id: AssetId::new("test.core/models/boxes").unwrap(),
            digest: ContentDigest([0; 32]),
            logical_positions: vec![Vec3::NEG_X, Vec3::X, Vec3::ZERO],
            uvs,
            polygons,
            groups: BTreeMap::new(),
            visible_body_vertices: Vec::new(),
        }
    }

    #[test]
    fn each_canvas_has_the_pixels_of_its_island_and_a_margin() {
        // The box of each island of the table is in the canvas of its right placement,
        // or is the mirror image of it, with a margin of 3 to 5.5 pixels at each side.
        for ((bounds, region), split) in ISLANDS.into_iter().zip(SPLITS) {
            let corners = [
                Vec2::new(bounds[0], bounds[1]),
                Vec2::new(bounds[2], bounds[3]),
            ];
            let sides: &[bool] = match split {
                Split::Right => &[false],
                Split::Left => &[true],
                Split::Column(_) | Split::Row(_) => &[false, true],
            };
            for left in sides {
                let placement = *PLACEMENTS
                    .iter()
                    .find(|placement| placement.region == region && placement.left == *left)
                    .expect("a placement");
                let (width, height) = placement.region.size();
                let size = Vec2::new(width as f32, height as f32);
                let [a, b] = corners.map(|corner| placement.canvas_point(corner));
                let (low, high) = (a.min(b), a.max(b));
                // A half of a divided island ends at the mirror line, which is at the
                // right edge of the canvas: the other half is past that edge.
                let one = sides.len() == 1;
                let far = if one { size - high } else { Vec2::splat(4.0) };
                for margin in [low.x, low.y, far.x, far.y, size.y - high.y] {
                    assert!((3.0..5.5).contains(&margin), "{placement:?}: {margin}");
                }
            }
        }
    }

    #[test]
    fn the_left_side_shows_the_mirror_image_and_the_head_is_upright() {
        let [body, body_left, head, head_left] = [0, 1, 2, 3].map(|index| PLACEMENTS[index]);
        // The canvas pixel that has the centre of a pixel of the skin image.
        let pixel = |placement: Placement, x: u32, y: u32| {
            let at = placement.canvas_point(Vec2::new(x as f32, y as f32) + 0.5);
            (at.x.floor() as i32, at.y.floor() as i32)
        };
        // A pixel and its mirror pixel show the same canvas pixel.
        assert_eq!(pixel(body, 14, 49), (0, 0));
        assert_eq!(pixel(body, 779, 60), (765, 11));
        assert_eq!(pixel(body_left, 780, 60), (764, 11));
        assert_eq!(pixel(body_left, 1544, 49), (0, 0));
        // The top of the head is at the left end of its island: the top of the canvas.
        // The mirror line of the head is the row 1058: the right edge of the canvas.
        assert_eq!(pixel(head, 1309, 1747), (0, 0));
        assert_eq!(pixel(head, 2038, 1058), (689, 729));
        assert_eq!(pixel(head_left, 2038, 1057), (688, 729));
        assert_eq!(pixel(head_left, 1309, 369), (0, 0));
        // Points: the mirror line of the body is the same place for both sides.
        let line = Vec2::new(779.3265, 700.0);
        let (right, left) = (body.canvas_point(line), body_left.canvas_point(line));
        assert!((right - Vec2::new(765.3265, 651.0)).length() < 1e-3);
        assert!((left - right).length() < 0.4);
        // A pixel of the bleed is outside the canvas.
        assert_eq!(pixel(body, 10, 40), (-4, -9));

        // Normal directions. The mirror image has the opposite x.
        assert_eq!(body.turn([200, 90]), [200, 90]);
        assert_eq!(body_left.turn([200, 90]), [55, 90]);
        // On the head, "up" of the canvas is "left" of the skin image, and "right" of
        // the canvas (to the nose) is "up" of the image for the right half and "down"
        // for the left half.
        assert_eq!(head.turn([128, 255]), [0, 128]);
        assert_eq!(head.turn([255, 128]), [127, 255]);
        assert_eq!(head_left.turn([128, 255]), [0, 127]);
        assert_eq!(head_left.turn([255, 128]), [127, 0]);
        // A flat direction stays flat within one step of a byte.
        for placement in PLACEMENTS {
            let [red, green] = placement.turn([128, 128]);
            assert!((127..=128).contains(&red) && (127..=128).contains(&green));
        }
        // `image_point` undoes `canvas_point`, on swapped and on mirrored placements.
        for placement in PLACEMENTS {
            assert_eq!(placement.unturn(placement.turn([200, 90])), [200, 90]);
            let point = Vec2::new(1234.25, 567.75);
            let back = placement.image_point(placement.canvas_point(point));
            assert!((back - point).length() < 1e-3, "{placement:?}");
        }
    }

    /// The island of the left eye is the mirror image of the island of the right eye, and
    /// a point of each is at its place on its own half of the head.
    #[test]
    fn a_point_of_the_left_eyelids_is_on_the_left_half_of_the_head() {
        let (right, left) = (PLACEMENTS[14], PLACEMENTS[15]);
        let point = Vec2::new(197.0, 53.0);
        // The islands are 1551 pixels apart at their mirror line, and the left one is one
        // row higher.
        let twin = Vec2::new(1551.0 - point.x, point.y - 1.0);
        assert!((right.canvas_point(point) - left.canvas_point(twin)).length() < 1e-3);
        let (a, b) = (
            on_head(&right, point).unwrap(),
            on_head(&left, twin).unwrap(),
        );
        // The canvas place 160, 52 of the eyelids is three times as far from the left top
        // corner of the eye, after the margin of 4 pixels, as the head place 624, 397.
        let head = PLACEMENTS[2].canvas_point(a);
        assert!((head - Vec2::new(624.0, 397.0)).length() < 1e-3, "{head}");
        assert!((PLACEMENTS[3].canvas_point(b) - head).length() < 1e-3);
    }

    #[test]
    fn the_layout_gives_each_pixel_of_an_island_and_its_bleed_to_a_placement() {
        let model = boxes(None);
        let layout = Layout::of(&model).expect("layout");
        let name = |x: u32, y: u32| {
            layout
                .placement(x, y)
                .map(|placement| (placement.region, placement.left))
        };
        // The sides of the body meet at the column 780 and the head at the row 1058.
        assert_eq!(name(400, 900), Some((Region::Body, false)));
        assert_eq!(name(779, 900), Some((Region::Body, false)));
        assert_eq!(name(780, 900), Some((Region::Body, true)));
        assert_eq!(name(1800, 1058), Some((Region::Head, false)));
        assert_eq!(name(1800, 1057), Some((Region::Head, true)));
        assert_eq!(name(900, 1900), Some((Region::Hand, false)));
        assert_eq!(name(1300, 1900), Some((Region::Hand, true)));
        assert_eq!(name(200, 1900), Some((Region::Foot, false)));
        assert_eq!(name(600, 1900), Some((Region::Foot, true)));
        assert_eq!(name(1700, 1900), Some((Region::Mouth, false)));
        assert_eq!(name(1722, 1900), Some((Region::Mouth, true)));
        assert_eq!(name(90, 800), Some((Region::Socket, false)));
        assert_eq!(name(250, 800), Some((Region::Socket, true)));
        // The bleed: 8 pixels around an island, and no more.
        assert_eq!(name(18, 900), Some((Region::Body, false)));
        assert_eq!(name(11, 900), Some((Region::Body, false)));
        assert_eq!(name(10, 900), None);
        assert_eq!(name(2040, 300), None);
        // A pixel between two islands goes to the nearer island: the two feet are
        // 15 pixels apart.
        assert_eq!(name(396, 1900), Some((Region::Foot, false)));
        assert_eq!(name(402, 1900), Some((Region::Foot, true)));
        // The two hands are 33 pixels apart: the middle has no owner.
        assert_eq!(name(1142, 1900), Some((Region::Hand, false)));
        assert_eq!(name(1151, 1900), None);
        assert_eq!(name(1160, 1900), Some((Region::Hand, true)));
        // The helper polygon at the corner of the image owns nothing.
        assert_eq!(name(0, 0), None);
        assert_eq!(layout.owners().len(), (SIZE * SIZE) as usize);
        // The same model gives the kept layout.
        let kept = layout_of(&model);
        assert_eq!(*kept, layout);
        assert!(Arc::ptr_eq(&layout_arc(&model), &layout_arc(&model)));
    }

    fn layout_arc(model: &BaseModel) -> Arc<Result<Layout, String>> {
        layout(model)
    }

    fn layout_of(model: &BaseModel) -> Arc<Layout> {
        Arc::new(layout(model).as_ref().as_ref().expect("layout").clone())
    }

    #[test]
    fn a_model_with_another_texture_layout_has_no_layout() {
        // One island is moved by two pixels.
        let moved = Layout::of(&boxes(Some((4, 2.0)))).unwrap_err();
        assert!(moved.contains("is not in the skin layout"), "{moved}");
        // Half a pixel is inside the tolerance.
        assert!(Layout::of(&boxes(Some((4, 0.5)))).is_ok());
        // One island less: the quad of the right eye socket. The body and the head have
        // two quads each, the mouth has two.
        let mut fewer = boxes(None);
        fewer.polygons.remove(10);
        let error = Layout::of(&fewer).unwrap_err();
        assert!(error.contains("11 texture islands"), "{error}");
        assert!(layout(&fewer).is_err());
        assert!(guide_triangles(&fewer, Region::Head).is_err());
    }
}

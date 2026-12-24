//! The hair and the beard of a recipe after defaults, and the charts of the head on which they
//! grow. The `bevy_human_hair` crate generates both.
use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, ValidatedRecipe, Vec2, Vec3,
    face::{FaceKind, parse_color},
    geometry::BaseModel,
    profile::hm08::BODY,
    recipe::{BeardStyle, Body, Face, FaceInput, HairStyle, HumanRecipe, Skin},
    skin::STUBBLE,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

/// The package ID of the hair. No package has it.
pub const PACKAGE: &str = "human.hair";

/// The topology of the body of `hm08`, as [`scalp_topology`] gives it: 18958 logical
/// vertices and 13378 body polygons. Its hexadecimal form is
/// `f4d50d0d91af95f9ab0d3d533f3dd75ca6f0b8b64f0c10e0bf7d59c0389b59c3`.
const HM08_SCALP: ContentDigest = ContentDigest([
    0xf4, 0xd5, 0x0d, 0x0d, 0x91, 0xaf, 0x95, 0xf9, 0xab, 0x0d, 0x3d, 0x53, 0x3f, 0x3d, 0xd7, 0x5c,
    0xa6, 0xf0, 0xb8, 0xb6, 0x4f, 0x0c, 0x10, 0xe0, 0xbf, 0x7d, 0x59, 0xc0, 0x38, 0x9b, 0x59, 0xc3,
]);

/// The two hairs that a human can have. Each is a surface of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairKind {
    /// The hair on the scalp.
    Scalp,
    Beard,
}

impl HairKind {
    pub const ALL: [Self; 2] = [Self::Scalp, Self::Beard];

    /// The field of the recipe.
    pub fn field(self) -> &'static str {
        match self {
            Self::Scalp => "hair",
            Self::Beard => "beard",
        }
    }

    /// The pointer of the field in a recipe.
    pub fn pointer(self) -> &'static str {
        match self {
            Self::Scalp => "/hair",
            Self::Beard => "/beard",
        }
    }

    fn id(self, folder: &str) -> AssetId {
        let name = match self {
            Self::Scalp => "scalp",
            Self::Beard => "beard",
        };
        AssetId::new(format!("{PACKAGE}/{folder}/{name}")).expect("constant hair identifier")
    }

    /// The generated part of a human. The ID is not a package dependency.
    pub fn part(self) -> AssetId {
        self.id("parts")
    }

    pub fn of_part(part: &AssetId) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.part() == *part)
    }

    /// The material of the part. The colour of a beard can differ from that of the hair.
    pub fn material(self) -> AssetId {
        self.id("materials")
    }

    pub fn of_material(material: &AssetId) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.material() == *material)
    }
}

/// The style of a hair or of a beard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(untagged)]
pub enum Style {
    Hair(HairStyle),
    Beard(BeardStyle),
}

impl Style {
    pub fn kind(self) -> HairKind {
        match self {
            Self::Hair(_) => HairKind::Scalp,
            Self::Beard(_) => HairKind::Beard,
        }
    }

    /// The name in a recipe.
    pub fn name(self) -> &'static str {
        match self {
            Self::Hair(style) => style.name(),
            Self::Beard(style) => style.name(),
        }
    }

    /// The curl of a recipe that gives none.
    pub fn default_curl(self) -> f64 {
        match self {
            Self::Hair(style) => style.default_curl(),
            Self::Beard(style) => style.default_curl(),
        }
    }

    /// Whether the solver can move the hair. A short beard stays on the skin.
    pub fn moves(self) -> bool {
        match self {
            Self::Hair(_) => true,
            Self::Beard(style) => style == BeardStyle::LongBeard,
        }
    }
}

/// The hair or the beard of a recipe after defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct HairSpec {
    pub style: Style,
    /// The seed of the hair, or of the face when the hair has none.
    pub seed: u32,
    pub length: f32,
    pub density: f32,
    /// The curl of the hair, or of its style when the hair has none.
    pub curl: f32,
    /// How far the outline of the hair goes back at the temples, from 0 to 1. The body gives
    /// it: a little on a woman, more on a man, and more with age. A beard has 0.
    pub temples: f32,
    /// The colour as sRGB: that of the recipe, or that of the brows.
    pub tint: [u8; 3],
    pub gray: f32,
    pub motion: bool,
}

/// The inputs of the rest geometry of the hair. Colour and motion are not among them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct HairShape {
    pub style: Style,
    pub seed: u32,
    pub length: f32,
    pub density: f32,
    pub curl: f32,
    pub temples: f32,
}

impl HairSpec {
    /// The hair or the beard that a recipe asks for. A tint that is no colour counts as absent.
    pub fn of(recipe: &HumanRecipe, kind: HairKind) -> Option<Self> {
        let tint = |tint: &Option<String>| tint.as_deref().and_then(parse_color);
        let own = recipe.hair.as_ref();
        let color = || own.and_then(|hair| tint(&hair.tint));
        let color = || color().unwrap_or_else(|| default_tint(&recipe.face));
        match kind {
            HairKind::Scalp => own.map(|hair| Self {
                style: Style::Hair(hair.style),
                seed: hair.seed.unwrap_or(recipe.face.seed),
                length: hair.length as f32,
                density: hair.density as f32,
                curl: hair.curl.unwrap_or(hair.style.default_curl()) as f32,
                temples: temples(&recipe.body),
                tint: color(),
                gray: hair.gray as f32,
                motion: hair.motion,
            }),
            HairKind::Beard => recipe.beard.as_ref().map(|beard| Self {
                style: Style::Beard(beard.style),
                seed: beard.seed.unwrap_or(recipe.face.seed),
                length: beard.length as f32,
                density: beard.density as f32,
                curl: beard.curl.unwrap_or(match own.map(|hair| hair.style) {
                    // Coiled hair comes with a coiled beard.
                    Some(HairStyle::TightCoils) => 0.8,
                    _ => beard.style.default_curl(),
                }) as f32,
                temples: 0.0,
                tint: tint(&beard.tint).unwrap_or_else(|| warmer(color())),
                gray: beard.gray.or(own.map(|hair| hair.gray)).unwrap_or(0.0) as f32,
                motion: beard.motion,
            }),
        }
    }

    pub fn shape(&self) -> HairShape {
        HairShape {
            style: self.style,
            seed: self.seed,
            length: self.length,
            density: self.density,
            curl: self.curl,
            temples: self.temples,
        }
    }
}

/// The colour of a beard whose recipe gives none, from that of the hair: a little lighter and
/// warmer, as beards are. Below black hair the beard stays nearly black.
fn warmer(tint: [u8; 3]) -> [u8; 3] {
    let share = [0.08, 0.045, 0.02];
    let brightest = f32::from(tint[0].max(tint[1]).max(tint[2]));
    let much = (brightest / 40.0).clamp(0.3, 1.0);
    std::array::from_fn(|c| {
        let value = f32::from(tint[c]);
        (value + (255.0 - value) * share[c] * much).round() as u8
    })
}

/// How far the outline of the hair goes back at the temples of a body.
fn temples(body: &Body) -> f32 {
    let aged = ((body.age - 0.5) / 0.5).clamp(0.0, 1.0);
    let (woman, man) = (0.18 + 0.2 * aged, 0.5 + 0.7 * aged);
    (woman + (man - woman) * body.gender).clamp(0.0, 1.0) as f32
}

impl ValidatedRecipe {
    /// The hair after defaults, or `None` for a bare scalp.
    pub fn hair(&self) -> Option<HairSpec> {
        self.hair_of(HairKind::Scalp)
    }

    /// The beard after defaults, or `None` for a clean shaven face.
    pub fn beard(&self) -> Option<HairSpec> {
        self.hair_of(HairKind::Beard)
    }

    /// The hair or the beard after defaults.
    pub fn hair_of(&self, kind: HairKind) -> Option<HairSpec> {
        HairSpec::of(self.recipe(), kind)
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

/// The hair colours of the brows (`assets/ips/eyebrows.ips`): the two ends of each
/// range as sRGB, and the weight of each range.
const FAMILIES: [([u8; 3], [u8; 3], u32); 4] = [
    ([0x17, 0x10, 0x0c], [0x2a, 0x1c, 0x14], 45),
    ([0x2e, 0x1f, 0x14], [0x54, 0x38, 0x1f], 35),
    ([0x5a, 0x41, 0x28], [0x8a, 0x6a, 0x44], 14),
    ([0x6f, 0x6a, 0x66], [0x9a, 0x95, 0x90], 6),
];

/// The colour of untinted hair, as sRGB: the tint of the brows, or a colour of the brow
/// palette rolled from the seed of the brows.
pub fn default_tint(face: &Face) -> [u8; 3] {
    let brows = FaceKind::Eyebrows;
    if let Some(FaceInput::Color(text)) = brows.part(face).inputs.get("tint")
        && let Some(color) = parse_color(text)
    {
        return color;
    }
    let seed = brows.seed(face);
    let total: u32 = FAMILIES.iter().map(|f| f.2).sum();
    let mut pick = (mix(seed ^ 0x4841_4952) % u64::from(total)) as u32;
    let (low, high, _) = FAMILIES
        .iter()
        .find(|(.., weight)| {
            let found = pick < *weight;
            pick = pick.saturating_sub(*weight);
            found
        })
        .copied()
        .unwrap_or(FAMILIES[0]);
    let t = (mix(seed ^ 0x5348_4144) % 1024) as f32 / 1023.0;
    std::array::from_fn(|c| {
        (f32::from(low[c]) + (f32::from(high[c]) - f32::from(low[c])) * t).round() as u8
    })
}

/// A well mixed 64-bit value of a seed.
fn mix(seed: u32) -> u64 {
    let mut x = u64::from(seed).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The skin of a recipe with the roots of its hair and its beard: the layers [`SCALP`] and
/// [`STUBBLE`]. Each takes the seed, the colour and the shape of its hair, unless the recipe
/// sets them. Without hair the scalp is bare, unless the recipe names its layer: that is the skin
/// of a shaved head. A man without a beard has shaved it.
pub fn rooted_skin(recipe: &HumanRecipe) -> Skin {
    let mut skin = recipe.skin.clone();
    let number = |value: f32| FaceInput::Number(f64::from(value.clamp(0.0, 1.0)));
    for kind in HairKind::ALL {
        let Some(hair) = HairSpec::of(recipe, kind) else {
            continue;
        };
        // Thin hair shows more of the skin.
        let dense = hair.density - 1.0;
        let (name, own) = match hair.style {
            Style::Hair(style) => {
                let parted = [
                    HairStyle::LooseWaves,
                    HairStyle::WovenBraid,
                    HairStyle::LowKnot,
                    HairStyle::HalfTail,
                ];
                let parted = parted.contains(&style);
                let own = vec![
                    ("strength", number(0.62 + 0.3 * dense)),
                    ("part", number(f32::from(u8::from(parted)))),
                    ("temples", number(hair.temples)),
                    // Hair that is combed back shows its outline.
                    (
                        "bays",
                        number(f32::from(u8::from(style == HairStyle::TiedTail))),
                    ),
                ];
                (SCALP, own)
            }
            Style::Beard(style) => {
                // How dark the skin is, and how long the stubs are. A grown beard needs the
                // whole ground, which closes the skin between its hairs. A moustache and a goatee
                // need it only at their place: the face around them has a shaved beard.
                let (amount, length) = match style {
                    BeardStyle::Stubble => (0.8, 1.0),
                    BeardStyle::ShortBeard | BeardStyle::FullBeard | BeardStyle::LongBeard => {
                        (1.0, 0.8)
                    }
                    BeardStyle::Moustache => (0.25, 0.15),
                    BeardStyle::Goatee => (0.3, 0.2),
                };
                let mut own = vec![
                    ("amount", number(amount + 0.3 * dense)),
                    ("length", number(length)),
                ];
                if matches!(style, BeardStyle::Moustache | BeardStyle::Goatee) {
                    own.push(("lip", number(1.0 + 0.3 * dense)));
                }
                if style == BeardStyle::Goatee {
                    own.push(("chin", number(1.0 + 0.3 * dense)));
                }
                (STUBBLE, own)
            }
        };
        let [r, g, b] = hair.tint;
        let color = FaceInput::Color(format!("#{r:02x}{g:02x}{b:02x}"));
        let layer = skin.layers.entry(name.into()).or_default();
        layer.seed.get_or_insert(hair.seed);
        let shared = [("tint", color), ("gray", number(hair.gray))];
        for (name, value) in shared.into_iter().chain(own) {
            layer.inputs.entry(name.into()).or_insert(value);
        }
    }
    if HairSpec::of(recipe, HairKind::Beard).is_none() {
        shave(recipe, &mut skin);
    }
    skin
}

/// A man without a beard has shaved it: the roots show through the skin of his jaw and his upper
/// lip, the more the darker his hair is. The recipe can set the layer, or switch it off.
fn shave(recipe: &HumanRecipe, skin: &mut Skin) {
    let man = ((recipe.body.gender as f32 - 0.55) / 0.3).clamp(0.0, 1.0);
    if man == 0.0 && !skin.layers.contains_key(STUBBLE) {
        return;
    }
    let hair = HairSpec::of(recipe, HairKind::Scalp);
    let (tint, gray) = match &hair {
        Some(hair) => (hair.tint, hair.gray),
        None => (default_tint(&recipe.face), 0.0),
    };
    let [r, g, b] = tint;
    let light = (0.30 * f32::from(r) + 0.59 * f32::from(g) + 0.11 * f32::from(b)) / 255.0;
    let seed = skin.seed.unwrap_or(recipe.face.seed);
    let rolled = (mix(seed ^ 0x5348_4156) % 1024) as f32 / 1023.0;
    let shows = (1.2 - 1.4 * light).clamp(0.3, 1.1) * (1.0 - 0.4 * gray);
    let number = |value: f32| FaceInput::Number(f64::from(value.clamp(0.0, 1.0)));
    let layer = skin.layers.entry(STUBBLE.into()).or_default();
    for (name, value) in [
        ("amount", number(man * shows * (0.25 + 0.10 * rolled))),
        ("length", number(0.05 + 0.10 * rolled)),
        ("tint", FaceInput::Color(format!("#{r:02x}{g:02x}{b:02x}"))),
        ("gray", number(gray)),
    ] {
        layer.inputs.entry(name.into()).or_insert(value);
    }
}

/// The layer of the skin that shows the roots of the hair.
pub const SCALP: &str = "scalp";

/// The scalp chart: directions from the middle of the reference head of `hm08`, on which the
/// head is about a ball. A point of the scalp keeps its place on the chart on every body.
///
/// The chart unrolls around the crown. Its x axis runs to the left of the human and its y
/// axis to the forehead, and the distance from the middle is the angle from the crown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScalpChart {
    center: Vec3,
    axes: Vec3,
}

/// Vertices of `hm08` that lie at the ends of the axes of the chart: the tops of the ears,
/// the crown and the back of the head.
const EARS: [usize; 2] = [979, 7675];
const CROWN: usize = 881;
const BACK: usize = 962;

impl ScalpChart {
    /// The chart of the reference head. `None` for a model of another topology.
    pub fn new(reference: &[Vec3]) -> Option<Self> {
        if reference.len() != 18958 {
            return None;
        }
        let ears = EARS.map(|id| reference[id]);
        let width = ears[0].distance(ears[1]);
        let center = Self::center(ears);
        let axes = Vec3::new(
            0.5 * width,
            reference[CROWN].y - center.y,
            center.z - reference[BACK].z,
        );
        (axes.min_element() > 0.0).then_some(Self { center, axes })
    }

    /// The middle of a head, from the tops of its ears.
    pub fn center(ears: [Vec3; 2]) -> Vec3 {
        ears[0].midpoint(ears[1]) + Vec3::Z * ears[0].distance(ears[1]) * 0.037
    }

    /// The direction of a point of the reference head. It is about one long on the scalp.
    pub fn ray(&self, point: Vec3) -> Vec3 {
        (point - self.center) / self.axes
    }

    /// Whether a polygon with these directions lies on the scalp. The face, the neck and the
    /// folds of the ears do not. One ring of polygons past the hairline does, and the skin
    /// before the ear, where a sideburn grows.
    pub fn holds(rays: &[Vec3]) -> bool {
        !rays.iter().any(|p| {
            let before_ear = p.x.abs() > 0.80 && p.y > -0.60 && p.z > 0.02 && p.z < 0.52;
            let low = (p.y < -0.23 && p.z > -0.20) || (p.y < 0.04 && p.z > 0.48);
            p.y < -1.02 || p.x.abs() > 1.055 || (low && !before_ear)
        })
    }

    /// The place of a direction on the unrolled chart, in radians.
    pub fn disk(ray: Vec3) -> Vec2 {
        let horizontal = Vec2::new(ray.x, ray.z);
        horizontal.normalize_or_zero() * horizontal.length().atan2(ray.y)
    }
}

/// The chart of the beard: the lower face of the reference head of `hm08`, unrolled flat like a
/// mask. The mouth is a hole in it. The x axis runs to the left of the human and the y axis from
/// the nose over the chin and the throat to the neck. The unit is the width of the head, and a
/// length on the chart is about the length on the skin: a part of the skin gets longer or
/// shorter by a third at most. `scripts/beard-chart.py` made the table.
#[derive(Debug)]
pub struct BeardChart(BTreeMap<u32, Vec2>);

impl BeardChart {
    /// The first corner of the unit square of the chart, and its size.
    const CORNER: Vec2 = Vec2::new(-1.2, -0.2);
    const SIZE: Vec2 = Vec2::new(2.4, 1.3);

    pub fn hm08() -> &'static Self {
        static CHART: OnceLock<BeardChart> = OnceLock::new();
        CHART.get_or_init(|| {
            let table = include_bytes!("profile/hm08/beard.bin").as_chunks::<6>().0;
            let rows = table.iter().map(|&[a, b, c, d, e, f]| {
                let at = [[c, d], [e, f]].map(|v| f32::from(i16::from_le_bytes(v)) / 16384.0);
                (u32::from(u16::from_le_bytes([a, b])), Vec2::from(at))
            });
            Self(rows.collect())
        })
    }

    /// The place of a vertex of the body, or `None` for a vertex outside the chart.
    pub fn place(&self, vertex: u32) -> Option<Vec2> {
        self.0.get(&vertex).copied()
    }

    /// The place of a point of the unit square, which roots and canvases use.
    pub fn from_unit(at: Vec2) -> Vec2 {
        Self::CORNER + at * Self::SIZE
    }

    pub fn to_unit(place: Vec2) -> Vec2 {
        (place - Self::CORNER) / Self::SIZE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_beard_chart_is_the_same_on_both_sides() {
        let chart = BeardChart::hm08();
        assert_eq!(chart.0.len(), 1089);
        let places = chart.0.values().copied().collect::<Vec<_>>();
        for place in &places {
            let unit = BeardChart::to_unit(*place);
            assert!(unit.cmpge(Vec2::ZERO).all() && unit.cmple(Vec2::ONE).all());
            assert!(BeardChart::from_unit(unit).distance(*place) < 1e-6);
            let twin = *place * Vec2::new(-1.0, 1.0);
            assert!(places.iter().any(|p| p.distance(twin) < 1e-4), "{place}");
        }
    }

    #[test]
    fn a_beard_takes_what_it_does_not_set_from_the_hair() {
        let of = |text: &str| HairSpec::of(&recipe(text), HairKind::Beard).unwrap();
        let hair = r##","hair":{"style":"loose_waves","seed":7,"tint":"#a06030","gray":0.4}"##;
        let both = of(&format!(r##"{hair},"beard":{{"style":"full_beard"}}"##));
        // The beard is a little lighter and warmer.
        assert_eq!((both.tint, both.gray), ([0xa8, 0x67, 0x34], 0.4));
        assert_eq!(both.style, Style::Beard(BeardStyle::FullBeard));
        assert_eq!(both.curl, BeardStyle::FullBeard.default_curl() as f32);
        let own = r##"{"style":"goatee","tint":"#102030","gray":0}"##;
        let own = of(&format!(r##"{hair},"beard":{own}"##));
        assert_eq!((own.tint, own.gray), ([0x10, 0x20, 0x30], 0.0));
    }

    #[test]
    fn a_beard_has_a_shadow_on_the_skin() {
        let skin = |text: &str| rooted_skin(&recipe(text));
        let beard = |style: &str| {
            let layers = skin(&format!(
                r##","beard":{{"style":"{style}","tint":"#a06030"}}"##
            ))
            .layers;
            assert!(!layers.contains_key(SCALP));
            layers[STUBBLE].clone()
        };
        let amount = |style| match beard(style).inputs["amount"] {
            FaceInput::Number(amount) => amount,
            _ => panic!("a number"),
        };
        assert_eq!(
            beard("full_beard").inputs["tint"],
            FaceInput::Color("#a06030".into())
        );
        // A grown beard needs the whole ground. Around a goatee the face is shaved.
        assert!(amount("full_beard") > amount("stubble"));
        assert!(amount("stubble") > 2.0 * amount("goatee"));
        let whole = |style, place| beard(style).inputs.get(place) == Some(&FaceInput::Number(1.0));
        let places = |style| (whole(style, "lip"), whole(style, "chin"));
        assert_eq!(places("moustache"), (true, false));
        assert_eq!(places("goatee"), (true, true));
        assert_eq!(places("full_beard"), (false, false));
        // A recipe can set each value, or switch the layer off.
        let mut own = recipe(r##","beard":{"style":"stubble"}"##);
        let layer = own.skin.layers.entry(STUBBLE.into()).or_default();
        let set = FaceInput::Number(0.1);
        layer.inputs.insert("amount".into(), set.clone());
        layer.enabled = false;
        let layer = &rooted_skin(&own).layers[STUBBLE];
        assert_eq!((layer.enabled, &layer.inputs["amount"]), (false, &set));
        assert!(layer.inputs.contains_key("tint"));
    }

    #[test]
    fn a_man_without_a_beard_has_shaved_it() {
        let of = |gender: f64, more: &str| {
            let body = format!(r#","body":{{"gender":{gender}}}"#);
            rooted_skin(&recipe(&(body + more)))
        };
        let amount = |skin: &Skin| match skin.layers[STUBBLE].inputs["amount"] {
            FaceInput::Number(amount) => amount,
            FaceInput::Color(_) => panic!("a number"),
        };
        assert!(!of(0.0, "").layers.contains_key(STUBBLE));
        let hair = |tint: &str| {
            let hair = format!(r#","hair":{{"style":"textured_crop","tint":"{tint}"}}"#);
            amount(&of(1.0, &hair))
        };
        let (dark, fair) = (hair("#1c1511"), hair("#b89a6a"));
        assert!(
            (0.2..0.45).contains(&dark) && fair < 0.7 * dark,
            "{dark} {fair}"
        );
        // The recipe has the last word.
        let own = r#","skin":{"layers":{"stubble":{"enabled":false,"inputs":{"amount":0.5}}}}"#;
        let own = of(1.0, own);
        assert!(!own.layers[STUBBLE].enabled && amount(&own) == 0.5);
    }

    fn recipe(hair: &str) -> HumanRecipe {
        let text = format!(
            r##"{{"format":"bevy-human","id":"a","packages":[{{"id":"human.core","revision":"hm08-v1"}}],
            "model":"human.core/models/hm08"{hair}}}"##
        );
        HumanRecipe::from_json(&text).unwrap().into_recipe()
    }

    #[test]
    fn untinted_hair_follows_the_brows() {
        let mut face = Face {
            seed: 1289981416,
            ..Face::default()
        };
        let rolled = default_tint(&face);
        assert_eq!(rolled, default_tint(&face), "repeatable");
        assert!(
            FAMILIES
                .iter()
                .any(|(low, high, _)| (0..3).all(|c| (low[c]..=high[c]).contains(&rolled[c]))),
            "{rolled:?} is a brow colour"
        );
        let families = (0..64)
            .map(|seed| {
                default_tint(&Face {
                    seed,
                    ..Face::default()
                })
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert!(families.len() > 32, "the seed rolls varied colours");
        // An explicit brow tint wins, and the brows keep their inputs.
        face.eyebrows
            .inputs
            .insert("tint".into(), FaceInput::Color("#A06030".into()));
        assert_eq!(default_tint(&face), [0xa0, 0x60, 0x30]);
        assert_eq!(face.eyebrows.inputs.len(), 1);
    }

    #[test]
    fn the_scalp_has_the_roots_of_the_hair() {
        let layer = |recipe: &HumanRecipe| rooted_skin(recipe).layers[SCALP].clone();
        // A bare head has no roots, but a recipe can ask for those of a shaved one.
        let bare = recipe("");
        assert_eq!(rooted_skin(&bare), bare.skin);
        assert!(!crate::skin::layer(SCALP).unwrap().paints(None));
        let shaved = recipe(r##","skin":{"layers":{"scalp":{"inputs":{"strength":0.5}}}}"##);
        assert_eq!(rooted_skin(&shaved), shaved.skin);
        let hair = r##","hair":{"style":"loose_waves","seed":7,"tint":"#a06030"}"##;
        let own = layer(&recipe(hair));
        assert_eq!((own.enabled, own.seed), (true, Some(7)));
        assert_eq!(own.inputs["tint"], FaceInput::Color("#a06030".into()));
        // What the recipe sets stays.
        let both = format!(
            r##"{hair},"skin":{{"layers":{{"scalp":{{"seed":9,"inputs":{{"part":0}}}}}}}}"##
        );
        let set = layer(&recipe(&both));
        assert_eq!(
            (set.seed, &set.inputs["part"]),
            (Some(9), &FaceInput::Number(0.0))
        );
        assert_eq!(set.inputs["tint"], own.inputs["tint"]);
        // Only hair that is combed back has the large bays of the outline.
        for style in HairStyle::ALL {
            let bays = f64::from(u8::from(style == HairStyle::TiedTail));
            let own = recipe(&format!(r#","hair":{{"style":"{}"}}"#, style.name()));
            assert_eq!(layer(&own).inputs["bays"], FaceInput::Number(bays));
        }
    }
}

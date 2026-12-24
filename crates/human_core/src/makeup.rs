//! Makeup on the painted skin.
//!
//! Each part of the makeup is a layer of the painted skin (see [`Layer`]) with programs of its
//! own, from `assets/ips/makeup`. A part that a recipe does not name is not worn. Makeup lies on
//! the skin: where it covers a half of it, the colour, the gloss and the shade are half those of
//! the makeup. The makeup around the eyes is painted on the fitted lids: see [`EyeChart`]. The
//! lipstick is painted on the rings of the lips, as the lips of the skin are.
mod eyes;

pub use eyes::{CANVAS, EYE, EyeChart};

use crate::{
    face::InputKind,
    recipe::{Makeup, Skin, SkinLayer},
    skin::{Layer, PART, Paints, Program, Region},
};

/// The names of the layers begin with this. The rest is the name of the part in a recipe.
const PREFIX: &str = "makeup/";

macro_rules! program {
    ($name:expr, $file:literal, $region:ident, $paints:ident) => {
        Program {
            name: $name,
            region: Region::$region,
            top: 0,
            paints: Paints::$paints,
            bytes: include_bytes!(concat!("../programs/makeup/", $file, ".iprop")),
        }
    };
}

/// The four runs of a program that paints on the chart of the eyes: the fine colour and the
/// maps, on the islands of the lids and on the head around them. All of them have one canvas, so
/// the paint goes on over the border of the islands.
macro_rules! around_eyes {
    ($file:literal) => {
        &[
            program!(concat!($file, "_lids"), $file, Lids, Color),
            program!(concat!($file, "_lids_maps"), $file, Lids, Maps),
            program!(concat!($file, "_head"), $file, Head, Color),
            program!(concat!($file, "_head_maps"), $file, Head, Maps),
        ]
    };
}

/// The parts of the makeup in the order in which they are put on.
pub const LAYERS: &[Layer] = &[
    Layer {
        name: "makeup/eyeshadow",
        each_side: false,
        over_seams: true,
        dulls: false,
        on_request: true,
        inputs: &[
            ("tint", InputKind::Color),
            ("lid", InputKind::Color),
            ("strength", PART),
            ("height", PART),
            ("outer", PART),
            ("lower", PART),
            ("shimmer", PART),
        ],
        programs: around_eyes!("eyeshadow"),
    },
    Layer {
        name: "makeup/eyeliner",
        each_side: false,
        over_seams: true,
        dulls: false,
        on_request: true,
        inputs: &[
            ("tint", InputKind::Color),
            ("strength", PART),
            ("width", PART),
            ("wing", PART),
            ("lower", PART),
            ("smudge", PART),
        ],
        programs: around_eyes!("eyeliner"),
    },
    Layer {
        name: "makeup/lipstick",
        each_side: false,
        over_seams: true,
        dulls: false,
        on_request: true,
        inputs: &[
            ("tint", InputKind::Color),
            ("strength", PART),
            ("gloss", PART),
            ("fullness", PART),
        ],
        programs: &[
            program!("lipstick", "lipstick", Lips, Color),
            program!("lipstick_maps", "lipstick", Lips, Maps),
        ],
    },
];

/// The parts that a recipe names, with their names.
pub fn parts(makeup: &Makeup) -> impl Iterator<Item = (&'static str, &SkinLayer)> {
    [
        ("eyeshadow", &makeup.eyeshadow),
        ("eyeliner", &makeup.eyeliner),
        ("lipstick", &makeup.lipstick),
    ]
    .into_iter()
    .filter_map(|(name, part)| Some((name, part.as_ref()?)))
}

/// The layer of a part.
pub fn layer(part: &str) -> &'static Layer {
    LAYERS
        .iter()
        .find(|layer| layer.name.strip_prefix(PREFIX) == Some(part))
        .expect("each part of the makeup has a layer")
}

/// Whether a layer lies over the skin and covers its gloss as well as its colour.
pub fn covers(layer: &Layer) -> bool {
    layer.name.starts_with(PREFIX)
}

/// Whether a layer paints on the chart of the eyes.
pub fn around_eyes(layer: &Layer) -> bool {
    covers(layer)
        && layer
            .programs
            .iter()
            .any(|program| program.region == Region::Lids)
}

/// A skin with the makeup of a recipe over it.
pub(crate) fn put_on(mut skin: Skin, makeup: Option<&Makeup>) -> Skin {
    let Some(makeup) = makeup else {
        return skin;
    };
    for (name, part) in parts(makeup) {
        let mut part = part.clone();
        part.seed = part.seed.or(makeup.seed);
        // A lipstick ends where the red of the lips ends, unless the recipe says otherwise.
        if name == "lipstick"
            && let Some(red) = skin.inputs.get("lip_fullness")
        {
            let own = part.inputs.entry("fullness".into());
            own.or_insert_with(|| red.clone());
        }
        skin.layers.insert(format!("{PREFIX}{name}"), part);
    }
    skin
}

/// Whether a skin wears makeup that is painted on the chart of the eyes.
fn reaches_eyes(skin: &Skin) -> bool {
    LAYERS
        .iter()
        .any(|layer| around_eyes(layer) && layer.paints(skin.layers.get(layer.name)))
}

impl crate::build::ResolvedHuman {
    /// The identity of the body when the skin wears makeup around its eyes. That makeup is
    /// fitted to the lids, so its images belong to this body. `None` for any other skin.
    pub fn makeup_body(&self) -> crate::HumanResult<Option<crate::ContentDigest>> {
        let skin = crate::skin::resolved(self.recipe.recipe());
        if !reaches_eyes(&skin) || crate::skin::rest_face(&self.model).is_none() {
            return Ok(None);
        }
        Ok(Some(self.product_keys()?.body))
    }

    /// The chart of the makeup around the eyes on the fitted body. `None` when
    /// [`Self::makeup_body`] is `None`.
    pub fn eye_chart(&self) -> crate::HumanResult<Option<EyeChart>> {
        let (Some(key), Some(assets)) = (self.makeup_body()?, &self.body) else {
            return Ok(None);
        };
        let recipe = self.recipe.recipe();
        let layout = crate::skin::layout(&self.model);
        let (Ok(layout), Some(entry)) = (layout.as_ref(), self.catalog.models.get(&recipe.model))
        else {
            return Ok(None);
        };
        let positions = crate::deform::fitted_positions(recipe, entry, &self.model, assets)?;
        Ok(EyeChart::new(&self.model, layout, &positions, key))
    }
}

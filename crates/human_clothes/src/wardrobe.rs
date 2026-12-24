//! The programs of the wardrobe: tiles of fabric, trims and the patterns of the garments.
//!
//! The sources are in `assets/ips/clothes` and compile to the files in `programs` with
//! `scripts/build-ips.sh`. A package build runs each program once at seed 1; a game never
//! runs them.

/// A compiled program.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    pub name: &'static str,
    pub bytes: &'static [u8],
}

macro_rules! programs {
    ($folder:literal: $($name:literal),* $(,)?) => {
        &[$(Program {
            name: $name,
            bytes: include_bytes!(concat!("../programs/", $folder, "/", $name, ".iprop")),
        }),*]
    };
}

/// The tiling fabrics. A pattern program names them by their place in this list.
pub const FABRICS: &[Program] = programs!["fabrics": "linen", "wool", "thread", "leather", "iron", "mail", "fur", "glass", "wood"];

/// The trims, in the order of their strips. `finishes` in a pattern program names them by
/// their place in this list.
pub const TRIMS: &[Program] = programs![
    "trims": "hem", "lozenge", "scroll", "binding", "strap", "cord", "sole", "fur", "vine", "braid",
];

/// The tile that breaks up wear and dirt.
pub const GRIME: Program = Program {
    name: "grime",
    bytes: include_bytes!("../programs/fabrics/grime.iprop"),
};

/// The tile with the creases of worn cloth.
pub const CRUMPLE: Program = Program {
    name: "crumple",
    bytes: include_bytes!("../programs/fabrics/crumple.iprop"),
};

/// The body that a garment is sewn on. It fits every other body too, but looks best on bodies
/// like this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FormKind {
    Woman,
    Man,
}

impl FormKind {
    pub const ALL: [Self; 2] = [Self::Woman, Self::Man];

    /// The value of `body.age` of each form. A form is an adult of about 25 years: a value below
    /// 0.5 mixes in the shape of a child.
    pub const AGE: f64 = 0.5;

    /// The values of `body.gender`, `body.muscle` and `body.weight` of the form.
    pub fn body(self) -> [f64; 3] {
        match self {
            Self::Woman => [0.0, 0.5, 0.45],
            Self::Man => [1.0, 0.65, 0.5],
        }
    }
}

/// A garment of the wardrobe.
#[derive(Clone, Copy, Debug)]
pub struct Garment {
    /// The last part of its asset ID.
    pub name: &'static str,
    /// The name of its program, without the folder and the extension.
    pub file: &'static str,
    pub program: &'static [u8],
    /// The inputs of the program that make this garment. Two garments can share a program: a
    /// bodice of wool and one of leather.
    pub inputs: &'static [(&'static str, f32)],
    pub form: FormKind,
    /// The body part that scales the distances to the body: see `dimension_scales`.
    pub dimension: &'static str,
    /// Garments with a larger number lie outside of those with a smaller one.
    pub z_depth: i32,
    /// The garments that it is sewn over. It does not need them to be worn.
    pub over: &'static [&'static str],
}

macro_rules! garments {
    ($($name:literal $file:literal $({$($input:literal = $value:literal),*})? $form:ident $dimension:literal $depth:literal [$($over:literal),*];)*) => {
        &[$(Garment {
            name: $name,
            file: $file,
            program: include_bytes!(concat!("../programs/patterns/", $file, ".iprop")),
            inputs: &[$($(($input, $value)),*)?],
            form: FormKind::$form,
            dimension: $dimension,
            z_depth: $depth,
            over: &[$($over),*],
        }),*]
    };
}

/// All garments that are sewn from patterns: the name, the program with its inputs, the form, the
/// dimension, the depth, and the garments under it. A garment comes after those that it lies over.
pub const GARMENTS: &[Garment] = garments![
    "leather-boots" "leather_boots" Woman "Foot" 150 [];
    "linen-underdress" "linen_underdress" Woman "Torso" 160 ["leather-boots"];
    "wool-dress" "wool_dress" Woman "Torso" 200 ["linen-underdress"];
    "satchel-belt" "satchel_belt" Woman "Torso" 400 ["linen-underdress", "wool-dress"];
    "hooded-cloak" "hooded_cloak" Woman "Torso" 500 ["wool-dress"];
    "silver-circlet" "silver_circlet" Woman "Head" 600 [];
    "silver-necklace" "silver_necklace" Woman "Torso" 80 [];
    "leg-wraps" "leg_wraps" Woman "Leg" 120 [];
    "ankle-boots" "leather_boots" {"ankle" = 1.0} Woman "Foot" 150 [];
    "linen-blouse" "linen_blouse" Woman "Torso" 90 [];
    "rolled-blouse" "linen_blouse" {"rolled" = 1.0} Woman "Torso" 90 [];
    "gathered-skirt" "gathered_skirt" Woman "Torso" 170 ["ankle-boots", "leg-wraps"];
    "petticoat" "circle_skirt" {"petticoat" = 1.0} Woman "Torso" 165 ["ankle-boots"];
    "circle-skirt" "circle_skirt" Woman "Torso" 172 ["petticoat"];
    "laced-bodice" "laced_bodice" Woman "Torso" 200 ["gathered-skirt"];
    "leather-bodice" "laced_bodice" {"leather" = 1.0} Woman "Torso" 200 ["gathered-skirt"];
    "patched-apron" "patched_apron" Woman "Torso" 230 ["gathered-skirt", "laced-bodice"];
    "plain-bracers" "leather_bracers" {"gloves" = 0.0, "plain" = 1.0} Woman "Arm" 310 [];
    "linen-gown" "linen_underdress" {"short" = 1.0} Woman "Torso" 160 ["leather-boots"];
    "coat-dress" "wool_dress" {"coat" = 1.0} Woman "Torso" 200 ["linen-gown"];
    "wool-hood" "hooded_cape" {"open" = 1.0} Woman "Torso" 340 ["coat-dress"];
    "shoulder-strap" "crossed_straps" {"single" = 1.0} Woman "Torso" 380 ["coat-dress", "wool-hood"];
    "bodice-strap" "crossed_straps" {"single" = 1.0} Woman "Torso" 380 ["laced-bodice"];
    "rope-belt" "rope_belt" Woman "Torso" 400 ["gathered-skirt", "laced-bodice", "patched-apron"];
    "sack-and-comb" "belt_things" {"sack" = -34.0, "comb" = 33.0} Woman "Torso" 410 ["gathered-skirt", "laced-bodice", "patched-apron"];
    "vial-belt" "hunter_belt" {"pouch" = -138.0, "other_pouch" = 128.0, "ring" = 0.0, "vials" = -42.0, "end" = 0.0} Woman "Torso" 405 ["gathered-skirt", "laced-bodice", "patched-apron"];
    "herb-bundle" "belt_things" {"herbs" = 44.0} Woman "Torso" 410 ["gathered-skirt", "laced-bodice", "patched-apron"];
    "shears" "belt_things" {"shears" = 25.0} Woman "Torso" 410 ["gathered-skirt", "laced-bodice", "patched-apron"];
    "linen-shirt" "linen_shirt" Man "Torso" 90 [];
    "wool-trousers" "wool_trousers" Man "Leg" 100 [];
    "patched-trousers" "wool_trousers" {"patched" = 1.0} Man "Leg" 100 [];
    "loose-shirt" "loose_shirt" Man "Torso" 110 ["wool-trousers"];
    "rolled-shirt" "loose_shirt" {"rolled" = 1.0} Man "Torso" 110 ["wool-trousers"];
    "low-boots" "leather_boots" {"ankle" = 1.0} Man "Foot" 150 [];
    "calf-wraps" "leg_wraps" Man "Leg" 120 [];
    "corded-gaiters" "leg_wraps" {"corded" = 1.0} Man "Leg" 140 [];
    "torn-vest" "open_vest" Man "Torso" 210 ["loose-shirt"];
    "fine-shirt" "loose_shirt" {"fine" = 1.0} Man "Torso" 110 ["wool-trousers"];
    "waistcoat" "open_vest" {"fine" = 1.0} Man "Torso" 210 ["fine-shirt"];
    "cloth-sash" "cloth_sash" Man "Torso" 395 ["fine-shirt", "waistcoat"];
    "stitched-cuirass" "stitched_cuirass" Man "Torso" 300 [];
    "collar-shirt" "loose_shirt" {"collar" = 1.0} Man "Torso" 110 ["wool-trousers"];
    "leather-jerkin" "stitched_cuirass" {"neat" = 1.0} Man "Torso" 300 [];
    "shoulder-plates" "shoulder_plates" Man "Torso" 360 ["loose-shirt", "stitched-cuirass"];
    "habit" "linen_underdress" {"plain" = 1.0} Man "Torso" 160 ["calf-wraps", "low-boots"];
    "short-tunic" "wool_dress" {"coat" = 1.0, "plain" = 1.0} Man "Torso" 200 ["habit"];
    "scapular" "scapular" Man "Torso" 240 ["habit", "short-tunic"];
    "hooded-cape" "hooded_cape" Man "Torso" 340 ["short-tunic", "scapular"];
    "double-girdle" "rope_belt" {"twice" = 1.0} Man "Torso" 400 ["habit", "short-tunic", "scapular"];
    "sacks-and-beads" "belt_things" {"sack" = -36.0, "other_sack" = 68.0, "beads" = 32.0} Man "Torso" 410 ["habit", "short-tunic", "scapular"];
    "rope-girdle" "rope_belt" {"aside" = 56.0} Man "Torso" 400 ["loose-shirt", "torn-vest"];
    "spoon-and-sack" "belt_things" {"spoon" = -30.0, "sack" = 52.0} Man "Torso" 410 ["loose-shirt", "torn-vest"];
    "cuffed-boots" "cuffed_boots" Man "Foot" 150 [];
    "quilted-coat" "quilted_coat" Man "Torso" 200 [];
    "mail-skirt" "mail_skirt" Man "Torso" 250 ["quilted-coat"];
    "leather-cuirass" "leather_cuirass" Man "Torso" 300 ["quilted-coat"];
    "leather-bracers" "leather_bracers" Man "Arm" 310 [];
    "wound-bracers" "leather_bracers" {"gloves" = 0.0, "wound" = 1.0} Man "Arm" 310 [];
    "fur-mantle" "fur_mantle" Man "Torso" 350 ["quilted-coat", "leather-cuirass"];
    "crossed-straps" "crossed_straps" Man "Torso" 380 ["quilted-coat", "leather-cuirass", "fur-mantle"];
    "hunter-belt" "hunter_belt" Man "Torso" 400 ["quilted-coat", "mail-skirt"];
    "robber-belt" "hunter_belt" {"pouch" = -66.0, "ring" = 0.0, "vials" = 0.0, "third" = 1.0} Man "Torso" 400 ["loose-shirt", "stitched-cuirass"];
    "sack-and-rope" "belt_things" {"sack" = -27.0, "coil" = 58.0} Man "Torso" 410 ["loose-shirt", "stitched-cuirass"];
];

/// All programs of the wardrobe with their folders and names, each of them once.
pub fn programs() -> impl Iterator<Item = (&'static str, &'static str, &'static [u8])> {
    let list = |folder, programs: &'static [Program]| {
        programs.iter().map(move |p| (folder, p.name, p.bytes))
    };
    list("fabrics", FABRICS)
        .chain([GRIME, CRUMPLE].map(|p| ("fabrics", p.name, p.bytes)))
        .chain(list("trims", TRIMS))
        .chain(
            GARMENTS
                .iter()
                .enumerate()
                .filter(|(i, g)| GARMENTS[..*i].iter().all(|other| other.file != g.file))
                .map(|(_, g)| ("patterns", g.file, g.program)),
        )
}

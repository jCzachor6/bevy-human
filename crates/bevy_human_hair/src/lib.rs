//! Scalp hair for `bevy_human`.
//!
//! The builder has no engine dependency. It takes the hair of a validated recipe
//! ([`HairSpec`]), a [`GuideLayout`] and a [`FiberAtlas`] from the embedded Infinite Props
//! programs or from the host, and the fitted scalp of a body ([`ScalpInput`]). It gives a
//! [`HairBuild`] that one shape on one body, rig and proxy shares. A [`HairFrame`] carries
//! the per-actor input of the motion.
//!
//! [`FiberImages`] prepares the atlas for a renderer, [`strand_attributes`] recovers the
//! per-vertex values of the hair material from any hair surface, fresh or baked, and
//! [`HairLook`] gives the colour of the fibers.
//!
//! Features: `ips` runs the embedded programs. `render` adds the Bevy plugin and the
//! hair material. `motion` needs `render` and moves the hair on the GPU.
//!
//! See [`STYLES`] for the styles with an embedded layout.

pub mod build;
mod chart;
mod contact;
pub mod frame;
#[cfg(feature = "ips")]
pub mod ips;
pub mod layout;
pub mod levels;
pub mod look;
pub mod maps;
#[cfg(feature = "motion")]
pub mod motion;
pub mod pack;
mod paths;
#[cfg(feature = "render")]
pub mod render;
mod ribbons;
pub mod scalp;
pub mod strips;

pub use build::{
    GuideBinding, HairBuild, HairBundle, HairGuide, HairLayer, HairRow, HairStrip, HairSurface,
    asset, fit, image_key, material,
};
pub use frame::HairFrame;
pub use human_core::{
    hair::{HairShape, HairSpec},
    recipe::{Hair, HairStyle},
};
pub use layout::{FiberAtlas, FiberMap, Guide, GuideLayout, Knot};
pub use look::HairLook;
pub use maps::FiberImages;
#[cfg(feature = "motion")]
pub use motion::{HairBody, HairBytes, HairMotion, HairMotionStatus, HairObstacle, HairRig};
pub use pack::PackedHair;
#[cfg(feature = "render")]
pub use render::{HairMaterial, HairPlugin, HairRenderer, HairView};
pub use scalp::{ScalpInput, ScalpLandmarks};
pub use strips::{StrandAttributes, strand_attributes};

use human_core::{ContentDigest, ErrorCode, HumanError};
use std::sync::OnceLock;

/// The styles that this generator builds. A recipe can select each style of
/// [`HairStyle::ALL`], and its hair is built when the style is here.
pub const STYLES: &[HairStyle] = &HairStyle::ALL;

/// The version of the scalp chart. A change to the chart or to its landmarks changes it.
const CHART_VERSION: u32 = 1;

/// The compiled programs of the hair, by name. Every build embeds them. Running them
/// needs the feature `ips`.
const FIBERS: &[u8] = include_bytes!("../programs/fibers.iprop");
const PROGRAMS: &[(&str, &[u8])] = &[
    ("fibers", FIBERS),
    ("hairline", include_bytes!("../programs/hairline.iprop")),
    (
        "loose_waves",
        include_bytes!("../programs/loose_waves.iprop"),
    ),
    (
        "textured_crop",
        include_bytes!("../programs/textured_crop.iprop"),
    ),
    ("tied_tail", include_bytes!("../programs/tied_tail.iprop")),
    (
        "tight_coils",
        include_bytes!("../programs/tight_coils.iprop"),
    ),
    (
        "woven_braid",
        include_bytes!("../programs/woven_braid.iprop"),
    ),
];

/// The identity of this generator: its name and version, the version of the scalp chart
/// and the content of each embedded program. The build key and the hair product key of a
/// human with hair include it. Features do not change it, so a server without `ips` and a
/// client with it compute the same keys.
pub fn generator() -> ContentDigest {
    static GENERATOR: OnceLock<ContentDigest> = OnceLock::new();
    *GENERATOR.get_or_init(|| {
        let mut text = format!(
            "{} {}\nchart {CHART_VERSION}\n",
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION")
        );
        text.push_str(include_str!("../programs/sources.sha256"));
        for (name, digest) in programs() {
            text.push_str(&format!("{name} {digest}\n"));
        }
        ContentDigest::of(text.as_bytes())
    })
}

/// The compiled programs by name, each with the digest of its content.
pub fn programs() -> impl Iterator<Item = (&'static str, ContentDigest)> {
    let programs = PROGRAMS.iter();
    programs.map(|(name, bytes)| (*name, ContentDigest::of(bytes)))
}

/// An error of the hair at the pointer `/hair`.
pub(crate) fn error(code: ErrorCode, message: impl Into<String>) -> HumanError {
    HumanError::new(code, "/hair", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_programs_and_imports_match_the_manifests() {
        assert_eq!(generator(), generator());
        let manifest = PROGRAMS
            .iter()
            .map(|(name, bytes)| format!("{}  {name}.iprop\n", ContentDigest::of(bytes)))
            .collect::<String>();
        assert_eq!(manifest, include_str!("../programs/programs.sha256"));
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ips/hair");
        if !dir.is_dir() {
            return;
        } // Packaged crate
        let mut files = std::fs::read_dir(dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|f| f.extension().is_some_and(|s| s == "ips"))
            .collect::<Vec<_>>();
        files.sort();
        let mut bytes = Vec::new();
        for path in files {
            bytes.extend(path.file_name().unwrap().as_encoded_bytes());
            bytes.push(0);
            bytes.extend(std::fs::read(path).unwrap());
            bytes.push(0);
        }
        assert_eq!(
            ContentDigest::of(&bytes).to_string(),
            include_str!("../programs/sources.sha256").trim(),
            "run scripts/build-ips.sh with SDK 2.1.2"
        );
    }
}

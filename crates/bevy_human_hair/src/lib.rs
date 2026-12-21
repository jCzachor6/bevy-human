//! Scalp hair for `bevy_human`.
//!
//! The builder has no engine dependency. It takes the hair of a validated recipe
//! ([`HairSpec`]), a [`GuideLayout`] and a [`FiberAtlas`] from the embedded Infinite Props
//! programs or from the host, and the fitted scalp of a body ([`ScalpInput`]). It gives a
//! [`HairBuild`] that one shape on one body, rig and proxy shares. A [`HairFrame`] carries
//! the per-actor input of the motion.
//!
//! Features: `ips` runs the embedded programs. `render` adds the Bevy plugin.
//! `motion` adds the simulation on the GPU and needs `render`.
//!
//! This release has the data of each step and the identity of the generator. It has no
//! hair programs yet, so it builds no style: see [`STYLES`].

pub mod build;
pub mod frame;
#[cfg(feature = "ips")]
pub mod ips;
pub mod layout;
#[cfg(feature = "render")]
mod render;
pub mod scalp;

pub use build::{GuideBinding, HairBuild, HairLayer, HairSurface};
pub use frame::{HairContact, HairFrame};
pub use human_core::{
    hair::{HairShape, HairSpec},
    recipe::{Hair, HairStyle},
};
pub use layout::{FiberAtlas, FiberMap, Guide, GuideLayout, Knot};
#[cfg(feature = "render")]
pub use render::{HairPlugin, HairRenderer};
pub use scalp::{ScalpInput, ScalpLandmarks};

use human_core::{ContentDigest, ErrorCode, HumanError};
use std::sync::OnceLock;

/// The styles that this generator builds. A recipe can select each style of
/// [`HairStyle::ALL`], and its hair is built when the style is here.
pub const STYLES: &[HairStyle] = &[];

/// The version of the scalp chart. A change to the chart or to its landmarks changes it.
const CHART_VERSION: u32 = 1;

/// The compiled programs of the hair, by name. Every build embeds them. Running them
/// needs the feature `ips`.
const PROGRAMS: &[(&str, &[u8])] = &[];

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
        for (name, bytes) in PROGRAMS {
            text.push_str(&format!("{name} {}\n", ContentDigest::of(bytes)));
        }
        ContentDigest::of(text.as_bytes())
    })
}

/// An error of the hair at the pointer `/hair`.
pub(crate) fn error(code: ErrorCode, message: impl Into<String>) -> HumanError {
    HumanError::new(code, "/hair", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identity_is_stable_and_names_this_release() {
        assert_eq!(generator(), generator());
        let text = format!("bevy_human_hair {}\nchart 1\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(generator(), ContentDigest::of(text.as_bytes()));
    }
}

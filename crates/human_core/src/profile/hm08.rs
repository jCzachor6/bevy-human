//! MakeHuman hm08 helper groups, UV layout, and supported simulation assets.
pub mod calibration;
pub(crate) mod eyelids;
pub(crate) mod face;
pub mod layout;

use crate::HumanRecipe;

pub const MODEL: &str = "human.core/models/hm08";
pub const TUNIC: &str = "human.wardrobe/clothes/tunic";
pub const WARDROBE_REVISION: &str = "generated-hm08-v3";
pub const BELT: &str = "belt";
pub const BODY: &str = "body";
pub const UPPER_TEETH: &str = "helper-upper-teeth";
pub const LOWER_TEETH: &str = "helper-lower-teeth";
pub const TONGUE: &str = "helper-tongue";
/// Right is the side of negative X.
pub const SIDES: [(&str, f32); 2] = [("helper-r-eye", -1.0), ("helper-l-eye", 1.0)];
pub const LASHES: [[&str; 2]; 2] = [
    ["helper-r-eyelashes-1", "helper-r-eyelashes-2"],
    ["helper-l-eyelashes-1", "helper-l-eyelashes-2"],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Simulation {
    pub cloth: bool,
    pub jelly: bool,
}

impl Simulation {
    /// Resolve all asset-side requirements, even for solvers enabled by the host later.
    pub fn resolve(recipe: &HumanRecipe) -> Self {
        let pinned = |id: &str, revision: &str| {
            recipe
                .packages
                .iter()
                .any(|p| p.id.as_str() == id && p.revision == revision)
        };
        if recipe.model.as_str() != MODEL
            || recipe.geometry.proxy.is_some()
            || !pinned("human.core", "hm08-v1")
            || recipe
                .rig
                .as_ref()
                .is_none_or(|r| r.asset.as_str() != super::ual1::RIG)
        {
            return Self::default();
        }
        let wardrobe = pinned("human.wardrobe", WARDROBE_REVISION);
        let enabled = || recipe.attachments.iter().filter(|a| a.enabled);
        Self {
            cloth: wardrobe && enabled().any(|a| a.asset.as_str() == TUNIC),
            jelly: recipe.body.age >= 0.5,
        }
    }
}

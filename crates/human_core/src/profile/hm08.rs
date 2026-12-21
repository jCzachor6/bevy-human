//! MakeHuman hm08 helper groups, UV layout, and supported simulation assets.
pub(crate) mod eyelids;
pub(crate) mod face;
mod hair;
pub(crate) use hair::fit_hair;
pub mod layout;

use crate::{HumanRecipe, recipe::AttachmentSlot};

pub const MODEL: &str = "human.core/models/hm08";
pub const TUNIC: &str = "human.wardrobe/clothes/tunic";
pub const WARDROBE_REVISION: &str = "generated-hm08-v2";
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
    pub hair: Option<Hair>,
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
        let hair = enabled()
            .find(|a| a.slot == AttachmentSlot::Hair)
            .and_then(|a| {
                [
                    Hair::Long,
                    Hair::Short,
                    Hair::Ponytail,
                    Hair::Braid,
                    Hair::Afro,
                ]
                .into_iter()
                .find(|k| {
                    k.asset() == a.asset.as_str()
                        && if k.flowing() {
                            pinned("human.hair", "system-20240414-hm08-v2")
                        } else {
                            wardrobe
                        }
                })
            });
        Self {
            cloth: wardrobe && enabled().any(|a| a.asset.as_str() == TUNIC),
            jelly: recipe.body.age >= 0.5,
            hair,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hair {
    Long,
    Short,
    Ponytail,
    Braid,
    Afro,
}
impl Hair {
    pub fn logical_vertices(self) -> usize {
        match self {
            Self::Long => 3239,
            Self::Short => 2984,
            Self::Ponytail => 3718,
            Self::Braid => 4493,
            Self::Afro => 2196,
        }
    }

    pub fn asset(self) -> &'static str {
        match self {
            Self::Long => "human.hair/hair/long",
            Self::Short => "human.wardrobe/hair/short",
            Self::Ponytail => "human.hair/hair/ponytail",
            Self::Braid => "human.hair/hair/braid",
            Self::Afro => "human.wardrobe/hair/afro",
        }
    }
    pub fn flowing(self) -> bool {
        matches!(self, Self::Long | Self::Ponytail | Self::Braid)
    }
}

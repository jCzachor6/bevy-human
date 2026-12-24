//! The helper groups and the UV layout of MakeHuman hm08.
pub mod calibration;
pub(crate) mod eyelids;
pub(crate) mod face;
pub mod figure;
pub mod layout;
pub(crate) mod mimic;
mod mouth;
pub mod sculpt;
pub mod soft;

pub const MODEL: &str = "human.core/models/hm08";
pub const WARDROBE_REVISION: &str = "generated-hm08-v3";
pub const BODY: &str = "body";
pub const UPPER_TEETH: &str = "helper-upper-teeth";
pub const LOWER_TEETH: &str = "helper-lower-teeth";
pub const TONGUE: &str = "helper-tongue";
/// Right is the side of negative X.
pub const SIDES: [(&str, f32); 2] = [("helper-r-eye", -1.0), ("helper-l-eye", 1.0)];

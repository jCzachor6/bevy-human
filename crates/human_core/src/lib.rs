//! Native human configuration and geometry contracts. No engine or I/O runtime is required.

pub mod animation;
pub mod attachment;
pub mod build;
pub mod catalog;
pub mod deform;
pub mod error;
pub mod export;
pub mod face;
pub mod garment;
pub mod geometry;
pub mod hair;
pub mod ids;
pub mod locomotion;
pub mod lod;
pub mod makeup;
pub mod markers;
pub mod outline;
pub mod profile;
pub mod program_time;
pub mod reach;
pub mod recipe;
pub mod refine;
pub mod rig;
pub mod skin;
pub mod validation;

pub use error::{ErrorCode, HumanError, HumanResult};
pub use glam::{Mat4, Quat, Vec2, Vec3};
pub use ids::{AssetId, ContentDigest, PackageId};
pub use recipe::{HumanRecipe, RecipeLimits, ValidatedRecipe};
pub use validation::Capabilities;

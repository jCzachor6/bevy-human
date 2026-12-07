//! Offline source adapters. No MakeHuman modules or application code are executed.
pub mod attachment;
mod context;
mod makehuman;
pub mod obj;
pub mod rig;
pub mod targets;
pub mod ual;

pub use context::{ImportManifest, ImportRoot, InputPath};
pub use makehuman::import_makehuman;
pub use ual::import_ual;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    MakeHumanAssetData,
    UalGlb,
}

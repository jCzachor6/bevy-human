//! Offline source adapters. No MakeHuman modules or application code are executed.
pub mod attachment;
mod context;
pub mod extension;
mod makehuman;
pub mod mhm;
pub mod obj;
pub mod remove;
pub mod rig;
pub mod targets;
pub mod ual;

pub use context::{AttachmentSelection, ImportManifest, ImportRoot, InputPath};
pub use makehuman::import_makehuman;
pub use ual::import_ual;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    MakeHumanAssetData,
    UalGlb,
}

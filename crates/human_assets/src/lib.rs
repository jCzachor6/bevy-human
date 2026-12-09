//! Validated native packages. Source adapters are available only with `source-import`.
pub mod codec;
pub mod data;
pub mod error;
pub mod export;
pub mod generate;
pub mod geometry;
pub mod package;
pub mod path;

#[cfg(feature = "source-import")]
pub mod source;

pub use error::{AssetError, AssetResult};
pub use generate::body_assets;
pub use package::{PackageLimits, PackageManifest, PayloadEntry, ValidatedPackage};

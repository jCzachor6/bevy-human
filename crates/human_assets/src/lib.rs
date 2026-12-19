//! Validated native packages. The package writer, the rewrite of a package in the current
//! format, and the import of the Universal Animation Library need `source-import`.
pub mod codec;
pub mod data;
pub mod error;
pub mod export;
pub mod generate;
pub mod geometry;
pub mod package;
pub mod path;

#[cfg(feature = "source-import")]
pub mod repack;
#[cfg(feature = "source-import")]
pub mod source;

pub use error::{AssetError, AssetResult};
pub use generate::body_assets;
pub use package::{PackageLimits, PackageManifest, PayloadEntry, ValidatedPackage};
pub use path::PackageSource;

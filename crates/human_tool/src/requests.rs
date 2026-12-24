//! Operation inputs. These types do not depend on the command-line parser.
use human_core::{AssetId, PackageId, recipe::RootMotion};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct BuildRequest {
    pub recipe: PathBuf,
    pub package_root: PathBuf,
}

/// Which adapted clips a GLB contains.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ClipSelection {
    /// The clip of the recipe, when it has one.
    #[default]
    Recipe,
    Listed(Vec<AssetId>),
    /// Every clip of both source variants.
    All,
}

#[derive(Clone, Debug)]
pub struct ExportRequest {
    pub build: BuildRequest,
    /// Apply the initial pose to the vertices and write no skin.
    pub static_mesh: bool,
    pub clips: ClipSelection,
    /// One policy for all clips. `None` selects the default of each clip.
    pub root_motion: Option<RootMotion>,
}

#[derive(Clone, Debug)]
pub struct ValidateRequest {
    pub recipe: PathBuf,
    pub contract_only: bool,
    pub package_root: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub enum ImportRequest {
    Ual {
        source: PathBuf,
        output: PathBuf,
        manifest: Option<PathBuf>,
    },
    /// Write a checked package again in the package format of this release, under a new
    /// revision. A later change of the format uses it: it needs no source files.
    Repack {
        package: PathBuf,
        output: PathBuf,
        revision: String,
        /// New revisions of packages that the package locks.
        locks: Vec<(PackageId, String)>,
    },
    /// Fit one supplied clothing GLB against the reference body of a package.
    FitClothes {
        package: PathBuf,
        base_package: PathBuf,
        source: PathBuf,
        output: PathBuf,
        revision: String,
        /// New revisions of packages that the package locks.
        locks: Vec<(PackageId, String)>,
    },
    /// Write the motions of this tool as a package of clips.
    BuildMotion {
        /// The manifest of the package with the rig that the clips move.
        rig_package: PathBuf,
        output: PathBuf,
        revision: String,
    },
    /// Build a generated wardrobe package from a core package.
    BuildWardrobe {
        package: PathBuf,
        source_wardrobe: Option<PathBuf>,
        /// Sew only the garments with these names, unless it is empty.
        only: Vec<String>,
        /// A folder with compiled programs, in place of the built-in ones.
        programs: Option<PathBuf>,
        output: PathBuf,
        revision: String,
    },
}

impl ImportRequest {
    pub fn output(&self) -> &Path {
        match self {
            Self::Ual { output, .. }
            | Self::Repack { output, .. }
            | Self::FitClothes { output, .. }
            | Self::BuildMotion { output, .. }
            | Self::BuildWardrobe { output, .. } => output,
        }
    }
}

/// Export the reference body of one package as a binary glTF file.
#[derive(Clone, Debug)]
pub struct ExportReferenceRequest {
    pub package: PathBuf,
}

/// Convert a recipe that an earlier release wrote. The source release is never detected.
#[derive(Clone, Debug)]
pub struct ConvertRequest {
    pub recipe: PathBuf,
    pub from: String,
}

/// Time the build stages of one recipe.
#[derive(Clone, Debug)]
pub struct MeasureRequest {
    pub build: BuildRequest,
    /// Number of timed runs of each stage.
    pub runs: usize,
}

/// Schema and contract text of an earlier release.
#[derive(Clone, Debug)]
pub struct PreviousRelease {
    pub version: String,
    pub schema: String,
    pub contract: String,
}

/// Check a candidate release against the schema release rule.
#[derive(Clone, Debug)]
pub struct SchemaReleaseRequest {
    /// The candidate release, as MAJOR.MINOR.PATCH.
    pub version: String,
    pub schema: String,
    pub contract: String,
    /// `None` when no release exists. The candidate then establishes the baseline.
    pub previous: Option<PreviousRelease>,
}

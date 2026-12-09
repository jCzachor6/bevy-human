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
    MakeHuman {
        source: PathBuf,
        base: String,
        output: PathBuf,
        manifest: Option<PathBuf>,
    },
    Ual {
        source: PathBuf,
        output: PathBuf,
        manifest: Option<PathBuf>,
    },
    Attachments {
        source: PathBuf,
        output: PathBuf,
        /// Selection file. `None` selects the system wardrobe selection of `human_assets`.
        manifest: Option<PathBuf>,
        base_package: PathBuf,
    },
}

impl ImportRequest {
    pub fn output(&self) -> &Path {
        match self {
            Self::MakeHuman { output, .. }
            | Self::Ual { output, .. }
            | Self::Attachments { output, .. } => output,
        }
    }
}

/// Convert one MakeHuman II model file against exact package revisions.
#[derive(Clone, Debug)]
pub struct MhmRequest {
    pub input: PathBuf,
    pub package_root: PathBuf,
    /// Package ID and revision of each package that the recipe can use.
    pub packages: Vec<(PackageId, String)>,
    pub model: Option<AssetId>,
    /// Import manifests that made the packages. They identify materials by source path.
    pub import_manifests: Vec<PathBuf>,
    /// Limit out-of-range values to their range and report each change.
    pub normalize: bool,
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

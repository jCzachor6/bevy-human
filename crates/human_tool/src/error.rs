use human_core::AssetId;

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Asset(#[from] human_assets::AssetError),
    #[error(transparent)]
    Human(#[from] human_core::HumanError),
    #[error("the recipe model is not in a selected package")]
    MissingModel,
    #[error("body assets are absent from the resolved human")]
    MissingBody,
    #[error("source profile is absent while adapting a clip")]
    MissingRigProfile,
    #[error("animation suite requires a fitted rig")]
    MissingFittedRig,
    #[error("animation suite requires source rig data")]
    MissingSourceRig,
    #[error("the selected packages contain no ual.core source")]
    MissingUal,
    #[error("{clip} produced an invalid sample at {time}")]
    InvalidAnimationSample { clip: AssetId, time: f32 },
    #[error("canonical output must use a different file from the input recipe")]
    CanonicalInputOverwrite,
    #[error("the selected packages contain no clip {0}")]
    MissingClip(AssetId),
    #[error("animation clips need a rig in the recipe")]
    ClipsNeedRig,
    #[error(
        "{unresolved} model file entries are not resolved; the recipe is incomplete. See {}",
        report.display()
    )]
    IncompleteConversion {
        unresolved: usize,
        report: std::path::PathBuf,
    },
    #[error("the report path is the same as the output path: {0}")]
    ReportIsOutput(std::path::PathBuf),
    #[error("{0} is not a package selection; expected ID@REVISION")]
    InvalidPackagePin(String),
    #[error("release {version} is not later than the previous release {previous}")]
    ReleaseNotLater { version: String, previous: String },
    #[error(
        "the human JSON {changed} changed after release {previous}. A change needs a greater major, or a greater minor while the major is 0. Release {version} must be {required} or later"
    )]
    SchemaNeedsRelease {
        changed: &'static str,
        version: String,
        previous: String,
        /// The first release that can have the change.
        required: String,
    },
    #[error("{0} is not a release version; expected MAJOR.MINOR.PATCH")]
    InvalidRelease(String),
    #[error(
        "no recipe conversion exists from release {0}. A conversion exists from the releases 0.1.x and 0.2.x"
    )]
    NoConversion(String),
    #[error("output already exists: {0}")]
    OutputExists(std::path::PathBuf),
}

pub type ToolResult<T> = Result<T, ToolError>;

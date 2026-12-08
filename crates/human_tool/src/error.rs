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
}

pub type ToolResult<T> = Result<T, ToolError>;

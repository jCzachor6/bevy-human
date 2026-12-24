#[derive(Clone, Debug, thiserror::Error)]
#[error("{code} {context}: {message}")]
pub struct AssetError {
    pub code: &'static str,
    pub context: String,
    pub message: String,
}

impl AssetError {
    pub fn new(code: &'static str, context: impl ToString, message: impl ToString) -> Self {
        Self {
            code,
            context: context.to_string(),
            message: message.to_string(),
        }
    }
    pub fn data(context: impl ToString, message: impl ToString) -> Self {
        Self::new("HUMAN_ASSET_DATA", context, message)
    }
    pub fn limit(context: impl ToString) -> Self {
        Self::new(
            "HUMAN_RESOURCE_LIMIT",
            context,
            "configured allocation or content limit exceeded",
        )
    }
}

impl From<std::io::Error> for AssetError {
    fn from(error: std::io::Error) -> Self {
        Self::new("HUMAN_ASSET_IO", "", error)
    }
}
impl From<serde_json::Error> for AssetError {
    fn from(error: serde_json::Error) -> Self {
        Self::data("JSON", error)
    }
}
impl From<human_core::HumanError> for AssetError {
    fn from(error: human_core::HumanError) -> Self {
        Self::new(error.code.as_str(), error.pointer, error.message)
    }
}

pub type AssetResult<T> = Result<T, AssetError>;

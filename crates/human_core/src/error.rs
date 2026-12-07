use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    HumanSyntax,
    HumanStructure,
    HumanUnknownField,
    HumanDuplicateKey,
    HumanRange,
    HumanInvalidId,
    HumanPackageRevision,
    HumanMissingAsset,
    HumanUnknownControl,
    HumanIncompatibleAsset,
    HumanRigRequired,
    HumanUnsupportedFeature,
    HumanResourceLimit,
    HumanGeometry,
    HumanRig,
    HumanInfrastructure,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HumanSyntax => "HUMAN_SYNTAX",
            Self::HumanStructure => "HUMAN_STRUCTURE",
            Self::HumanUnknownField => "HUMAN_UNKNOWN_FIELD",
            Self::HumanDuplicateKey => "HUMAN_DUPLICATE_KEY",
            Self::HumanRange => "HUMAN_RANGE",
            Self::HumanInvalidId => "HUMAN_INVALID_ID",
            Self::HumanPackageRevision => "HUMAN_PACKAGE_REVISION",
            Self::HumanMissingAsset => "HUMAN_MISSING_ASSET",
            Self::HumanUnknownControl => "HUMAN_UNKNOWN_CONTROL",
            Self::HumanIncompatibleAsset => "HUMAN_INCOMPATIBLE_ASSET",
            Self::HumanRigRequired => "HUMAN_RIG_REQUIRED",
            Self::HumanUnsupportedFeature => "HUMAN_UNSUPPORTED_FEATURE",
            Self::HumanResourceLimit => "HUMAN_RESOURCE_LIMIT",
            Self::HumanGeometry => "HUMAN_GEOMETRY",
            Self::HumanRig => "HUMAN_RIG",
            Self::HumanInfrastructure => "HUMAN_INFRASTRUCTURE",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code_text} {pointer}: {message}", code_text = .code.as_str())]
pub struct HumanError {
    pub code: ErrorCode,
    pub pointer: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
}

impl HumanError {
    pub fn new(code: ErrorCode, pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            pointer: pointer.into(),
            message: message.into(),
            asset: None,
        }
    }

    pub fn with_asset(mut self, asset: impl ToString) -> Self {
        self.asset = Some(asset.to_string());
        self
    }
}

pub type HumanResult<T> = Result<T, HumanError>;

pub fn pointer_child(parent: &str, key: impl ToString) -> String {
    format!(
        "{}/{}",
        parent,
        key.to_string().replace('~', "~0").replace('/', "~1")
    )
}

use crate::{ErrorCode, HumanError, HumanResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fmt, str::FromStr};

fn safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

macro_rules! id_type {
    ($name:ident, $validate:expr, $pattern:literal, $description:literal) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl JsonSchema for $name {
            fn schema_name() -> std::borrow::Cow<'static, str> { stringify!($name).into() }
            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!({"type": "string", "pattern": $pattern, "minLength": 1, "maxLength": 256})
            }
        }

        impl $name {
            pub fn new(value: impl Into<String>) -> HumanResult<Self> {
                let value = value.into();
                if value.len() > 256 || !($validate)(&value) {
                    return Err(HumanError::new(ErrorCode::HumanInvalidId, "", $description).with_asset(value));
                }
                Ok(Self(value))
            }
            pub fn as_str(&self) -> &str { &self.0 }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
        }
        impl TryFrom<String> for $name {
            type Error = HumanError;
            fn try_from(value: String) -> HumanResult<Self> { Self::new(value) }
        }
        impl From<$name> for String { fn from(value: $name) -> Self { value.0 } }
        impl FromStr for $name {
            type Err = HumanError;
            fn from_str(value: &str) -> HumanResult<Self> { Self::new(value) }
        }
    };
}

id_type!(
    PackageId,
    |s: &str| safe_segment(s),
    "^[A-Za-z0-9._-]+$",
    "expected a package ID with ASCII letters, digits, '.', '_' or '-'"
);
id_type!(
    AssetId,
    |s: &str| s.contains('/') && s.split('/').all(safe_segment),
    "^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)+$",
    "expected a qualified package/asset ID without traversal or paths"
);

impl AssetId {
    pub fn package(&self) -> &str {
        self.0.split_once('/').expect("validated asset ID").0
    }
}

/// SHA-256 content identity, separate from a release or recipe schema version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContentDigest(pub [u8; 32]);

impl ContentDigest {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

impl fmt::Display for ContentDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

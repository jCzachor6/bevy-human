//! Operation inputs. These types do not depend on the command-line parser.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct BuildRequest {
    pub recipe: PathBuf,
    pub package_root: PathBuf,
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
        manifest: PathBuf,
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

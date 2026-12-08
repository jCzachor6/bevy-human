//! Command line interface: arguments, view enums, and package manifest discovery.
use crate::inspection::InspectionMode;
use bevy_human::human_core::recipe::RootMotion;
use clap::{Parser, ValueEnum};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(about = "Display one generated human through the Bevy plugin")]
pub(crate) struct Cli {
    #[arg(long)]
    pub human: PathBuf,
    #[arg(long)]
    pub package_root: Option<PathBuf>,
    #[arg(long)]
    pub package: Vec<PathBuf>,
    #[arg(long)]
    pub screenshot: Option<PathBuf>,
    #[arg(long)]
    pub watch: bool,
    /// Exit after the first build becomes ready or failed.
    #[arg(long)]
    pub once: bool,
    #[arg(long, value_enum, default_value_t = View::Front)]
    pub view: View,
    #[arg(long, value_enum, default_value_t = InspectionMode::Shaded)]
    pub mode: InspectionMode,
    /// Full fitting asset ID for the references or normals view. Tab cycles selected assets.
    #[arg(long)]
    pub part: Option<String>,
    /// Hide the body and show only the selected attachment. Useful for teeth and tongue.
    #[arg(long)]
    pub isolate: bool,
    /// Override the recipe animation with this clip asset ID.
    #[arg(long)]
    pub animation: Option<String>,
    /// Initial clip time in seconds.
    #[arg(long)]
    pub time: Option<f32>,
    /// Initial playback speed.
    #[arg(long)]
    pub speed: Option<f32>,
    #[arg(long, value_enum)]
    pub root_motion: Option<RootMotionArg>,
    /// Start paused. Space resumes.
    #[arg(long)]
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum RootMotionArg {
    InPlace,
    Preserve,
    Extract,
}

impl From<RootMotionArg> for RootMotion {
    fn from(value: RootMotionArg) -> Self {
        match value {
            RootMotionArg::InPlace => Self::InPlace,
            RootMotionArg::Preserve => Self::Preserve,
            RootMotionArg::Extract => Self::Extract,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum View {
    Front,
    Side,
    Rear,
    Face,
    Mouth,
}

pub(crate) fn discover_manifests(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Ok(revisions) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for revision in revisions.flatten() {
            let manifest = revision.path().join("manifest.human.pack.json");
            if manifest.is_file() {
                found.push(manifest);
            }
        }
    }
    found.sort();
    if found.is_empty() {
        return Err(format!("no package manifests under {}", root.display()).into());
    }
    Ok(found)
}

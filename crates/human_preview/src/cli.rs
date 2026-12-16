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
    /// Simulate the tunic below its belt with tinyNeDO v3.
    #[cfg(feature = "tinynedo")]
    #[arg(long)]
    pub cloth_tinynedo: bool,
    /// Enable tinyNeDO Jelly on an adult hm08 character.
    #[cfg(feature = "tinynedo")]
    #[arg(long)]
    pub jelly_tinynedo: bool,
    /// Simulate the fitted hair with tinyNeDO.
    #[cfg(feature = "tinynedo")]
    #[arg(long)]
    pub hair_tinynedo: bool,
    /// World air velocity for simulated hair in m/s, given as x,y,z.
    #[cfg(feature = "tinynedo")]
    #[arg(long, value_parser = point, allow_hyphen_values = true)]
    pub hair_wind: Option<[f32; 3]>,
    /// Start paused. Space resumes.
    #[arg(long)]
    pub paused: bool,
    /// Turn the light about the vertical axis by this angle in degrees. With 0 the light
    /// comes from the front, above and to the left side of the human. Use it to look at
    /// the relief of the skin from more than one side.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    pub light_yaw: f32,
    /// Aim the camera at this point, as `x,y,z` in meters. The view then does not frame
    /// the human by itself. Use it with `--distance` for a close look at a hand or a foot.
    #[arg(long, value_parser = point, allow_hyphen_values = true)]
    pub focus: Option<[f32; 3]>,
    /// Distance of the camera from the point that it looks at, in meters. The view then
    /// does not frame the human by itself.
    #[arg(long)]
    pub distance: Option<f32>,
    /// Turn of the camera about the vertical axis, in degrees. It replaces the angle of
    /// the view: 0 is the front, 90 the left side of the human, 180 the rear.
    #[arg(long, allow_negative_numbers = true)]
    pub yaw: Option<f32>,
    /// Angle of the camera above the horizon, in degrees: positive looks from above.
    #[arg(long, allow_negative_numbers = true)]
    pub pitch: Option<f32>,
}

/// A point as `x,y,z`.
fn point(text: &str) -> Result<[f32; 3], String> {
    let values: Vec<f32> = text
        .split(',')
        .map(|value| {
            value
                .trim()
                .parse::<f32>()
                .map_err(|error| error.to_string())
        })
        .collect::<Result<_, _>>()?;
    let point: [f32; 3] = values
        .try_into()
        .map_err(|_| "give three numbers as x,y,z".to_string())?;
    if point.iter().any(|value| !value.is_finite()) {
        return Err("each number must be finite".into());
    }
    Ok(point)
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
    /// The lips from the front, near enough to fill the window.
    Lips,
    /// Both eyes from the front, near enough to fill the window.
    Eyes,
    /// The right eye from the front, nearer.
    Eye,
}

impl View {
    /// A view near enough to the face for a long lens and its own lights.
    pub(crate) fn is_close(self) -> bool {
        matches!(self, Self::Lips | Self::Eyes | Self::Eye)
    }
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

//! Replaceable data boundaries for the session core. No Bevy, no windowing.
use super::reports::{BuildFacts, CaptureReport};
use bevy_human::HumanRecipe;
use std::path::Path;

pub type SessionResult<T> = Result<T, Box<dyn std::error::Error>>;

/// Submits recipes into whatever renders them. The Bevy ECS adapter spawns
/// `HumanRequest` entities; a headless adapter could resolve geometry
/// directly. Build facts flow back to the machine through tick events, so
/// backends only need to consume recipes.
pub trait HumanBackend {
    fn submit(&mut self, recipe: HumanRecipe) -> SessionResult<()>;
}

/// Where reports go. The console/file implementation is one adapter;
/// golden-image CI or a network sink would be others.
pub trait ReportSink {
    fn console_ready(&self, facts: &BuildFacts, recipe_path: &Path);
    fn console_failed(&self, error: &str, recipe_path: &Path);
    fn json_capture(&self, path: &Path, report: &CaptureReport) -> SessionResult<()>;
}

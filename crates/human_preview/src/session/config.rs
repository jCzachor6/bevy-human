//! Pure configuration for a preview session. No engine types.
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Everything the state machine needs to decide. Derived from the CLI once,
/// independent of the rendering adapter.
#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub recipe_path: PathBuf,
    pub watch: bool,
    /// Debounce between file modification and reload.
    pub debounce: Duration,
    pub once: bool,
    pub capture: Option<CaptureConfig>,
    /// Session start, used for the screenshot timeout.
    pub started: Instant,
}

impl SessionConfig {
    /// Whether the session should terminate on its own (headless or one-shot).
    pub fn finish(&self) -> bool {
        self.capture.is_some() || self.once
    }

    pub fn failed_frame_limit(&self) -> u32 {
        self.capture
            .as_ref()
            .map_or(8, |capture| capture.failed_frame_limit)
    }

    pub fn min_coverage(&self) -> f32 {
        self.capture
            .as_ref()
            .map_or(0.08, |capture| capture.min_coverage)
    }

    pub fn max_attempts(&self) -> u8 {
        self.capture
            .as_ref()
            .map_or(4, |capture| capture.max_attempts)
    }

    pub fn timeout(&self) -> Duration {
        self.capture
            .as_ref()
            .map_or(Duration::from_secs(90), |capture| capture.timeout)
    }
}

#[derive(Clone, Debug)]
pub struct CaptureConfig {
    pub path: PathBuf,
    /// Frames of steady ready state before the first capture.
    pub ready_frames: u32,
    pub max_attempts: u8,
    pub min_coverage: f32,
    pub timeout: Duration,
    pub failed_frame_limit: u32,
}

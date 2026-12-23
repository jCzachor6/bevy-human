//! Interactive preview of one generated human: orbit camera, hot reload,
//! inspection overlays, and screenshot capture with a JSON sidecar report.
//!
//! Enable `tinynedo` to use recipe physics, `--jelly-tinynedo`, or `--cloth-tinynedo`.
//!
//! The library contains the systems, the inspection strategies, and the headless
//! `session` core so that tests can run them separately.
mod adapter;
mod app;
#[cfg(all(feature = "hair-motion", feature = "cloth-motion"))]
pub mod bench;
mod camera;
mod cli;
mod inspection;
mod playback;
mod queries;
mod scene;
mod session;
pub mod stage;
mod status;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    app::run()
}

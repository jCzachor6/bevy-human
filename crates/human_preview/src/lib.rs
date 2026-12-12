//! Interactive preview of one generated human: orbit camera, hot reload,
//! inspection overlays, and screenshot capture with a JSON sidecar report.
//!
//! Enable the `tinynedo` feature to use `--cloth-tinynedo` with the casual-suit shirt.
//!
//! The library contains the systems, the inspection strategies, and the headless
//! `session` core so that tests can run them separately.
mod adapter;
mod app;
mod camera;
mod cli;
mod inspection;
mod playback;
mod queries;
mod scene;
mod session;
mod status;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    app::run()
}

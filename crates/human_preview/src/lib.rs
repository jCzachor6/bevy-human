//! Interactive preview of one generated human: orbit camera, hot reload,
//! inspection overlays, and screenshot capture with a JSON sidecar report.
//!
//! The binary crate is a thin wrapper; everything lives in the library so
//! systems, the inspection strategies, and the headless [`session`] core can
//! be unit tested.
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

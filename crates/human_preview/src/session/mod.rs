//! Pure preview session core. No Bevy, no windowing, no filesystem details.
//!
//! The [`state::SessionStateMachine`] owns the hot-reload debounce, build
//! progress, report triggers, and screenshot retry policy. The Bevy layer
//! adapts events in and actions out through [`ports`], so the same core can
//! drive headless rendering, golden-image CI, or a network previewer.
pub mod config;
pub mod ports;
pub mod reports;
pub mod state;

pub use config::{CaptureConfig, SessionConfig};
pub use state::{Action, Exit, SessionEvent, SessionStateMachine, TickFacts};

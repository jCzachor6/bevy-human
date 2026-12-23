//! Headless tool services. CLI parsing and terminal output are separate adapters.
pub mod adapters;
pub mod application;
pub mod error;
pub mod motion;
pub mod ports;
pub mod reports;
pub mod requests;

pub use error::{ToolError, ToolResult};

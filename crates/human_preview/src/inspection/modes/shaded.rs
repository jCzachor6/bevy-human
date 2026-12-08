//! No-op default mode: plain shaded rendering, no overlay.
use crate::inspection::{InspectionStrategy, ModeDrawCtx};
use bevy::prelude::*;

pub struct Shaded;

impl InspectionStrategy for Shaded {
    fn key(&self) -> Option<KeyCode> {
        None
    }

    fn draw(&self, _ctx: ModeDrawCtx<'_>, _gizmos: &mut Gizmos) {}
}

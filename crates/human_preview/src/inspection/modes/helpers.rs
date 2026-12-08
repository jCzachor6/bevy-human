//! Base-surface triangles that form fitting helpers (full wireframe).
use crate::inspection::{InspectionStrategy, ModeDrawCtx, gizmo_utils};
use bevy::prelude::*;

pub struct Helpers;

impl InspectionStrategy for Helpers {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyH)
    }

    fn hides_attachments(&self) -> bool {
        true
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let generated = &ctx.inspection.generated;
        gizmo_utils::edges(
            gizmos,
            &generated.base_surface,
            &generated.base_surface.indices,
            ctx.world,
            Color::srgb(0.9, 0.65, 0.0),
        );
    }
}

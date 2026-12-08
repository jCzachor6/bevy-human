//! Base-surface triangles left visible after attachment masking.
use crate::inspection::{InspectionStrategy, ModeDrawCtx, gizmo_utils};
use bevy::prelude::*;

pub struct Masked;

impl InspectionStrategy for Masked {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyM)
    }

    fn hides_attachments(&self) -> bool {
        true
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let generated = &ctx.inspection.generated;
        gizmo_utils::edges(
            gizmos,
            &generated.base_surface,
            &generated.masked_body_indices,
            ctx.world,
            Color::srgb(1.0, 0.12, 0.1),
        );
    }
}

//! Triangles of the body that attachment masking hides.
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
        // A proxy takes the place of the body that has the hidden triangles.
        let surface = match ctx.inspection.outfit.proxy {
            Some(_) => &generated.base_surface,
            None => &generated.body,
        };
        gizmo_utils::edges(
            gizmos,
            surface,
            &generated.masked_body_indices,
            ctx.world,
            Color::srgb(1.0, 0.12, 0.1),
        );
    }
}

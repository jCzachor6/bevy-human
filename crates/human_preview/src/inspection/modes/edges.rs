//! Triangle wireframe of the body and attachments.
use crate::inspection::{InspectionStrategy, ModeDrawCtx, gizmo_utils, selected};
use bevy::prelude::*;

pub struct Edges;

impl InspectionStrategy for Edges {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyW)
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let cyan = Color::srgb(0.0, 0.85, 1.0);
        let generated = &ctx.inspection.generated;
        gizmo_utils::edges(
            gizmos,
            &generated.body,
            &generated.body.indices,
            ctx.world,
            Color::srgb(0.08, 0.8, 0.9),
        );
        if !ctx.settings.hide_attachments {
            for part in &generated.attachments {
                if selected(ctx.settings, part.asset.as_str()) {
                    gizmo_utils::edges(
                        gizmos,
                        &part.geometry,
                        &part.geometry.indices,
                        ctx.world,
                        cyan,
                    );
                }
            }
        }
    }
}

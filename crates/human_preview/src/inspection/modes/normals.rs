//! Vertex normal lines sampled across the body and attachments.
use crate::inspection::{InspectionStrategy, ModeDrawCtx, selected};
use bevy::prelude::*;

pub struct Normals;

impl InspectionStrategy for Normals {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyN)
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let cyan = Color::srgb(0.0, 0.85, 1.0);
        let generated = &ctx.inspection.generated;
        let surfaces = std::iter::once(("body", &generated.body)).chain(
            generated
                .attachments
                .iter()
                .map(|p| (p.asset.as_str(), &p.geometry)),
        );
        for (id, surface) in surfaces {
            if !selected(ctx.settings, id) {
                continue;
            }
            for index in
                (0..surface.positions.len()).step_by((surface.positions.len() / 400).max(1))
            {
                let p = surface.positions[index];
                gizmos.line(
                    ctx.world.transform_point(p),
                    ctx.world
                        .transform_point(p + surface.normals[index] * 0.015),
                    cyan,
                );
            }
        }
    }
}

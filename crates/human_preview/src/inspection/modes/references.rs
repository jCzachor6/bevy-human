//! Fitting reference lines from attachment bindings to logical vertices.
use crate::inspection::{InspectionStrategy, ModeDrawCtx, selected};
use bevy::prelude::*;
use bevy_human::human_core::attachment::FIT_WEIGHT_EPSILON;

pub struct References;

impl InspectionStrategy for References {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyR)
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let cyan = Color::srgb(0.0, 0.85, 1.0);
        let generated = &ctx.inspection.generated;
        let definitions = ctx
            .inspection
            .outfit
            .attachments
            .values()
            .chain(ctx.inspection.outfit.proxy.iter());
        for definition in definitions {
            if !selected(ctx.settings, definition.id.as_str()) {
                continue;
            }
            let surface = if ctx
                .inspection
                .outfit
                .proxy
                .as_ref()
                .is_some_and(|p| p.id == definition.id)
            {
                &generated.body
            } else if let Some(part) = generated
                .attachments
                .iter()
                .find(|p| p.asset == definition.id)
            {
                &part.geometry
            } else {
                continue;
            };
            for index in
                (0..definition.bindings.len()).step_by((definition.bindings.len() / 80).max(1))
            {
                let binding = &definition.bindings[index];
                let Some(render) = surface
                    .render_to_logical
                    .iter()
                    .position(|id| *id as usize == index)
                else {
                    continue;
                };
                let start = ctx.world.transform_point(surface.positions[render]);
                for (reference, weight) in binding.vertices.iter().zip(binding.weights) {
                    if weight.abs() <= FIT_WEIGHT_EPSILON {
                        continue;
                    }
                    let color = if weight < 0.0 {
                        Color::srgb(1.0, 0.1, 0.15)
                    } else {
                        cyan
                    };
                    gizmos.line(
                        start,
                        ctx.world
                            .transform_point(generated.logical_positions[*reference as usize]),
                        color,
                    );
                }
            }
        }
    }
}

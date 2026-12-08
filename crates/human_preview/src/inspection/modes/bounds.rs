//! Wireframe box around the generated rest bounds.
use crate::inspection::{InspectionStrategy, ModeDrawCtx};
use bevy::prelude::*;

pub struct Bounds;

impl InspectionStrategy for Bounds {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyB)
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let cyan = Color::srgb(0.0, 0.85, 1.0);
        let bounds = ctx.inspection.generated.rest_bounds;
        let corners: [Vec3; 8] = std::array::from_fn(|i| {
            Vec3::new(
                if i & 1 == 0 {
                    bounds.min.x
                } else {
                    bounds.max.x
                },
                if i & 2 == 0 {
                    bounds.min.y
                } else {
                    bounds.max.y
                },
                if i & 4 == 0 {
                    bounds.min.z
                } else {
                    bounds.max.z
                },
            )
        });
        for i in 0..8 {
            for axis in [1, 2, 4] {
                let j = i ^ axis;
                if i < j {
                    gizmos.line(
                        ctx.world.transform_point(corners[i]),
                        ctx.world.transform_point(corners[j]),
                        cyan,
                    );
                }
            }
        }
    }
}

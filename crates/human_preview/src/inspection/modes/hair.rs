//! The chart seam, root distribution and rest guides. G toggles all
//! roots. Use --mode hair --hair-guide ID to follow one complete path.
use crate::inspection::{InspectionStrategy, ModeDrawCtx};
use bevy::prelude::*;

pub struct Hair;

impl InspectionStrategy for Hair {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyG)
    }

    fn hides_attachments(&self) -> bool {
        true
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let Some(hair) = &ctx.inspection.hair else {
            return;
        };
        let pos = |p| ctx.world.transform_point(p);
        let logical = &ctx.inspection.generated.logical_positions;
        let seam = [983, 1015, 5554, 1013, 882, 881, 879];
        gizmos.linestrip(
            seam.into_iter()
                .map(|i| pos(logical[i] + Vec3::new(0., 0.001, 0.001))),
            Color::srgb(1.0, 0.12, 0.32),
        );
        for g in &hair.guides {
            if ctx.settings.hair_guide.is_some_and(|id| id != g.id) {
                continue;
            }
            let p = g.knots[0];
            let outer = p + g.normal * 0.006;
            let c = Color::hsl((g.lock as f32 * 137.51) % 360., 0.8, 0.61);
            gizmos.line(pos(p), pos(outer), Color::srgb(0.1, 0.98, 0.96));
            if ctx.settings.hair_guide.is_some() || g.id % 13 == 0 {
                let rotation = ctx.world.rotation() * Quat::from_rotation_arc(Vec3::Z, g.normal);
                gizmos.text(
                    Isometry3d::new(pos(outer + g.normal * 0.004), rotation),
                    &g.id.to_string(),
                    0.0038,
                    Vec2::ZERO,
                    Color::WHITE,
                );
                gizmos.linestrip(g.knots.iter().copied().map(pos), c);
                for &k in &g.knots {
                    gizmos.sphere(pos(k), 0.0007, c).resolution(5);
                }
            }
        }
    }
}

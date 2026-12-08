//! Shared gizmo helpers for inspection modes.
use bevy::prelude::*;
use bevy_human::human_core::geometry::RenderGeometry;

pub(crate) fn edges(
    gizmos: &mut Gizmos,
    surface: &RenderGeometry,
    indices: &[u32],
    world: &GlobalTransform,
    color: Color,
) {
    for triangle in indices.as_chunks::<3>().0 {
        let points = triangle.map(|index| world.transform_point(surface.positions[index as usize]));
        for edge in [[0, 1], [1, 2], [2, 0]] {
            gizmos.line(points[edge[0]], points[edge[1]], color);
        }
    }
}

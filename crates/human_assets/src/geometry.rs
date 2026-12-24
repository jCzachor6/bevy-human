//! Native topology and smooth-normal policy shared by offline import and package validation.
use crate::{
    AssetError, AssetResult,
    data::{ImportedModel, RenderTopology},
};
use human_core::{Vec2, Vec3};
use std::collections::HashMap;

/// Supported simple quads use the (0,2) diagonal when it lies inside the polygon.
/// A concave quad uses (1,3) only when that is the unique valid interior diagonal.
pub fn triangulate(points: &[Vec3]) -> AssetResult<Vec<[usize; 3]>> {
    let fail = || {
        AssetError::data(
            "polygon",
            "unsupported degenerate, self-intersecting, or concave polygon",
        )
    };
    if points.len() == 3 {
        if (points[1] - points[0])
            .cross(points[2] - points[0])
            .length_squared()
            <= 1e-20
        {
            return Err(fail());
        }
        return Ok(vec![[0, 1, 2]]);
    }
    if points.len() != 4 {
        return Err(fail());
    }
    let first_normal = (points[1] - points[0]).cross(points[2] - points[0]);
    let second_normal = (points[2] - points[0]).cross(points[3] - points[0]);
    let extent = points
        .iter()
        .map(|p| p.distance(points[0]))
        .fold(0.0_f32, f32::max);
    // A non-planar quad has no single 2D interior. Its explicit native surface is
    // the (0,2) triangle pair; do not reject it from a misleading projection.
    if first_normal.length_squared() > 1e-20
        && second_normal.length_squared() > 1e-20
        && (points[3] - points[0]).dot(first_normal.normalize()).abs() > extent * 1e-4
    {
        return Ok(vec![[0, 1, 2], [0, 2, 3]]);
    }
    let normal = (points[1] - points[0]).cross(points[2] - points[0])
        + (points[2] - points[0]).cross(points[3] - points[0]);
    let axis = normal.abs().max_element();
    if axis <= 1e-12 {
        return Err(fail());
    }
    let project = |v: Vec3| {
        if normal.x.abs() == axis {
            Vec2::new(v.y, v.z)
        } else if normal.y.abs() == axis {
            Vec2::new(v.z, v.x)
        } else {
            Vec2::new(v.x, v.y)
        }
    };
    let p: Vec<_> = points.iter().copied().map(project).collect();
    let area = |a: usize, b: usize, c: usize| (p[b] - p[a]).perp_dot(p[c] - p[a]);
    let orientation = (area(0, 1, 2) + area(0, 2, 3)).signum();
    let positive = |a, b, c| area(a, b, c) * orientation > 1e-12;
    let cross = |a, b, c, d| {
        area(a, b, c) * area(a, b, d) < -1e-20 && area(c, d, a) * area(c, d, b) < -1e-20
    };
    if cross(0, 1, 2, 3) || cross(1, 2, 3, 0) {
        return Err(fail());
    }
    if positive(0, 1, 2) && positive(0, 2, 3) {
        return Ok(vec![[0, 1, 2], [0, 2, 3]]);
    }
    if positive(0, 1, 3) && positive(1, 2, 3) {
        return Ok(vec![[0, 1, 3], [1, 2, 3]]);
    }
    Err(fail())
}

pub fn build_topology(model: &ImportedModel) -> AssetResult<RenderTopology> {
    let base = &model.base;
    base.validate()?;
    if model.metadata.smoothing.len() != base.polygons.len()
        || model.metadata.materials.len() != base.polygons.len()
    {
        return Err(AssetError::data(
            "geometry metadata",
            "polygon metadata length mismatch",
        ));
    }
    let mut result = RenderTopology {
        logical_to_render: vec![Vec::new(); base.logical_positions.len()],
        ..RenderTopology::default()
    };
    let mut vertices = HashMap::with_capacity(2 * base.logical_positions.len());
    let mut normal_sums = HashMap::<(u32, u64), Vec3>::with_capacity(vertices.capacity());
    let mut normal_keys = Vec::new();
    // Numbers stand for the names of the smoothing groups and the materials. The corners have few
    // different ones, and a text in each key would take most of the time.
    let mut names = HashMap::<&str, u64>::new();
    let mut number = |name| {
        let next = names.len() as u64;
        *names.entry(name).or_insert(next)
    };
    const FLAT: u64 = 1 << 32;
    const SMOOTH: u64 = 2 << 32;
    for (polygon_id, polygon) in base.polygons.iter().enumerate() {
        let smoothing = &model.metadata.smoothing[polygon_id];
        let smooth = if matches!(
            model.metadata.normal_policy,
            crate::data::NormalPolicy::SmoothLogical
        ) {
            SMOOTH
        } else if smoothing == "off" || smoothing == "0" {
            FLAT + polygon_id as u64
        } else {
            number(smoothing)
        };
        let material = number(&model.metadata.materials[polygon_id]);
        let mut render_corners = Vec::new();
        for corner in &polygon.corners {
            let key = (corner.logical_vertex, corner.uv, smooth, material);
            let index = *vertices.entry(key).or_insert_with(|| {
                let index = result.render_to_logical.len() as u32;
                result.render_to_logical.push(corner.logical_vertex);
                result.render_uvs.push(corner.uv);
                result.logical_to_render[corner.logical_vertex as usize].push(index);
                normal_keys.push((corner.logical_vertex, smooth));
                index
            });
            render_corners.push(index);
        }
        let points: Vec<_> = polygon
            .corners
            .iter()
            .map(|c| base.logical_positions[c.logical_vertex as usize])
            .collect();
        let triangles = triangulate(&points)
            .map_err(|e| AssetError::data(format!("polygon {polygon_id}"), e.message))?;
        for triangle in triangles {
            let normal = (points[triangle[1]] - points[triangle[0]])
                .cross(points[triangle[2]] - points[triangle[0]]);
            for corner in triangle {
                result.indices.push(render_corners[corner]);
                *normal_sums
                    .entry((polygon.corners[corner].logical_vertex, smooth))
                    .or_default() += normal;
            }
            result.triangle_polygons.push(polygon_id as u32);
        }
    }
    for key in normal_keys {
        let normal = normal_sums
            .get(&key)
            .copied()
            .unwrap_or_default()
            .normalize_or_zero();
        if normal == Vec3::ZERO {
            return Err(AssetError::data(
                "normals",
                "degenerate normal at a render vertex",
            ));
        }
        result.normals.push(normal);
    }
    Ok(result)
}

pub fn visible_indices(model: &ImportedModel) -> Vec<u32> {
    model
        .render
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&model.render.triangle_polygons)
        .filter(|(_, id)| {
            model
                .metadata
                .visible_groups
                .contains(&model.base.polygons[**id as usize].group)
        })
        .flat_map(|(triangle, _)| triangle.iter().copied())
        .collect()
}

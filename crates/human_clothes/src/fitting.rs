//! Fitting clothing to the hm08 reference body.
//!
//! Ported from MakeClothes (makehumancommunity/community-plugins-makeclothes, core_makeclothes_functionality.py), MIT, Copyright (c) 2019 makehumancommunity. Two changes from upstream: the containing-triangle choice and automatic hidden vertices.
//!
//! All distances in this module are in metres.
//! The upstream decimetre thresholds are rescaled to metres.
//! A distance threshold is multiplied by 0.1 and an area threshold is multiplied by 0.01.
//! Each clothing vertex ends with three reference vertices, three weights and one offset.
//! The weights are the barycentric coordinates of the projection of the clothing vertex on the triangle plane.
//! The offset runs from the fitted rest position to the clothing vertex.

use crate::mesh::{ClothingMesh, FittedClothing, FittedVertex};
use crate::scales::dimension_scales;
use human_core::attachment::AxisScale;
use human_core::error::pointer_child;
use human_core::geometry::{BaseModel, Polygon};
use human_core::{ErrorCode, HumanError, HumanResult, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// The distance in metres below which a clothing vertex is pinned to one reference vertex.
const SNAP_DIST: f32 = 1e-5;

/// The minimum area in square metres of a rigid reference triangle.
const RIGID_AREA_MIN: f32 = 1e-6;

/// The tolerance for the barycentric coordinates of a containing triangle.
const CONTAIN_TOLERANCE: f32 = 1e-6;

/// The weight magnitude above which a reference vertex supports a fitted vertex.
const SUPPORT_WEIGHT: f32 = 1e-7;

/// How one clothing vertex is fitted in the first pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VertexKind {
    /// The vertex uses the rigid triangle of its reference group.
    Rigid,
    /// The vertex is pinned to the one nearest reference vertex.
    Exact,
    /// The vertex uses the best reference triangle of its group.
    Free,
}

/// Checks a clothing mesh against the rules of the fitting input.
///
/// The positions must be nonempty and finite.
/// The UV slice must hold one finite coordinate for each position.
/// Each polygon must have three or four corners with indices inside the mesh.
/// Each vertex must belong to exactly one group.
/// Each group name must exist in the reference body.
/// Each vertex must be referenced by at least one polygon.
/// A broken rule returns a `HumanGeometry` or `HumanStructure` error.
/// Each error pointer starts with `/clothing`.
pub fn validate_clothing_mesh(reference: &BaseModel, clothing: &ClothingMesh) -> HumanResult<()> {
    if clothing.positions.is_empty()
        || clothing
            .positions
            .iter()
            .any(|position| !position.is_finite())
    {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "/clothing/positions",
            "clothing positions must be nonempty and finite",
        ));
    }
    if clothing.uvs.len() != clothing.positions.len()
        || clothing.uvs.iter().any(|uv| !uv.is_finite())
    {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "/clothing/uvs",
            "clothing uv coordinates must match the position count and be finite",
        ));
    }
    let mut referenced = vec![false; clothing.positions.len()];
    for (index, polygon) in clothing.polygons.iter().enumerate() {
        if !(3..=4).contains(&polygon.corners.len()) {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                format!("/clothing/polygons/{index}"),
                "clothing polygon must have three or four corners",
            ));
        }
        for (corner_index, corner) in polygon.corners.iter().enumerate() {
            if corner.logical_vertex as usize >= clothing.positions.len()
                || corner.uv as usize >= clothing.uvs.len()
            {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    format!("/clothing/polygons/{index}/corners/{corner_index}"),
                    "clothing polygon corner index is outside the clothing mesh",
                ));
            }
            referenced[corner.logical_vertex as usize] = true;
        }
    }
    let mut group_count = vec![0u32; clothing.positions.len()];
    for (name, vertices) in &clothing.groups {
        if !reference.groups.contains_key(name) {
            return Err(HumanError::new(
                ErrorCode::HumanStructure,
                pointer_child("/clothing/groups", name),
                format!("clothing group '{name}' is missing from the reference body"),
            ));
        }
        for &vertex in vertices {
            if vertex as usize >= clothing.positions.len() {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    pointer_child("/clothing/groups", name),
                    "clothing group vertex index is outside the clothing mesh",
                ));
            }
            group_count[vertex as usize] += 1;
        }
    }
    if group_count.iter().any(|&count| count != 1) {
        return Err(HumanError::new(
            ErrorCode::HumanStructure,
            "/clothing/groups",
            "each clothing vertex must belong to exactly one group",
        ));
    }
    if referenced.iter().any(|&is_referenced| !is_referenced) {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "/clothing/polygons",
            "every clothing vertex must be referenced by at least one polygon",
        ));
    }
    if let Some(cloth) = &clothing.cloth {
        cloth
            .validate(clothing.positions.len())
            .map_err(|mut error| {
                error.pointer = format!("/clothing{}", error.pointer);
                error
            })?;
    }
    Ok(())
}

/// Checks the reference body data that the fitting reads.
///
/// The positions must be nonempty and finite.
/// Each group index must lie inside the positions.
/// Each polygon must have three or four corners with logical indices inside the positions.
/// A broken rule returns a `HumanGeometry` error with a `/reference` pointer.
fn validate_reference(reference: &BaseModel) -> HumanResult<()> {
    if reference.logical_positions.is_empty()
        || reference
            .logical_positions
            .iter()
            .any(|position| !position.is_finite())
    {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "/reference/positions",
            "reference positions must be nonempty and finite",
        ));
    }
    let count = reference.logical_positions.len();
    for (name, vertices) in &reference.groups {
        if vertices.iter().any(|&vertex| vertex as usize >= count) {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                pointer_child("/reference/groups", name),
                "reference group vertex index is outside the reference body",
            ));
        }
    }
    for (index, polygon) in reference.polygons.iter().enumerate() {
        if !(3..=4).contains(&polygon.corners.len()) {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                format!("/reference/polygons/{index}"),
                "reference polygon must have three or four corners",
            ));
        }
        if polygon
            .corners
            .iter()
            .any(|corner| corner.logical_vertex as usize >= count)
        {
            return Err(HumanError::new(
                ErrorCode::HumanGeometry,
                format!("/reference/polygons/{index}"),
                "reference polygon corner index is outside the reference body",
            ));
        }
    }
    Ok(())
}

/// Returns one reference position or an out-of-range error.
fn reference_position(reference: &BaseModel, vertex: u32, pointer: &str) -> HumanResult<Vec3> {
    reference
        .logical_positions
        .get(vertex as usize)
        .filter(|position| position.is_finite())
        .copied()
        .ok_or_else(|| {
            HumanError::new(
                ErrorCode::HumanGeometry,
                pointer.to_string(),
                "reference vertex index is outside the reference body",
            )
        })
}

/// Returns one component of a position by pack axis index.
fn component(position: Vec3, axis: usize) -> f32 {
    match axis {
        0 => position.x,
        1 => position.y,
        _ => position.z,
    }
}

/// Returns the logical vertex indices of one polygon in corner order.
fn polygon_vertices(polygon: &Polygon) -> Vec<u32> {
    polygon
        .corners
        .iter()
        .map(|corner| corner.logical_vertex)
        .collect()
}

/// Returns true when a polygon contains one vertex.
fn polygon_contains(polygon: &Polygon, vertex: u32) -> bool {
    polygon
        .corners
        .iter()
        .any(|corner| corner.logical_vertex == vertex)
}

/// Triangulates one polygon as a fan around its first corner.
///
/// A triangle polygon gives one triangle.
/// A quad polygon gives the triangles `(0, 1, 2)` and `(0, 2, 3)`.
fn fan_triangles(polygon: &Polygon) -> Vec<[u32; 3]> {
    let vertices = polygon_vertices(polygon);
    let mut triangles = Vec::new();
    if vertices.len() >= 3 {
        for index in 1..vertices.len() - 1 {
            triangles.push([vertices[0], vertices[index], vertices[index + 1]]);
        }
    }
    triangles
}

/// Projects a point on the plane of a triangle.
///
/// The result is `None` when the triangle normal is zero or not finite.
fn project_onto_plane(a: Vec3, b: Vec3, c: Vec3, query: Vec3) -> Option<Vec3> {
    let normal = (b - a).cross(c - a);
    let length = normal.length();
    if length == 0.0 || !length.is_finite() {
        return None;
    }
    let unit = normal / length;
    Some(query - unit * (query - a).dot(unit))
}

/// Computes the barycentric coordinates of a point in a triangle plane.
///
/// The dot-product method gives the coordinates of the three corners.
/// The result is `None` when the denominator is zero or not finite.
fn barycentric(a: Vec3, b: Vec3, c: Vec3, point: Vec3) -> Option<[f32; 3]> {
    if !a.is_finite() || !b.is_finite() || !c.is_finite() || !point.is_finite() {
        return None;
    }
    let v0 = b - a;
    let v1 = c - a;
    let v2 = point - a;
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom == 0.0 || !denom.is_finite() {
        return None;
    }
    let wb = (d11 * d20 - d01 * d21) / denom;
    let wc = (d00 * d21 - d01 * d20) / denom;
    let wa = 1.0 - wb - wc;
    let weights = [wa, wb, wc];
    if weights.iter().any(|weight| !weight.is_finite()) {
        None
    } else {
        Some(weights)
    }
}

/// Computes the plane-projection weights and the raw offset of one vertex.
///
/// The offset is the clothing vertex minus the weighted rest position.
/// A degenerate triangle returns a `HumanGeometry` error.
fn plane_weights(
    a: Vec3,
    b: Vec3,
    c: Vec3,
    query: Vec3,
    pointer: &str,
) -> HumanResult<([f32; 3], Vec3)> {
    let Some(projected) = project_onto_plane(a, b, c, query) else {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            pointer.to_string(),
            "fitting triangle is degenerate",
        ));
    };
    let Some(weights) = barycentric(a, b, c, projected) else {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            pointer.to_string(),
            "fitting triangle is degenerate",
        ));
    };
    let offset = query - (a * weights[0] + b * weights[1] + c * weights[2]);
    if !offset.is_finite() {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            pointer.to_string(),
            "fitting offset is not finite",
        ));
    }
    Ok((weights, offset))
}

/// A uniform grid over the reference vertices of one group.
///
/// The grid finds the three nearest vertices without a full scan.
/// Each cell holds the distinct vertex indices that fall in the cell.
struct UniformGrid {
    /// The minimum position of the group bounds.
    origin: Vec3,
    /// The edge length of one cubic cell in metres.
    cell_size: f32,
    /// The smallest cell coordinate of the group per axis.
    min_cell: [i32; 3],
    /// The largest cell coordinate of the group per axis.
    max_cell: [i32; 3],
    /// The vertex indices of each occupied cell.
    cells: BTreeMap<[i32; 3], Vec<u32>>,
}

/// Returns the cell coordinate of a position.
fn cell_coordinates(origin: Vec3, cell_size: f32, position: Vec3) -> [i32; 3] {
    let scaled = ((position - origin) / cell_size).floor();
    [scaled.x as i32, scaled.y as i32, scaled.z as i32]
}

/// Builds the uniform grid of one reference group.
///
/// The caller must pass vertex indices inside `positions` with finite positions.
/// Duplicate indices enter the grid once.
/// The cell size follows the mean vertex spacing of the group bounds.
/// A flat or degenerate bound falls back to a fraction of the largest extent.
fn build_grid(positions: &[Vec3], vertex_ids: &[u32]) -> UniformGrid {
    let unique: Vec<u32> = vertex_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let Some(&first_id) = unique.first() else {
        return UniformGrid {
            origin: Vec3::ZERO,
            cell_size: 1.0,
            min_cell: [0, 0, 0],
            max_cell: [0, 0, 0],
            cells: BTreeMap::new(),
        };
    };
    let mut min = positions[first_id as usize];
    let mut max = min;
    for &id in &unique {
        let position = positions[id as usize];
        min = min.min(position);
        max = max.max(position);
    }
    let extent = max - min;
    let max_extent = extent.x.max(extent.y).max(extent.z);
    let volume = extent.x * extent.y * extent.z;
    let mut cell_size = if volume > 0.0 && volume.is_finite() {
        (volume / unique.len() as f32).cbrt()
    } else {
        0.0
    };
    if !(cell_size > 0.0 && cell_size.is_finite()) {
        cell_size = if max_extent > 0.0 {
            max_extent / 16.0
        } else {
            1.0
        };
    }
    if max_extent > 0.0 {
        cell_size = cell_size.clamp(max_extent / 256.0, max_extent);
    }
    if !(cell_size > 0.0 && cell_size.is_finite()) {
        cell_size = 1.0;
    }
    let mut cells: BTreeMap<[i32; 3], Vec<u32>> = BTreeMap::new();
    let mut min_cell = [i32::MAX, i32::MAX, i32::MAX];
    let mut max_cell = [i32::MIN, i32::MIN, i32::MIN];
    for &id in &unique {
        let cell = cell_coordinates(min, cell_size, positions[id as usize]);
        for axis in 0..3 {
            min_cell[axis] = min_cell[axis].min(cell[axis]);
            max_cell[axis] = max_cell[axis].max(cell[axis]);
        }
        cells.entry(cell).or_default().push(id);
    }
    UniformGrid {
        origin: min,
        cell_size,
        min_cell,
        max_cell,
        cells,
    }
}

/// Finds the three nearest group vertices of one query point.
///
/// The result keeps the order of a brute-force search.
/// The sort key is the squared distance and then the vertex index.
/// The search scans cell rings around the query cell.
/// The search starts at the first ring that can reach the group bounds.
/// The search stops when the scanned box covers the group bounds.
/// The search also stops when the distance to the next unscanned cell
/// exceeds the squared distance of the third best vertex.
/// That stop rule keeps a tie at the boundary in the scanned set.
fn nearest_three(grid: &UniformGrid, positions: &[Vec3], query: Vec3) -> Vec<(u32, f32)> {
    let query_cell = cell_coordinates(grid.origin, grid.cell_size, query);
    let mut radius = 0i32;
    for axis in 0..3 {
        let distance = if query_cell[axis] < grid.min_cell[axis] {
            grid.min_cell[axis].saturating_sub(query_cell[axis])
        } else if query_cell[axis] > grid.max_cell[axis] {
            query_cell[axis].saturating_sub(grid.max_cell[axis])
        } else {
            0
        };
        radius = radius.max(distance);
    }
    let radius_cover: i32 = (0..3)
        .map(|axis| {
            query_cell[axis]
                .saturating_sub(grid.min_cell[axis])
                .max(grid.max_cell[axis].saturating_sub(query_cell[axis]))
        })
        .max()
        .unwrap_or_default();
    let mut best: Vec<(f32, u32)> = Vec::new();
    loop {
        for dx in -radius..=radius {
            for dy in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dy.abs()).max(dz.abs()) != radius {
                        continue;
                    }
                    let cell = [
                        query_cell[0].saturating_add(dx),
                        query_cell[1].saturating_add(dy),
                        query_cell[2].saturating_add(dz),
                    ];
                    let Some(ids) = grid.cells.get(&cell) else {
                        continue;
                    };
                    for &id in ids {
                        if best.iter().any(|&(_, known)| known == id) {
                            continue;
                        }
                        let Some(position) = positions.get(id as usize) else {
                            continue;
                        };
                        let distance_squared = query.distance_squared(*position);
                        if !distance_squared.is_finite() {
                            continue;
                        }
                        if best.len() < 3
                            || distance_squared < best[2].0
                            || (distance_squared <= best[2].0 && id < best[2].1)
                        {
                            best.push((distance_squared, id));
                            best.sort_by(|left, right| {
                                left.0
                                    .total_cmp(&right.0)
                                    .then_with(|| left.1.cmp(&right.1))
                            });
                            best.truncate(3);
                        }
                    }
                }
            }
        }
        let covered = (0..3).all(|axis| {
            query_cell[axis].saturating_sub(radius) <= grid.min_cell[axis]
                && query_cell[axis].saturating_add(radius) >= grid.max_cell[axis]
        });
        if covered {
            break;
        }
        if best.len() == 3 {
            let low = grid.origin
                + Vec3::new(
                    query_cell[0].saturating_sub(radius) as f32,
                    query_cell[1].saturating_sub(radius) as f32,
                    query_cell[2].saturating_sub(radius) as f32,
                ) * grid.cell_size;
            let high = grid.origin
                + Vec3::new(
                    query_cell[0].saturating_add(radius).saturating_add(1) as f32,
                    query_cell[1].saturating_add(radius).saturating_add(1) as f32,
                    query_cell[2].saturating_add(radius).saturating_add(1) as f32,
                ) * grid.cell_size;
            let mut nearest_outside = f32::MAX;
            for distance in [
                query.x - low.x,
                high.x - query.x,
                query.y - low.y,
                high.y - query.y,
                query.z - low.z,
                high.z - query.z,
            ] {
                if distance < nearest_outside {
                    nearest_outside = distance;
                }
            }
            if nearest_outside * nearest_outside > best[2].0 {
                break;
            }
        }
        radius = radius.saturating_add(1);
        if radius > radius_cover {
            break;
        }
    }
    best.into_iter()
        .map(|(distance_squared, id)| (id, distance_squared))
        .collect()
}

/// Returns the total magnitude of the negative barycentric parts of one triangle.
///
/// The projection of the query on the triangle plane gives the weights.
/// A smaller score means that the projection lies closer to the triangle.
/// The result is `None` for a degenerate triangle.
fn negative_weight_score(reference: &BaseModel, triple: [u32; 3], query: Vec3) -> Option<f32> {
    let a = *reference.logical_positions.get(triple[0] as usize)?;
    let b = *reference.logical_positions.get(triple[1] as usize)?;
    let c = *reference.logical_positions.get(triple[2] as usize)?;
    let projected = project_onto_plane(a, b, c, query)?;
    let weights = barycentric(a, b, c, projected)?;
    Some(
        weights
            .iter()
            .map(|weight| if *weight < 0.0 { -*weight } else { 0.0 })
            .sum(),
    )
}

/// Chooses the best reference triangle for one free clothing vertex.
///
/// A polygon that contains all three nearest vertices gives the candidates.
/// Each other case collects the group polygons that touch a nearest vertex,
/// in first-incidence order.
/// The first containing fan triangle with the smallest plane distance wins,
/// searching every incident polygon before any scoring restriction applies.
/// Without a containing triangle, the polygons with the largest count of
/// nearest vertices win (all incident polygons when that count is one).
/// Among the winners, the fan triangle with the smallest negative weight
/// score wins, then the smallest plane distance, then candidate order.
/// The returned weights stay unclamped in the fallback case.
fn best_face_triple(
    reference: &BaseModel,
    group_polygons: &[usize],
    incident: &[Vec<usize>],
    group_name: &str,
    nearest: [u32; 3],
    query: Vec3,
) -> HumanResult<[u32; 3]> {
    let all_three = group_polygons.iter().copied().find(|&index| {
        nearest
            .iter()
            .all(|&vertex| polygon_contains(&reference.polygons[index], vertex))
    });
    let score_of = |index: usize| {
        nearest
            .iter()
            .filter(|&vertex| polygon_contains(&reference.polygons[index], *vertex))
            .count()
    };
    let ordered: Vec<usize> = if all_three.is_some() {
        Vec::new()
    } else {
        let mut ordered: Vec<usize> = Vec::new();
        for vertex in nearest {
            if let Some(polygons) = incident.get(vertex as usize) {
                for &index in polygons {
                    if reference.polygons[index].group == group_name && !ordered.contains(&index) {
                        ordered.push(index);
                    }
                }
            }
        }
        ordered
    };
    let max_score = ordered
        .iter()
        .map(|&index| score_of(index))
        .max()
        .unwrap_or(0);
    let search: Vec<usize> = match all_three {
        Some(index) => vec![index],
        None => ordered.clone(),
    };
    let candidates: Vec<usize> = match all_three {
        Some(index) => vec![index],
        None if max_score <= 1 => ordered.clone(),
        None => ordered
            .iter()
            .copied()
            .filter(|&index| score_of(index) == max_score)
            .collect(),
    };
    if search.is_empty() || candidates.is_empty() {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            pointer_child("/reference/groups", group_name),
            "reference group has no incident polygon for the nearest vertices",
        ));
    }
    let mut containing: Option<(f32, [u32; 3])> = None;
    for &index in &search {
        for triple in fan_triangles(&reference.polygons[index]) {
            let (Some(a), Some(b), Some(c)) = (
                reference.logical_positions.get(triple[0] as usize),
                reference.logical_positions.get(triple[1] as usize),
                reference.logical_positions.get(triple[2] as usize),
            ) else {
                continue;
            };
            let Some(projected) = project_onto_plane(*a, *b, *c, query) else {
                continue;
            };
            let Some(weights) = barycentric(*a, *b, *c, projected) else {
                continue;
            };
            if weights
                .iter()
                .all(|weight| *weight >= -CONTAIN_TOLERANCE && *weight <= 1.0 + CONTAIN_TOLERANCE)
            {
                let distance = query.distance(projected);
                let replace = match containing {
                    None => true,
                    Some((best_distance, _)) => distance < best_distance,
                };
                if replace {
                    containing = Some((distance, triple));
                }
            }
        }
    }
    if let Some((_, triple)) = containing {
        return Ok(triple);
    }
    let mut best_triple: Option<([u32; 3], f32, f32)> = None;
    for &index in &candidates {
        for triple in fan_triangles(&reference.polygons[index]) {
            let Some(score) = negative_weight_score(reference, triple, query) else {
                continue;
            };
            let (Some(a), Some(b), Some(c)) = (
                reference.logical_positions.get(triple[0] as usize),
                reference.logical_positions.get(triple[1] as usize),
                reference.logical_positions.get(triple[2] as usize),
            ) else {
                continue;
            };
            let Some(projected) = project_onto_plane(*a, *b, *c, query) else {
                continue;
            };
            let distance = query.distance(projected);
            let replace = match best_triple {
                None => true,
                Some((_, best_score, best_distance)) => {
                    score < best_score || (score == best_score && distance < best_distance)
                }
            };
            if replace {
                best_triple = Some((triple, score, distance));
            }
        }
    }
    match best_triple {
        Some((triple, _, _)) => Ok(triple),
        None => Err(HumanError::new(
            ErrorCode::HumanGeometry,
            pointer_child("/reference/groups", group_name),
            "reference group polygon has no fitting triangle",
        )),
    }
}

/// The greatest distance from a body vertex to a covering garment surface, in metres.
/// Loose clothing can stand this far from the body in the rest pose.
const COVER_DIST: f32 = 0.06;

/// The distance along a ray where it meets one triangle, within the cover bound.
/// The test is double-sided. `None` means no meeting within the bound.
fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let edge1 = b - a;
    let edge2 = c - a;
    let pvec = dir.cross(edge2);
    let det = edge1.dot(pvec);
    if det.abs() <= 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - a;
    let u = tvec.dot(pvec) * inv_det;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(edge1);
    let v = dir.dot(qvec) * inv_det;
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return None;
    }
    let hit = edge2.dot(qvec) * inv_det;
    (hit > 1e-6 && hit <= COVER_DIST).then_some(hit)
}

/// Computes the hidden body vertices of one garment from its rest geometry.
///
/// A body vertex is hidden when the clothing surface lies along its outward
/// normal within `COVER_DIST` metres, or when a garment vertex references it
/// with non-negligible weight: both mean the garment covers that part of the
/// body. Vertices with no usable normal stay visible unless referenced. The covered set then
/// closes over interior vertices: a vertex whose every incident body
/// triangle has only hidden neighbours is hidden too, repeated to a fixed
/// point. Only vertices of the `body` group (or `visible_body_vertices`
/// when the reference has no such group) can be hidden, because only they
/// render as the body. The result is sorted and unique.
fn hidden_body_vertices(
    reference: &BaseModel,
    clothing: &ClothingMesh,
    bindings: &[FittedVertex],
) -> Vec<u32> {
    let body_ids: Vec<u32> = match reference.groups.get("body") {
        Some(group) => {
            let mut ids = group.clone();
            ids.sort_unstable();
            ids.dedup();
            ids
        }
        None => reference.visible_body_vertices.clone(),
    };
    if body_ids.is_empty() || clothing.positions.is_empty() {
        return Vec::new();
    }
    let body_set: std::collections::BTreeSet<u32> = body_ids.iter().copied().collect();
    let body_polygons: Vec<&Polygon> = reference
        .polygons
        .iter()
        .filter(|polygon| {
            polygon_vertices(polygon)
                .iter()
                .all(|v| body_set.contains(v))
        })
        .collect();
    let mut normals = vec![Vec3::ZERO; reference.logical_positions.len()];
    let mut incident: Vec<Vec<[u32; 3]>> = vec![Vec::new(); reference.logical_positions.len()];
    for polygon in &body_polygons {
        for triple in fan_triangles(polygon) {
            let (a, b, c) = (
                reference.logical_positions[triple[0] as usize],
                reference.logical_positions[triple[1] as usize],
                reference.logical_positions[triple[2] as usize],
            );
            let cross = (b - a).cross(c - a);
            for vertex in triple {
                normals[vertex as usize] += cross;
                incident[vertex as usize].push(triple);
            }
        }
    }
    let triangles: Vec<[u32; 3]> = clothing
        .polygons
        .iter()
        .flat_map(fan_triangles)
        .filter(|triple| {
            triple
                .iter()
                .all(|&v| (v as usize) < clothing.positions.len())
        })
        .collect();
    if triangles.is_empty() {
        return Vec::new();
    }
    // Uniform grid over the clothing triangles, one cell per cover distance.
    // A triangle joins every cell its bounds overlap; a triangle over more
    // than 4096 cells is tested for every query instead.
    let cell_of = |origin: Vec3, point: Vec3| -> [i32; 3] {
        ((point - origin) / COVER_DIST)
            .floor()
            .to_array()
            .map(|v| v as i32)
    };
    let grid_origin = triangles
        .iter()
        .fold(Vec3::splat(f32::INFINITY), |origin, triple| {
            triple
                .iter()
                .fold(origin, |acc, &v| acc.min(clothing.positions[v as usize]))
        });
    let mut grid: BTreeMap<[i32; 3], Vec<u32>> = BTreeMap::new();
    let mut overflow: Vec<u32> = Vec::new();
    for (index, triple) in triangles.iter().enumerate() {
        let (a, b, c) = (
            clothing.positions[triple[0] as usize],
            clothing.positions[triple[1] as usize],
            clothing.positions[triple[2] as usize],
        );
        let lo = cell_of(grid_origin, a.min(b).min(c));
        let hi = cell_of(grid_origin, a.max(b).max(c));
        let cells = (hi[0] - lo[0] + 1)
            .saturating_mul(hi[1] - lo[1] + 1)
            .saturating_mul(hi[2] - lo[2] + 1);
        if cells > 4096 {
            overflow.push(index as u32);
            continue;
        }
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    grid.entry([x, y, z]).or_default().push(index as u32);
                }
            }
        }
    }
    let mut hidden = vec![false; reference.logical_positions.len()];
    for &id in &body_ids {
        let normal = normals[id as usize];
        let length = normal.length();
        if !(length > 1e-12 && length.is_finite()) {
            continue;
        }
        let dir = normal / length;
        let origin = reference.logical_positions[id as usize] + dir * 1e-4;
        let end = origin + dir * COVER_DIST;
        let lo = cell_of(grid_origin, origin.min(end));
        let hi = cell_of(grid_origin, origin.max(end));
        let mut candidates: Vec<u32> = overflow.clone();
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(list) = grid.get(&[x, y, z]) {
                        candidates.extend(list.iter().copied());
                    }
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        let covered = candidates.iter().any(|&index| {
            let triple = triangles[index as usize];
            ray_triangle(
                origin,
                dir,
                clothing.positions[triple[0] as usize],
                clothing.positions[triple[1] as usize],
                clothing.positions[triple[2] as usize],
            )
            .is_some()
        });
        if covered {
            hidden[id as usize] = true;
        }
    }
    for binding in bindings {
        for (slot, &weight) in binding.weights.iter().enumerate() {
            if weight.abs() > SUPPORT_WEIGHT {
                let id = binding.vertices[slot];
                if body_set.contains(&id) {
                    hidden[id as usize] = true;
                }
            }
        }
    }
    loop {
        let mut changed = false;
        for &id in &body_ids {
            if hidden[id as usize] || incident[id as usize].is_empty() {
                continue;
            }
            let interior = incident[id as usize]
                .iter()
                .all(|triple| triple.iter().all(|&v| v == id || hidden[v as usize]));
            if interior {
                hidden[id as usize] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    body_ids
        .into_iter()
        .filter(|&id| hidden[id as usize])
        .collect()
}

/// Pushes one value unless the list already holds it.
fn push_unique(list: &mut Vec<u32>, value: u32) {
    if !list.contains(&value) {
        list.push(value);
    }
}

/// Returns the edge neighbours of each clothing vertex in first-appearance order.
///
/// The edges come from the clothing polygons in order.
/// Each polygon contributes its cyclic corner edges in corner order.
/// The neighbour of an edge endpoint is the other endpoint.
fn clothing_neighbors(clothing: &ClothingMesh) -> Vec<Vec<u32>> {
    let mut neighbors = vec![Vec::new(); clothing.positions.len()];
    for polygon in &clothing.polygons {
        let vertices = polygon_vertices(polygon);
        if vertices.len() < 2 {
            continue;
        }
        for index in 0..vertices.len() {
            let first = vertices[index];
            let second = vertices[(index + 1) % vertices.len()];
            if first == second {
                continue;
            }
            if let Some(list) = neighbors.get_mut(first as usize) {
                push_unique(list, second);
            }
            if let Some(list) = neighbors.get_mut(second as usize) {
                push_unique(list, first);
            }
        }
    }
    neighbors
}

/// Fits a clothing mesh to the hm08 reference body.
///
/// Each clothing group uses the reference group with the same name.
/// A reference group needs at least three vertices.
/// A group with exactly three vertices acts as one rigid triangle.
/// Its area must reach the rigid minimum.
/// A vertex below the snap distance is pinned to the nearest reference vertex.
/// Each other vertex uses the best containing triangle of its group.
/// The weights are the barycentric coordinates of the plane projection.
/// The offset is the raw vector from the weighted rest position.
/// The scale pairs come from `dimension_scales`.
/// The hidden body vertices are computed from garment coverage: a body vertex
/// is hidden when the clothing surface lies along its outward normal, closed
/// over interior body vertices. See `hidden_body_vertices`.
pub fn fit_clothing(
    reference: &BaseModel,
    clothing: &ClothingMesh,
    dimension: &str,
) -> HumanResult<FittedClothing> {
    fit_at(reference, clothing, dimension, None)
}

/// A point outside the projected triangle uses its closest edge. This keeps
/// joint weights convex for the loose fabric and hardware of the walking set.
fn edge_weights(points: [Vec3; 3], anchor: Vec3) -> [f32; 3] {
    let mut distance = f32::INFINITY;
    let mut weights = [0.; 3];
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        let edge = points[j] - points[i];
        let t = ((anchor - points[i]).dot(edge) / edge.length_squared()).clamp(0., 1.);
        let d = anchor.distance_squared(points[i] + edge * t);
        if d < distance {
            distance = d;
            weights = [0.; 3];
            weights[i] = 1. - t;
            weights[j] = t;
        }
    }
    weights
}

/// Generated details use anchors on the helper surface. Each cross section
/// follows one point and retains its offset from that point. With no anchors,
/// preserve the original MakeClothes fit, including extrapolation.
pub(crate) fn fit_at(
    reference: &BaseModel,
    clothing: &ClothingMesh,
    dimension: &str,
    anchors: Option<&[Vec3]>,
) -> HumanResult<FittedClothing> {
    let surface_fit = anchors.is_some();
    let anchors = anchors.unwrap_or(&clothing.positions);
    if surface_fit
        && (anchors.len() != clothing.positions.len() || anchors.iter().any(|p| !p.is_finite()))
    {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "/clothing/anchors",
            "invalid fitting anchors",
        ));
    }
    validate_clothing_mesh(reference, clothing)?;
    validate_reference(reference)?;
    let count = clothing.positions.len();
    let mut vertex_group: Vec<String> = vec![String::new(); count];
    for (name, vertices) in &clothing.groups {
        for &vertex in vertices {
            vertex_group[vertex as usize] = name.clone();
        }
    }
    let mut group_polygons: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); reference.logical_positions.len()];
    for (index, polygon) in reference.polygons.iter().enumerate() {
        group_polygons
            .entry(polygon.group.clone())
            .or_default()
            .push(index);
        for vertex in polygon_vertices(polygon) {
            if let Some(list) = incident.get_mut(vertex as usize) {
                list.push(index);
            }
        }
    }
    let mut kinds = vec![VertexKind::Free; count];
    let mut triples = vec![[0u32; 3]; count];
    let mut exact_ids: Vec<Option<u32>> = vec![None; count];
    for (name, vertices) in &clothing.groups {
        let pointer = pointer_child("/clothing/groups", name);
        let Some(reference_ids) = reference.groups.get(name) else {
            return Err(HumanError::new(
                ErrorCode::HumanStructure,
                pointer,
                format!("clothing group '{name}' is missing from the reference body"),
            ));
        };
        if reference_ids.len() < 3 {
            return Err(HumanError::new(
                ErrorCode::HumanStructure,
                pointer,
                format!("reference group '{name}' has fewer than three vertices"),
            ));
        }
        if reference_ids.len() == 3 {
            let (Some(a_id), Some(b_id), Some(c_id)) = (
                reference_ids.first().copied(),
                reference_ids.get(1).copied(),
                reference_ids.get(2).copied(),
            ) else {
                return Err(HumanError::new(
                    ErrorCode::HumanStructure,
                    pointer,
                    format!("reference group '{name}' has fewer than three vertices"),
                ));
            };
            let a = reference_position(reference, a_id, &pointer)?;
            let b = reference_position(reference, b_id, &pointer)?;
            let c = reference_position(reference, c_id, &pointer)?;
            let area = (b - a).cross(c - a).length() * 0.5;
            if !area.is_finite() || area < RIGID_AREA_MIN {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    pointer,
                    "rigid reference triangle area is below the minimum",
                ));
            }
            for &vertex in vertices {
                kinds[vertex as usize] = VertexKind::Rigid;
                triples[vertex as usize] = [a_id, b_id, c_id];
            }
            continue;
        }
        let grid = build_grid(&reference.logical_positions, reference_ids);
        let polygons_for_group: &[usize] = match group_polygons.get(name) {
            Some(polygons) => polygons,
            None => &[],
        };
        for &vertex in vertices {
            let query = anchors[vertex as usize];
            let nearest = nearest_three(&grid, &reference.logical_positions, query);
            if nearest.len() < 3 {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    pointer_child("/clothing/groups", name),
                    "reference group has fewer than three distinct vertices",
                ));
            }
            let (nearest_id, nearest_distance_squared) = nearest[0];
            if nearest_distance_squared.is_finite() && nearest_distance_squared.sqrt() < SNAP_DIST {
                kinds[vertex as usize] = VertexKind::Exact;
                exact_ids[vertex as usize] = Some(nearest_id);
                triples[vertex as usize] = [nearest_id, nearest_id, nearest_id];
                continue;
            }
            let nearest_triple = [nearest[0].0, nearest[1].0, nearest[2].0];
            triples[vertex as usize] = best_face_triple(
                reference,
                polygons_for_group,
                &incident,
                name,
                nearest_triple,
                query,
            )?;
            kinds[vertex as usize] = VertexKind::Free;
        }
    }
    let neighbors = clothing_neighbors(clothing);
    for vertex in 0..count {
        if kinds[vertex] != VertexKind::Free {
            continue;
        }
        let mut pinned: Vec<u32> = Vec::new();
        for &neighbor in &neighbors[vertex] {
            let body_id = match exact_ids.get(neighbor as usize) {
                Some(Some(id)) => *id,
                _ => continue,
            };
            if !pinned.contains(&body_id) {
                pinned.push(body_id);
            }
        }
        if pinned.len() < 2 {
            continue;
        }
        let (first, second) = (pinned[0], pinned[1]);
        let group = &vertex_group[vertex];
        let Some(polygons) = group_polygons.get(group) else {
            continue;
        };
        for &index in polygons {
            let polygon = &reference.polygons[index];
            if polygon_contains(polygon, first) && polygon_contains(polygon, second) {
                if let Some(extra) = polygon_vertices(polygon)
                    .into_iter()
                    .find(|&candidate| candidate != first && candidate != second)
                {
                    triples[vertex] = [first, second, extra];
                }
                break;
            }
        }
    }
    let mut bindings: Vec<FittedVertex> = Vec::with_capacity(count);
    for vertex in 0..count {
        let mut binding = if kinds[vertex] == VertexKind::Exact {
            let Some(id) = exact_ids[vertex] else {
                return Err(HumanError::new(
                    ErrorCode::HumanGeometry,
                    format!("/clothing/positions/{vertex}"),
                    "exact clothing vertex has no reference vertex",
                ));
            };
            FittedVertex {
                vertices: [id, id, id],
                weights: [1.0, 0.0, 0.0],
                offset: Vec3::ZERO,
            }
        } else {
            let [a_id, b_id, c_id] = triples[vertex];
            let pointer = format!("/clothing/positions/{vertex}");
            let a = reference_position(reference, a_id, &pointer)?;
            let b = reference_position(reference, b_id, &pointer)?;
            let c = reference_position(reference, c_id, &pointer)?;
            let (mut weights, mut offset) = plane_weights(a, b, c, anchors[vertex], &pointer)?;
            if surface_fit && weights.iter().any(|&w| w < 0.) {
                weights = edge_weights([a, b, c], anchors[vertex]);
                offset = anchors[vertex] - (a * weights[0] + b * weights[1] + c * weights[2]);
            }
            FittedVertex {
                vertices: triples[vertex],
                weights,
                offset,
            }
        };
        binding.offset += clothing.positions[vertex] - anchors[vertex];
        bindings.push(binding);
    }
    let pairs = dimension_scales(dimension)?;
    let mut scale: [Option<AxisScale>; 3] = [None, None, None];
    for axis in 0..3 {
        if let Some((a_id, b_id)) = pairs[axis] {
            let pointer = pointer_child("/dimensions", dimension);
            let a = reference_position(reference, a_id, &pointer)?;
            let b = reference_position(reference, b_id, &pointer)?;
            let distance = (component(a, axis) - component(b, axis)).abs();
            if distance.is_finite() && distance > 1e-8 {
                scale[axis] = Some(AxisScale {
                    vertices: [a_id, b_id],
                    source_distance_meters: distance,
                });
            }
        }
    }
    let delete_vertices = hidden_body_vertices(reference, clothing, &bindings);
    Ok(FittedClothing {
        bindings,
        scale,
        delete_vertices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::geometry::Corner;
    use human_core::{AssetId, ContentDigest, Vec2};

    fn polygon(vertex_ids: &[u32], group: &str) -> Polygon {
        Polygon {
            corners: vertex_ids
                .iter()
                .map(|&id| Corner {
                    logical_vertex: id,
                    uv: id,
                })
                .collect(),
            group: group.to_string(),
        }
    }

    fn reference_model(
        positions: Vec<Vec3>,
        groups: BTreeMap<String, Vec<u32>>,
        polygons: Vec<Polygon>,
    ) -> BaseModel {
        let count = positions.len();
        BaseModel {
            id: AssetId::new("human.hm08/base").expect("test asset id"),
            digest: ContentDigest::of(b"fitting test"),
            logical_positions: positions,
            uvs: vec![Vec2::ZERO; count],
            polygons,
            groups,
            visible_body_vertices: (0..count as u32).collect(),
        }
    }

    fn padded_reference(
        positions: Vec<Vec3>,
        groups: BTreeMap<String, Vec<u32>>,
        polygons: Vec<Polygon>,
    ) -> BaseModel {
        let mut padded = positions;
        padded.resize(15128, Vec3::ZERO);
        reference_model(padded, groups, polygons)
    }

    fn quad_reference() -> BaseModel {
        padded_reference(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
            ],
            BTreeMap::from([("torso".to_string(), vec![0, 1, 2, 3])]),
            vec![polygon(&[0, 1, 2, 3], "torso")],
        )
    }

    fn quad_clothing(first: Vec3) -> ClothingMesh {
        ClothingMesh {
            positions: vec![
                first,
                Vec3::new(1.9, 0.1, 0.01),
                Vec3::new(1.9, 1.9, 0.01),
                Vec3::new(0.1, 1.9, 0.01),
            ],
            uvs: vec![Vec2::ZERO; 4],
            polygons: vec![polygon(&[0, 1, 2, 3], "torso")],
            groups: BTreeMap::from([("torso".to_string(), vec![0, 1, 2, 3])]),
            cloth: None,
            subdivision: 0,
        }
    }

    #[test]
    fn shared_outfit_anchor_preserves_shape_and_stays_on_the_helper() {
        let body = quad_reference();
        let clothing = quad_clothing(Vec3::new(-0.2, 0.1, 0.01));
        let anchors = [Vec3::new(-0.1, 0.8, 0.05); 4];
        let fit = fit_at(&body, &clothing, "Body", Some(&anchors)).unwrap();
        for (binding, position) in fit.bindings.iter().zip(&clothing.positions) {
            assert_eq!(binding.vertices, fit.bindings[0].vertices);
            assert_eq!(binding.weights, fit.bindings[0].weights);
            assert!(binding.weights.iter().all(|&w| w >= 0.));
            let rest: Vec3 = binding
                .vertices
                .iter()
                .zip(binding.weights)
                .map(|(&id, w)| body.logical_positions[id as usize] * w)
                .sum();
            assert!(rest.distance(Vec3::new(0., 0.8, 0.)) < 1e-6);
            assert!((rest + binding.offset).distance(*position) < 1e-6);
        }
        assert!(fit_at(&body, &clothing, "Body", Some(&anchors[..2])).is_err());
        let imported = fit_clothing(&body, &clothing, "Body").unwrap();
        assert!(imported.bindings[0].weights.iter().any(|&w| w < 0.));
    }

    #[test]
    fn barycentric_on_known_triangle() {
        let a = Vec3::ZERO;
        let b = Vec3::new(2.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 2.0, 0.0);
        let weights =
            barycentric(a, b, c, Vec3::new(0.5, 0.5, 0.0)).expect("point lies in the plane");
        assert!((weights[0] - 0.5).abs() < 1e-6);
        assert!((weights[1] - 0.25).abs() < 1e-6);
        assert!((weights[2] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn containing_triangle_regression() {
        let reference = quad_reference();
        let clothing = quad_clothing(Vec3::new(0.5, 1.5, 0.01));
        let fitted = fit_clothing(&reference, &clothing, "Body").expect("quad fitting succeeds");
        let binding = &fitted.bindings[0];
        assert_eq!(binding.vertices, [0, 2, 3]);
        assert!(
            binding
                .weights
                .iter()
                .all(|&weight| (0.0..=1.0).contains(&weight))
        );
        assert!(fitted.scale.iter().all(|entry| entry.is_none()));
        let rest = reference.logical_positions[binding.vertices[0] as usize] * binding.weights[0]
            + reference.logical_positions[binding.vertices[1] as usize] * binding.weights[1]
            + reference.logical_positions[binding.vertices[2] as usize] * binding.weights[2];
        let reconstructed = rest + binding.offset;
        assert!(reconstructed.distance(clothing.positions[0]) < 1e-6);
        // Every reference vertex is referenced by the clothing quad, so all
        // four are hidden even though the garment surface is inset.
        assert_eq!(fitted.delete_vertices, vec![0, 1, 2, 3]);
    }

    #[test]
    fn exact_snap_below_and_above_threshold() {
        let reference = quad_reference();
        let below_clothing = quad_clothing(Vec3::new(3e-6, 0.0, 0.0));
        let below = fit_clothing(&reference, &below_clothing, "Body").expect("snap fit succeeds");
        assert_eq!(below.bindings[0].vertices, [0, 0, 0]);
        assert_eq!(below.bindings[0].weights, [1.0, 0.0, 0.0]);
        assert_eq!(below.bindings[0].offset, Vec3::ZERO);
        let above_clothing = quad_clothing(Vec3::new(2e-5, 0.0, 0.0));
        let above = fit_clothing(&reference, &above_clothing, "Body").expect("free fit succeeds");
        assert_ne!(above.bindings[0].weights, [1.0, 0.0, 0.0]);
        assert_eq!(above.bindings[0].vertices, [0, 1, 2]);
    }

    #[test]
    fn rigid_degenerate_area_fails() {
        let reference = reference_model(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            BTreeMap::from([("sole".to_string(), vec![0, 1, 2])]),
            vec![polygon(&[0, 1, 2], "sole")],
        );
        let clothing = ClothingMesh {
            positions: vec![
                Vec3::new(0.5, 0.0, 0.01),
                Vec3::new(1.5, 0.0, 0.01),
                Vec3::new(1.0, 0.5, 0.01),
            ],
            uvs: vec![Vec2::ZERO; 3],
            polygons: vec![polygon(&[0, 1, 2], "sole")],
            groups: BTreeMap::from([("sole".to_string(), vec![0, 1, 2])]),
            cloth: None,
            subdivision: 0,
        };
        let error = fit_clothing(&reference, &clothing, "Body")
            .expect_err("collinear rigid triangle must fail");
        assert_eq!(error.code, ErrorCode::HumanGeometry);
    }

    struct Lcg(u64);

    impl Lcg {
        fn next_unit(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32) / 2147483648.0
        }

        fn point(&mut self) -> Vec3 {
            Vec3::new(
                self.next_unit() * 2.0,
                self.next_unit() * 2.0,
                self.next_unit() * 2.0,
            )
        }
    }

    fn brute_nearest(positions: &[Vec3], query: Vec3) -> Vec<(u32, f32)> {
        let mut scored: Vec<(f32, u32)> = positions
            .iter()
            .enumerate()
            .map(|(index, position)| (query.distance_squared(*position), index as u32))
            .collect();
        scored.sort_by(|left, right| {
            left.0
                .total_cmp(&right.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        scored
            .into_iter()
            .take(3)
            .map(|(distance, id)| (id, distance))
            .collect()
    }

    #[test]
    fn grid_search_matches_brute_force() {
        let mut lcg = Lcg(0x1234_5678);
        let positions: Vec<Vec3> = (0..200).map(|_| lcg.point()).collect();
        let ids: Vec<u32> = (0..positions.len() as u32).collect();
        let grid = build_grid(&positions, &ids);
        let mut queries: Vec<Vec3> = (0..20).map(|_| lcg.point()).collect();
        queries.push(Vec3::new(5.0, 5.0, 5.0));
        queries.push(positions[7]);
        for query in queries {
            let actual = nearest_three(&grid, &positions, query);
            let expected = brute_nearest(&positions, query);
            assert_eq!(actual.len(), expected.len());
            for (actual_item, expected_item) in actual.iter().zip(expected.iter()) {
                assert_eq!(actual_item.0, expected_item.0);
                assert!((actual_item.1 - expected_item.1).abs() < 1e-12);
            }
        }
    }
}

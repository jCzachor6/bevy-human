//! Shared submesh extraction, clipping, and mesh building for the garment generators.
//!
//! All positions in this module are in metres in the reference-body space.
//! A submesh uses local vertex indices that start at zero for each extraction.
//! The UV slice of a submesh holds the distinct source UV coordinates in first-use order.

use crate::mesh::ClothingMesh;
use human_core::geometry::{BaseModel, Corner, Polygon};
use human_core::{ErrorCode, HumanError, HumanResult, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// Returns a geometry error for the generators.
fn geometry_error(pointer: impl Into<String>, message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanGeometry, pointer, message)
}

/// A mesh extracted from one group of the reference body.
///
/// The positions use local indices that start at zero.
/// Each corner refers to a local vertex and to an entry of `uvs`.
/// The UV entries keep the first-use order of the source UV indices.
#[derive(Clone, Debug)]
pub(crate) struct Submesh {
    /// The vertex positions in metres in the reference-body space.
    pub(crate) positions: Vec<Vec3>,
    /// The distinct UV coordinates in first-use order.
    pub(crate) uvs: Vec<Vec2>,
    /// The polygons of the submesh with local indices.
    pub(crate) polygons: Vec<Polygon>,
}

/// Returns one UV coordinate for each submesh vertex.
///
/// The coordinate comes from the first corner that refers to the vertex.
/// A vertex without a corner receives the zero coordinate.
/// The result holds one entry for each position.
pub(crate) fn expanded_vertex_uvs(submesh: &Submesh) -> Vec<Vec2> {
    let mut uvs = vec![Vec2::ZERO; submesh.positions.len()];
    let mut seen = vec![false; submesh.positions.len()];
    for polygon in &submesh.polygons {
        for corner in &polygon.corners {
            let vertex = corner.logical_vertex as usize;
            if vertex < uvs.len()
                && !seen[vertex]
                && let Some(uv) = submesh.uvs.get(corner.uv as usize)
            {
                uvs[vertex] = *uv;
                seen[vertex] = true;
            }
        }
    }
    uvs
}

/// Extracts one vertex group of the reference body as a submesh.
///
/// The vertices keep ascending source order and receive local indices from zero.
/// The UV slice keeps the first-use order of the source UV indices.
/// A missing group or a corner outside the group returns an error.
pub(crate) fn extract_group(reference: &BaseModel, group: &str) -> HumanResult<Submesh> {
    let Some(source_ids) = reference.groups.get(group) else {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            human_core::error::pointer_child("/generators/groups", group),
            format!("reference group '{group}' is missing"),
        ));
    };
    if source_ids.is_empty() {
        return Err(geometry_error(
            human_core::error::pointer_child("/generators/groups", group),
            format!("reference group '{group}' must be nonempty"),
        ));
    }
    let sorted: Vec<u32> = source_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut positions: Vec<Vec3> = Vec::with_capacity(sorted.len());
    for (local, source) in sorted.iter().enumerate() {
        let Some(position) = reference.logical_positions.get(*source as usize) else {
            return Err(geometry_error(
                human_core::error::pointer_child("/generators/groups", group),
                format!("reference group '{group}' vertex index is outside the reference body"),
            ));
        };
        if !position.is_finite() {
            return Err(geometry_error(
                human_core::error::pointer_child("/generators/groups", group),
                format!("reference group '{group}' position must be finite"),
            ));
        }
        remap.insert(*source, local as u32);
        positions.push(*position);
    }
    let mut uv_remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut uvs: Vec<Vec2> = Vec::new();
    let mut polygons: Vec<Polygon> = Vec::new();
    for (index, polygon) in reference.polygons.iter().enumerate() {
        if polygon.group != group {
            continue;
        }
        if !(3..=4).contains(&polygon.corners.len()) {
            return Err(geometry_error(
                format!("/generators/polygons/{index}"),
                "reference polygon must have three or four corners",
            ));
        }
        let mut corners: Vec<Corner> = Vec::with_capacity(polygon.corners.len());
        for corner in &polygon.corners {
            let Some(&local) = remap.get(&corner.logical_vertex) else {
                return Err(geometry_error(
                    format!("/generators/polygons/{index}"),
                    "reference polygon corner vertex is outside the extracted group",
                ));
            };
            let Some(uv) = reference.uvs.get(corner.uv as usize) else {
                return Err(geometry_error(
                    format!("/generators/polygons/{index}"),
                    "reference polygon corner uv index is outside the reference body",
                ));
            };
            if !uv.is_finite() {
                return Err(geometry_error(
                    format!("/generators/polygons/{index}"),
                    "reference uv coordinate must be finite",
                ));
            }
            let local_uv = match uv_remap.get(&corner.uv) {
                Some(&existing) => existing,
                None => {
                    let existing = uvs.len() as u32;
                    uvs.push(*uv);
                    uv_remap.insert(corner.uv, existing);
                    existing
                }
            };
            corners.push(Corner {
                logical_vertex: local,
                uv: local_uv,
            });
        }
        polygons.push(Polygon {
            corners,
            group: polygon.group.clone(),
        });
    }
    Ok(Submesh {
        positions,
        uvs,
        polygons,
    })
}

/// Computes smooth vertex normals from fan-triangulated polygons.
///
/// The cross products of all fan triangles accumulate per vertex.
/// A zero or non-finite accumulated normal returns an error.
pub(crate) fn smooth_normals(positions: &[Vec3], polygons: &[Polygon]) -> HumanResult<Vec<Vec3>> {
    if positions.is_empty() {
        return Err(geometry_error(
            "/generators/normals",
            "positions must be nonempty",
        ));
    }
    if positions.iter().any(|position| !position.is_finite()) {
        return Err(geometry_error(
            "/generators/normals",
            "positions must be finite",
        ));
    }
    let mut accumulated = vec![Vec3::ZERO; positions.len()];
    for (index, polygon) in polygons.iter().enumerate() {
        if polygon.corners.len() < 3 {
            return Err(geometry_error(
                format!("/generators/polygons/{index}"),
                "polygon must have at least three corners",
            ));
        }
        for corner in &polygon.corners {
            if corner.logical_vertex as usize >= positions.len() {
                return Err(geometry_error(
                    format!("/generators/polygons/{index}"),
                    "polygon corner index is outside the positions",
                ));
            }
        }
        let first = positions[polygon.corners[0].logical_vertex as usize];
        for window in polygon.corners.windows(2).skip(1) {
            let b = positions[window[0].logical_vertex as usize];
            let c = positions[window[1].logical_vertex as usize];
            let normal = (b - first).cross(c - first);
            if !normal.is_finite() {
                return Err(geometry_error(
                    format!("/generators/polygons/{index}"),
                    "polygon normal must be finite",
                ));
            }
            for corner in [&polygon.corners[0], &window[0], &window[1]] {
                accumulated[corner.logical_vertex as usize] += normal;
            }
        }
    }
    let mut normals: Vec<Vec3> = Vec::with_capacity(positions.len());
    for (index, normal) in accumulated.iter().enumerate() {
        let length = normal.length();
        if length == 0.0 || !length.is_finite() {
            return Err(geometry_error(
                format!("/generators/normals/{index}"),
                "vertex normal must be nonzero and finite",
            ));
        }
        normals.push(*normal / length);
    }
    Ok(normals)
}

/// Moves each position along its normal by the clearance.
///
/// A missing normal leaves the position unchanged.
/// The clearance is in metres.
pub(crate) fn offset_positions(positions: &[Vec3], normals: &[Vec3], clearance: f32) -> Vec<Vec3> {
    positions
        .iter()
        .enumerate()
        .map(|(index, position)| match normals.get(index) {
            Some(normal) => *position + *normal * clearance,
            None => *position,
        })
        .collect()
}

/// One point of a polygon while clipping runs.
///
/// An original point keeps its source vertex and UV index.
/// A cut point keeps the sorted pair of its edge vertices.
#[derive(Clone, Copy)]
struct ClipPoint {
    /// The position of the point.
    position: Vec3,
    /// The UV coordinate of the point.
    uv: Vec2,
    /// The source vertex of an original point.
    source_vertex: Option<u32>,
    /// The UV index of an original point in the source UV slice.
    source_uv: u32,
    /// The sorted edge pair of a cut point.
    edge: Option<(u32, u32)>,
}

/// Returns the cut point on the edge from `previous` to `current`.
///
/// The position and the UV coordinate interpolate linearly on the edge.
/// The cut point lies exactly on the cut height.
fn clip_intersection(previous: &ClipPoint, current: &ClipPoint, cut: f32) -> ClipPoint {
    let span = current.position.y - previous.position.y;
    let fraction = if span != 0.0 {
        ((cut - previous.position.y) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut position = previous.position.lerp(current.position, fraction);
    position.y = cut;
    let edge = match (previous.source_vertex, current.source_vertex) {
        (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
        _ => None,
    };
    ClipPoint {
        position,
        uv: previous.uv.lerp(current.uv, fraction),
        source_vertex: None,
        source_uv: u32::MAX,
        edge,
    }
}

/// Clips each polygon by one horizontal half-space and fan-triangulates the result.
///
/// The flag keeps the part at or above `y` when it is true.
/// The flag keeps the part at or below `y` when it is false.
/// Positions and UV coordinates interpolate on every cut edge.
/// Uncut vertices deduplicate by exact source vertex.
/// Cut vertices deduplicate by their sorted edge pair.
/// The output polygons are triangles.
pub(crate) fn clip_y(
    mesh: &Submesh,
    keep_at_or_above: bool,
    y: f32,
    _uvs_from_positions: bool,
) -> Submesh {
    let within = |value: f32| {
        if keep_at_or_above {
            value >= y
        } else {
            value <= y
        }
    };
    let mut positions: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<Vec2> = mesh.uvs.clone();
    let mut polygons: Vec<Polygon> = Vec::new();
    let mut vertex_map: BTreeMap<u32, u32> = BTreeMap::new();
    let mut cut_map: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for polygon in &mesh.polygons {
        if polygon.corners.len() < 3 {
            continue;
        }
        let input: Vec<ClipPoint> = polygon
            .corners
            .iter()
            .filter_map(|corner| {
                let position = mesh.positions.get(corner.logical_vertex as usize)?;
                let uv = mesh
                    .uvs
                    .get(corner.uv as usize)
                    .copied()
                    .unwrap_or(Vec2::ZERO);
                Some(ClipPoint {
                    position: *position,
                    uv,
                    source_vertex: Some(corner.logical_vertex),
                    source_uv: corner.uv,
                    edge: None,
                })
            })
            .collect();
        if input.len() < 3 {
            continue;
        }
        let mut clipped: Vec<ClipPoint> = Vec::new();
        for index in 0..input.len() {
            let current = &input[index];
            let previous = &input[(index + input.len() - 1) % input.len()];
            let current_within = within(current.position.y);
            let previous_within = within(previous.position.y);
            if current_within && previous_within {
                clipped.push(*current);
            } else if current_within {
                clipped.push(clip_intersection(previous, current, y));
                clipped.push(*current);
            } else if previous_within {
                clipped.push(clip_intersection(previous, current, y));
            }
        }
        if clipped.len() < 3 {
            continue;
        }
        let mut mapped: Vec<(u32, u32)> = Vec::new();
        for point in &clipped {
            let pair = if let Some(source) = point.source_vertex {
                let out_vertex = match vertex_map.get(&source) {
                    Some(&existing) => existing,
                    None => {
                        let existing = positions.len() as u32;
                        positions.push(point.position);
                        vertex_map.insert(source, existing);
                        existing
                    }
                };
                (out_vertex, point.source_uv)
            } else if let Some(edge) = point.edge {
                match cut_map.get(&edge) {
                    Some(&existing) => existing,
                    None => {
                        let vertex = positions.len() as u32;
                        positions.push(point.position);
                        uvs.push(point.uv);
                        let uv_index = (uvs.len() - 1) as u32;
                        cut_map.insert(edge, (vertex, uv_index));
                        (vertex, uv_index)
                    }
                }
            } else {
                continue;
            };
            if mapped.last().is_some_and(|&(vertex, _)| vertex == pair.0) {
                continue;
            }
            mapped.push(pair);
        }
        if mapped.len() > 3
            && mapped
                .first()
                .is_some_and(|&(vertex, _)| vertex == mapped[mapped.len() - 1].0)
        {
            mapped.pop();
        }
        if mapped.len() < 3 {
            continue;
        }
        for window in mapped.windows(2).skip(1) {
            let corners = [mapped[0], window[0], window[1]];
            if corners[0].0 == corners[1].0
                || corners[1].0 == corners[2].0
                || corners[0].0 == corners[2].0
            {
                continue;
            }
            polygons.push(Polygon {
                corners: corners
                    .iter()
                    .map(|&(vertex, uv)| Corner {
                        logical_vertex: vertex,
                        uv,
                    })
                    .collect(),
                group: polygon.group.clone(),
            });
        }
    }
    Submesh {
        positions,
        uvs,
        polygons,
    }
}

/// Builds a clothing mesh one vertex and polygon at a time.
///
/// The UV slice holds one coordinate for each position.
/// Each new corner refers to the UV coordinate of its own vertex.
#[derive(Clone, Debug, Default)]
pub(crate) struct MeshBuilder {
    /// The vertex positions in metres.
    pub(crate) positions: Vec<Vec3>,
    /// One UV coordinate for each position.
    pub(crate) uvs: Vec<Vec2>,
    /// The polygons of the mesh.
    pub(crate) polygons: Vec<Polygon>,
}

impl MeshBuilder {
    /// Returns an empty builder.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds one vertex with its UV coordinate and returns its index.
    pub(crate) fn add_vertex(&mut self, position: Vec3, uv: Vec2) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(position);
        self.uvs.push(uv);
        index
    }

    /// Adds one triangle with the given render group.
    pub(crate) fn add_tri(&mut self, a: u32, b: u32, c: u32, group: &str) {
        self.polygons.push(Polygon {
            corners: [a, b, c]
                .iter()
                .map(|&vertex| Corner {
                    logical_vertex: vertex,
                    uv: vertex,
                })
                .collect(),
            group: group.to_string(),
        });
    }

    /// Adds one quad with corners in boundary order and the given render group.
    pub(crate) fn add_quad(&mut self, a: u32, b: u32, c: u32, d: u32, group: &str) {
        self.polygons.push(Polygon {
            corners: [a, b, c, d]
                .iter()
                .map(|&vertex| Corner {
                    logical_vertex: vertex,
                    uv: vertex,
                })
                .collect(),
            group: group.to_string(),
        });
    }

    /// Starts a builder from a submesh and expands the UV slice per vertex.
    ///
    /// Each vertex keeps the UV coordinate of its first corner.
    /// Each corner then refers to the UV coordinate of its own vertex.
    /// The render groups of the submesh polygons stay unchanged.
    pub(crate) fn from_submesh(submesh: &Submesh) -> Self {
        let polygons = submesh
            .polygons
            .iter()
            .map(|polygon| Polygon {
                corners: polygon
                    .corners
                    .iter()
                    .map(|corner| Corner {
                        logical_vertex: corner.logical_vertex,
                        uv: corner.logical_vertex,
                    })
                    .collect(),
                group: polygon.group.clone(),
            })
            .collect();
        Self {
            positions: submesh.positions.clone(),
            uvs: expanded_vertex_uvs(submesh),
            polygons,
        }
    }

    /// Finishes the builder into a clothing mesh with the given vertex groups.
    pub(crate) fn finish(self, groups: BTreeMap<String, Vec<u32>>) -> ClothingMesh {
        ClothingMesh {
            positions: self.positions,
            uvs: self.uvs,
            polygons: self.polygons,
            groups,
        }
    }
}

/// Returns the boundary loops of a mesh in angle order around each loop centroid.
///
/// An undirected edge used exactly once belongs to a boundary.
/// The loops chain along those boundary edges.
/// Each loop sorts by the angle `atan2(z - cz, x - cx)` around its centroid.
/// The smallest angle starts each loop and the vertex index breaks ties.
/// A loop with fewer than three vertices returns an error.
pub(crate) fn boundary_loops(
    positions: &[Vec3],
    polygons: &[Polygon],
) -> HumanResult<Vec<Vec<u32>>> {
    if positions.is_empty() {
        return Err(geometry_error(
            "/generators/boundary",
            "positions must be nonempty",
        ));
    }
    let mut edge_counts: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (index, polygon) in polygons.iter().enumerate() {
        if polygon.corners.len() < 3 {
            return Err(geometry_error(
                format!("/generators/polygons/{index}"),
                "polygon must have at least three corners",
            ));
        }
        for corner in &polygon.corners {
            if corner.logical_vertex as usize >= positions.len() {
                return Err(geometry_error(
                    format!("/generators/polygons/{index}"),
                    "polygon corner index is outside the positions",
                ));
            }
        }
        for window in polygon.corners.windows(2) {
            let a = window[0].logical_vertex;
            let b = window[1].logical_vertex;
            let key = (a.min(b), a.max(b));
            *edge_counts.entry(key).or_insert(0) += 1;
        }
        let first = polygon.corners[0].logical_vertex;
        let last = polygon.corners[polygon.corners.len() - 1].logical_vertex;
        let key = (first.min(last), first.max(last));
        *edge_counts.entry(key).or_insert(0) += 1;
    }
    let boundary_edges: Vec<(u32, u32)> = edge_counts
        .into_iter()
        .filter(|&(_, count)| count == 1)
        .map(|(edge, _)| edge)
        .collect();
    let mut adjacency: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for &(a, b) in &boundary_edges {
        adjacency.entry(a).or_default().insert(b);
        adjacency.entry(b).or_default().insert(a);
    }
    let normalized = |a: u32, b: u32| (a.min(b), a.max(b));
    let mut visited: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut loops: Vec<Vec<u32>> = Vec::new();
    for &(start_a, start_b) in &boundary_edges {
        if visited.contains(&(start_a, start_b)) {
            continue;
        }
        let mut loop_vertices: Vec<u32> = vec![start_a];
        let mut current = start_a;
        let mut next = start_b;
        loop {
            visited.insert(normalized(current, next));
            if next == start_a {
                break;
            }
            loop_vertices.push(next);
            if loop_vertices.len() > boundary_edges.len() + 1 {
                return Err(geometry_error(
                    "/generators/boundary",
                    "boundary loop chaining failed",
                ));
            }
            let Some(neighbors) = adjacency.get(&next) else {
                return Err(geometry_error(
                    "/generators/boundary",
                    "boundary loop chaining failed",
                ));
            };
            let mut successor: Option<u32> = None;
            for &neighbor in neighbors {
                if neighbor != current && !visited.contains(&normalized(next, neighbor)) {
                    successor = Some(neighbor);
                    break;
                }
            }
            let Some(successor) = successor else {
                return Err(geometry_error(
                    "/generators/boundary",
                    "boundary loop chaining failed",
                ));
            };
            current = next;
            next = successor;
        }
        if loop_vertices.len() < 3 {
            return Err(geometry_error(
                "/generators/boundary",
                "boundary loop must have at least three vertices",
            ));
        }
        let mut centroid = Vec3::ZERO;
        for &vertex in &loop_vertices {
            let Some(position) = positions.get(vertex as usize) else {
                return Err(geometry_error(
                    "/generators/boundary",
                    "boundary vertex index is outside the positions",
                ));
            };
            if !position.is_finite() {
                return Err(geometry_error(
                    "/generators/boundary",
                    "boundary vertex position must be finite",
                ));
            }
            centroid += *position;
        }
        centroid /= loop_vertices.len() as f32;
        loop_vertices.sort_by(|&a, &b| {
            let pa = positions[a as usize];
            let pb = positions[b as usize];
            let angle_a = (pa.z - centroid.z).atan2(pa.x - centroid.x);
            let angle_b = (pb.z - centroid.z).atan2(pb.x - centroid.x);
            angle_a.total_cmp(&angle_b).then_with(|| a.cmp(&b))
        });
        loops.push(loop_vertices);
    }
    Ok(loops)
}

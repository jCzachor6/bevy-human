//! Clothing GLB input for fitting.
//!
//! The parser reads one embedded-binary glTF file whose named nodes carry the
//! clothing parts, applies each part node transform accumulated from its parents, and merges every mesh
//! primitive of a part into a single clothing mesh with triangle polygons.

use crate::mesh::ClothingMesh;
use human_core::geometry::{Corner, Polygon};
use human_core::{ErrorCode, HumanError, HumanResult, Mat4, Quat, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// Resource limits for parsing a clothing GLB file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlbLimits {
    /// The maximum accepted input size in bytes.
    pub file_bytes: u64,
    /// The maximum cumulative vertex count across every primitive.
    pub max_vertices: usize,
    /// The maximum cumulative triangle count across every primitive.
    pub max_polygons: usize,
}

impl Default for GlbLimits {
    fn default() -> Self {
        Self {
            file_bytes: 128 * 1024 * 1024,
            max_vertices: 500_000,
            max_polygons: 500_000,
        }
    }
}

fn structure(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanStructure, "/glb", message)
}

fn limit(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanResourceLimit, "/glb", message)
}

/// Parses a clothing GLB file into one named clothing mesh per part node.
///
/// The input must be a GLB 2.0 document with a single embedded binary buffer,
/// no required extensions, no matrix node transforms, and no skins or morph
/// targets, and the first scene is traversed depth-first from its root nodes.
/// Each node with a mesh becomes one part named after the node or its mesh,
/// its primitive positions take the node translation, rotation, and scale,
/// and later primitives of the same part are offset onto the merged vertex
/// list with a zero uv wherever a primitive has no texture coordinates. Parts
/// are returned in traversal order and every failure is reported as a
/// structure or resource-limit error without panicking on malformed input.
pub fn parse_clothing_glb(
    bytes: &[u8],
    limits: &GlbLimits,
) -> HumanResult<Vec<(String, ClothingMesh)>> {
    if bytes.len() as u64 > limits.file_bytes {
        return Err(limit("the glb file exceeds the size limit"));
    }
    let gltf = gltf::Gltf::from_slice(bytes).map_err(|_| structure("invalid glb document"))?;
    let bin = gltf
        .blob
        .as_deref()
        .ok_or_else(|| structure("the glb document has no embedded binary buffer"))?;
    if gltf.buffers().count() != 1 {
        return Err(structure(
            "the glb document must contain exactly one buffer",
        ));
    }
    let buffer = gltf
        .buffers()
        .next()
        .ok_or_else(|| structure("the glb document must contain exactly one buffer"))?;
    if !matches!(buffer.source(), gltf::buffer::Source::Bin) {
        return Err(structure(
            "the glb buffer must be embedded binary data without a uri",
        ));
    }
    if buffer.length() > bin.len() {
        return Err(structure("the glb buffer length exceeds the binary chunk"));
    }
    if gltf.extensions_required().next().is_some() {
        return Err(structure(
            "the glb document requires unsupported extensions",
        ));
    }
    for node in gltf.nodes() {
        if matches!(node.transform(), gltf::scene::Transform::Matrix { .. }) {
            return Err(structure("matrix node transforms are not supported"));
        }
    }
    let scene = gltf
        .scenes()
        .next()
        .ok_or_else(|| structure("the glb document has no scene"))?;
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> =
        scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    stack.reverse();
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    let mut total_vertices: usize = 0;
    let mut total_polygons: usize = 0;
    let mut parts: Vec<(String, ClothingMesh)> = Vec::new();
    while let Some((node, parent_matrix)) = stack.pop() {
        if !visited.insert(node.index()) {
            return Err(structure("the glb scene graph contains a cycle"));
        }
        if node.skin().is_some() {
            return Err(structure(
                "skinned nodes are not supported in clothing glb input",
            ));
        }
        if let Some(mesh) = node.mesh() {
            let part_name = node
                .name()
                .filter(|name| !name.is_empty())
                .or_else(|| mesh.name().filter(|name| !name.is_empty()))
                .ok_or_else(|| structure("a clothing part node or mesh has no name"))?
                .to_string();
            if !seen_names.insert(part_name.clone()) {
                return Err(structure(format!(
                    "duplicate clothing part name {part_name}"
                )));
            }
            let (translation, rotation, scale) = node.transform().decomposed();
            let matrix = parent_matrix
                * Mat4::from_scale_rotation_translation(
                    Vec3::from(scale),
                    Quat::from_xyzw(rotation[0], rotation[1], rotation[2], rotation[3]),
                    Vec3::from(translation),
                );
            let mut positions: Vec<Vec3> = Vec::new();
            let mut uvs: Vec<Vec2> = Vec::new();
            let mut polygons: Vec<Polygon> = Vec::new();
            for primitive in mesh.primitives() {
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    return Err(structure(
                        "only triangle primitives are supported in clothing glb input",
                    ));
                }
                if primitive.morph_targets().count() > 0 {
                    return Err(structure(
                        "morph targets are not supported in clothing glb input",
                    ));
                }
                let position_accessor = primitive
                    .get(&gltf::Semantic::Positions)
                    .ok_or_else(|| structure("a clothing primitive has no positions"))?;
                let position_count = position_accessor.count();
                total_vertices = total_vertices
                    .checked_add(position_count)
                    .ok_or_else(|| limit("the glb document exceeds the vertex limit"))?;
                if total_vertices > limits.max_vertices {
                    return Err(limit("the glb document exceeds the vertex limit"));
                }
                if let Some(uv_accessor) = primitive.get(&gltf::Semantic::TexCoords(0))
                    && uv_accessor.count() != position_count
                {
                    return Err(structure(
                        "texture coordinate count differs from position count",
                    ));
                }
                if let Some(index_accessor) = primitive.indices() {
                    let index_count = index_accessor.count();
                    if !index_count.is_multiple_of(3) {
                        return Err(structure(
                            "a clothing primitive index count is not a multiple of three",
                        ));
                    }
                    total_polygons = total_polygons
                        .checked_add(index_count / 3)
                        .ok_or_else(|| limit("the glb document exceeds the polygon limit"))?;
                    if total_polygons > limits.max_polygons {
                        return Err(limit("the glb document exceeds the polygon limit"));
                    }
                }
                let reader =
                    primitive.reader(|buffer| if buffer.index() == 0 { Some(bin) } else { None });
                let base = positions.len();
                let base_u32 = u32::try_from(base)
                    .map_err(|_| limit("the glb document exceeds the vertex limit"))?;
                let raw_positions: Vec<Vec3> = reader
                    .read_positions()
                    .ok_or_else(|| structure("a clothing primitive has no readable positions"))?
                    .map(Vec3::from)
                    .collect();
                if raw_positions.len() != position_count {
                    return Err(structure(
                        "a clothing primitive position count differs from its accessor count",
                    ));
                }
                for raw in raw_positions {
                    let transformed = matrix.transform_point3(raw);
                    if !transformed.is_finite() {
                        return Err(structure("a transformed clothing position is not finite"));
                    }
                    positions.push(transformed);
                }
                match reader.read_tex_coords(0) {
                    Some(tex_coords) => {
                        let part_uvs: Vec<Vec2> = tex_coords.into_f32().map(Vec2::from).collect();
                        if part_uvs.len() != position_count {
                            return Err(structure(
                                "texture coordinate count differs from position count",
                            ));
                        }
                        uvs.extend(part_uvs);
                    }
                    None => uvs.extend((0..position_count).map(|_| Vec2::ZERO)),
                }
                let indices: Vec<u32> = reader
                    .read_indices()
                    .ok_or_else(|| structure("a clothing primitive has no readable indices"))?
                    .into_u32()
                    .collect();
                if !indices.len().is_multiple_of(3) {
                    return Err(structure(
                        "a clothing primitive index count is not a multiple of three",
                    ));
                }
                for triangle in indices.as_chunks::<3>().0 {
                    let mut corners = Vec::with_capacity(3);
                    for &index in triangle {
                        if index as usize >= position_count {
                            return Err(structure(
                                "a clothing primitive index is outside its position list",
                            ));
                        }
                        let vertex = base_u32
                            .checked_add(index)
                            .ok_or_else(|| limit("the glb document exceeds the vertex limit"))?;
                        corners.push(Corner {
                            logical_vertex: vertex,
                            uv: vertex,
                        });
                    }
                    polygons.push(Polygon {
                        corners,
                        group: part_name.clone(),
                    });
                }
            }
            let vertex_count = u32::try_from(positions.len())
                .map_err(|_| limit("the glb document exceeds the vertex limit"))?;
            let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            groups.insert(part_name.clone(), (0..vertex_count).collect());
            parts.push((
                part_name,
                ClothingMesh {
                    positions,
                    uvs,
                    polygons,
                    groups,
                    cloth: None,
                    subdivision: 0,
                },
            ));
        }
        let (translation, rotation, scale) = node.transform().decomposed();
        let matrix = parent_matrix
            * Mat4::from_scale_rotation_translation(
                Vec3::from(scale),
                Quat::from_xyzw(rotation[0], rotation[1], rotation[2], rotation[3]),
                Vec3::from(translation),
            );
        let mut children: Vec<_> = node.children().collect();
        while let Some(child) = children.pop() {
            stack.push((child, matrix));
        }
    }
    Ok(parts)
}

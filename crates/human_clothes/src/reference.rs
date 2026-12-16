//! Reference-body GLB export for clothing fitting.
//!
//! The writer emits the rest-pose body and its helper groups as separate named
//! meshes in meter space, so an authoring tool can build clothing against a
//! stable reference that keeps the logical vertex identity of every group.

use human_core::geometry::BaseModel;
use human_core::{ErrorCode, HumanError, HumanResult, Vec2, Vec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// The reference groups in export order.
const REFERENCE_GROUPS: [&str; 4] = ["body", "helper-tights", "helper-skirt", "helper-hair"];

fn structure(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanStructure, "/reference", message)
}

fn limit(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanResourceLimit, "/reference", message)
}

/// A minimal hand-rolled GLB buffer builder with eight-byte view alignment.
#[derive(Default)]
struct Builder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(8) {
            self.bin.push(0);
        }
        let mut view = json!({
            "buffer": 0,
            "byteOffset": self.bin.len(),
            "byteLength": bytes.len(),
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.bin.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(&mut self, view: usize, component: u32, count: usize, kind: &str) -> usize {
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.accessors.len() - 1
    }

    fn floats(
        &mut self,
        values: impl IntoIterator<Item = f32>,
        width: usize,
        kind: &str,
        target: Option<u32>,
        bounds: bool,
    ) -> usize {
        let values: Vec<f32> = values.into_iter().collect();
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, target);
        let index = self.accessor(view, FLOAT, values.len() / width, kind);
        if bounds && !values.is_empty() {
            let mut min = vec![f32::INFINITY; width];
            let mut max = vec![f32::NEG_INFINITY; width];
            for row in values.chunks_exact(width) {
                for (axis, value) in row.iter().enumerate() {
                    min[axis] = min[axis].min(*value);
                    max[axis] = max[axis].max(*value);
                }
            }
            self.accessors[index]["min"] = json!(min);
            self.accessors[index]["max"] = json!(max);
        }
        index
    }

    fn u32_indices(&mut self, values: &[u32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
        self.accessor(view, UNSIGNED_INT, values.len(), "SCALAR")
    }
}

/// Returns whether the sorted identifiers increase by exactly one at every step.
fn contiguous(ids: &[u32]) -> bool {
    ids.windows(2)
        .all(|pair| pair[0].checked_add(1) == Some(pair[1]))
}

/// Looks up the export-local index of a logical vertex or reports the corner as foreign.
fn corner_local(map: &BTreeMap<u32, u32>, vertex: u32) -> HumanResult<usize> {
    map.get(&vertex)
        .map(|index| *index as usize)
        .ok_or_else(|| structure("a reference polygon corner is outside its group"))
}

/// Exports the rest-pose reference body as one binary glTF file.
///
/// The groups `body`, `helper-tights`, `helper-skirt`, and `helper-hair` become
/// separate named meshes and nodes in that order whenever they exist in the
/// model, and the `body` group must exist. Vertices keep ascending logical
/// order with unchanged meter positions, smooth normals summed from the fan
/// triangles of the group, and the uv of the first polygon corner that
/// references each vertex. Every mesh carries a `group` extra and additionally
/// `logical_start` and `logical_count` when its identifiers are contiguous,
/// and the output contains no skin, animation, or camera data.
pub fn reference_glb(model: &BaseModel) -> HumanResult<Vec<u8>> {
    if model.logical_positions.iter().any(|v| !v.is_finite()) {
        return Err(structure("reference positions must be finite"));
    }
    if !model.groups.contains_key("body") {
        return Err(structure("the reference model has no body group"));
    }
    let names: Vec<&str> = REFERENCE_GROUPS
        .into_iter()
        .filter(|name| model.groups.contains_key(*name))
        .collect();
    let mut builder = Builder::default();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    for name in &names {
        let mut ids = model.groups[*name].clone();
        ids.sort_unstable();
        ids.dedup();
        let local: BTreeMap<u32, u32> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index as u32))
            .collect();
        let mut positions: Vec<Vec3> = Vec::with_capacity(ids.len());
        for id in &ids {
            let position = model
                .logical_positions
                .get(*id as usize)
                .copied()
                .ok_or_else(|| {
                    structure("a reference group vertex is outside the position list")
                })?;
            positions.push(position);
        }
        let group_polygons: Vec<_> = model
            .polygons
            .iter()
            .filter(|polygon| polygon.group == *name)
            .collect();
        let mut accumulated = vec![Vec3::ZERO; ids.len()];
        let mut indices: Vec<u32> = Vec::new();
        for polygon in &group_polygons {
            if polygon.corners.len() < 3 {
                return Err(structure(
                    "a reference polygon has fewer than three corners",
                ));
            }
            let first = polygon.corners[0];
            let first_local = corner_local(&local, first.logical_vertex)?;
            let first_position = positions[first_local];
            for step in 1..polygon.corners.len() - 1 {
                let second = polygon.corners[step];
                let third = polygon.corners[step + 1];
                let second_local = corner_local(&local, second.logical_vertex)?;
                let third_local = corner_local(&local, third.logical_vertex)?;
                let cross = (positions[second_local] - first_position)
                    .cross(positions[third_local] - first_position);
                accumulated[first_local] += cross;
                accumulated[second_local] += cross;
                accumulated[third_local] += cross;
                indices.extend([first_local as u32, second_local as u32, third_local as u32]);
            }
        }
        let mut normals: Vec<Vec3> = Vec::with_capacity(ids.len());
        for sum in &accumulated {
            let length = sum.length();
            if length == 0.0 || !length.is_finite() {
                return Err(structure("a reference vertex has a zero smooth normal"));
            }
            normals.push(*sum / length);
        }
        let mut first_uv: BTreeMap<u32, Vec2> = BTreeMap::new();
        for polygon in &group_polygons {
            for corner in &polygon.corners {
                if local.contains_key(&corner.logical_vertex)
                    && !first_uv.contains_key(&corner.logical_vertex)
                {
                    let uv = model.uvs.get(corner.uv as usize).copied().ok_or_else(|| {
                        structure("a reference polygon corner is outside the uv list")
                    })?;
                    first_uv.insert(corner.logical_vertex, uv);
                }
            }
        }
        let uvs: Vec<Vec2> = ids
            .iter()
            .map(|id| first_uv.get(id).copied().unwrap_or(Vec2::ZERO))
            .collect();
        let position_accessor = builder.floats(
            positions.iter().flat_map(|v| v.to_array()),
            3,
            "VEC3",
            Some(ARRAY_BUFFER),
            true,
        );
        let normal_accessor = builder.floats(
            normals.iter().flat_map(|v| v.to_array()),
            3,
            "VEC3",
            Some(ARRAY_BUFFER),
            false,
        );
        let uv_accessor = builder.floats(
            uvs.iter().flat_map(|v| v.to_array()),
            2,
            "VEC2",
            Some(ARRAY_BUFFER),
            false,
        );
        let index_accessor = builder.u32_indices(&indices);
        let mut extras = json!({ "group": *name });
        if !ids.is_empty() && contiguous(&ids) {
            extras["logical_start"] = json!(ids[0]);
            extras["logical_count"] = json!(ids.len() as u32);
        }
        meshes.push(json!({
            "name": *name,
            "extras": extras,
            "primitives": [{
                "attributes": {
                    "POSITION": position_accessor,
                    "NORMAL": normal_accessor,
                    "TEXCOORD_0": uv_accessor,
                },
                "indices": index_accessor,
                "material": 0,
                "mode": 4,
            }],
        }));
        nodes.push(json!({ "name": *name, "mesh": meshes.len() - 1 }));
    }
    while !builder.bin.len().is_multiple_of(8) {
        builder.bin.push(0);
    }
    let root = json!({
        "asset": {
            "version": "2.0",
            "generator": "human_clothes",
        },
        "scene": 0,
        "scenes": [{ "name": "reference", "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": [{
            "name": "reference",
            "pbrMetallicRoughness": {
                "baseColorFactor": [1, 1, 1, 1],
                "metallicFactor": 0,
                "roughnessFactor": 1,
            },
        }],
        "accessors": builder.accessors,
        "bufferViews": builder.views,
        "buffers": [{ "byteLength": builder.bin.len() }],
    });
    let mut text = serde_json::to_vec(&root)
        .map_err(|_| structure("the reference glb json cannot be serialized"))?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let length = |n: usize| {
        u32::try_from(n).map_err(|_| limit("the reference glb exceeds the binary size limit"))
    };
    let total = 12 + 8 + text.len() + 8 + builder.bin.len();
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(b"glTF");
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&length(total)?.to_le_bytes());
    bytes.extend_from_slice(&length(text.len())?.to_le_bytes());
    bytes.extend_from_slice(b"JSON");
    bytes.extend_from_slice(&text);
    bytes.extend_from_slice(&length(builder.bin.len())?.to_le_bytes());
    bytes.extend_from_slice(b"BIN\0");
    bytes.extend_from_slice(&builder.bin);
    Ok(bytes)
}

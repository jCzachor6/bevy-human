use crate::{
    AssetError, AssetResult, PackageLimits,
    data::{GeometryMetadata, ImportedModel, RenderTopology},
};
use human_core::{
    AssetId, ContentDigest, Vec2, Vec3,
    geometry::{BaseModel, Corner, Polygon},
};
use std::collections::BTreeMap;

pub fn parse_obj(
    bytes: &[u8],
    id: AssetId,
    scale: f32,
    limits: &PackageLimits,
) -> AssetResult<ImportedModel> {
    let text = std::str::from_utf8(bytes).map_err(|e| AssetError::data("OBJ UTF-8", e))?;
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut polygons = Vec::new();
    let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut group = "default".to_string();
    let mut smoothing = "native-smooth".to_string();
    let mut material = "default".to_string();
    let mut smoothings = Vec::new();
    let mut materials = Vec::new();
    if !scale.is_finite() || scale <= 0.0 {
        return Err(AssetError::data("OBJ units", "invalid unit factor"));
    }
    for (line_index, line) in text.lines().enumerate() {
        let mut tokens = line.split('#').next().unwrap_or("").split_whitespace();
        let Some(kind) = tokens.next() else {
            continue;
        };
        let values: Vec<_> = tokens.collect();
        let fail = || {
            AssetError::data(
                format!("OBJ line {}", line_index + 1),
                format!("unsupported or invalid {kind} record"),
            )
        };
        let number = |s: &str| -> AssetResult<f32> {
            let v = s.parse::<f32>().map_err(|_| fail())?;
            if !v.is_finite() {
                return Err(fail());
            }
            Ok(v)
        };
        match kind {
            "v" => {
                if values.len() != 3 {
                    return Err(fail());
                }
                positions.push(
                    Vec3::new(number(values[0])?, number(values[1])?, number(values[2])?) * scale,
                );
            }
            "vt" => {
                if values.len() < 2 || values.len() > 3 {
                    return Err(fail());
                }
                uvs.push(Vec2::new(number(values[0])?, 1.0 - number(values[1])?));
            }
            "vn" => {
                if values.len() != 3 {
                    return Err(fail());
                }
                for value in values {
                    number(value)?;
                }
            }
            "g" => {
                if values.len() != 1 {
                    return Err(fail());
                }
                group = values[0].into();
            }
            "s" => {
                if values.len() != 1 {
                    return Err(fail());
                }
                smoothing = values[0].into();
            }
            "usemtl" => {
                if values.len() != 1 {
                    return Err(fail());
                }
                material = values[0].into();
            }
            "o" | "mtllib" => {}
            "f" => {
                if !(3..=4).contains(&values.len()) {
                    return Err(fail());
                }
                let index = |s: &str, len: usize| -> AssetResult<u32> {
                    let value = s.parse::<i64>().map_err(|_| fail())?;
                    let index = if value > 0 {
                        value - 1
                    } else if value < 0 {
                        len as i64 + value
                    } else {
                        return Err(fail());
                    };
                    if index < 0 || index >= len as i64 {
                        return Err(fail());
                    }
                    Ok(index as u32)
                };
                let mut corners = Vec::new();
                for value in values {
                    let parts: Vec<_> = value.split('/').collect();
                    if parts.len() < 2 || parts.len() > 3 || parts[1].is_empty() {
                        return Err(fail());
                    }
                    let corner = Corner {
                        logical_vertex: index(parts[0], positions.len())?,
                        uv: index(parts[1], uvs.len())?,
                    };
                    groups
                        .entry(group.clone())
                        .or_default()
                        .push(corner.logical_vertex);
                    corners.push(corner);
                }
                polygons.push(Polygon {
                    corners,
                    group: group.clone(),
                });
                smoothings.push(smoothing.clone());
                materials.push(material.clone());
            }
            _ => return Err(fail()),
        }
        if positions.len() > limits.vertices
            || uvs.len() > limits.vertices * 4
            || polygons.len() > limits.polygons
        {
            return Err(AssetError::limit(format!("OBJ line {}", line_index + 1)));
        }
    }
    for indices in groups.values_mut() {
        indices.sort_unstable();
        indices.dedup();
    }
    let visible_groups = if groups.contains_key("body") {
        vec!["body".into()]
    } else {
        groups.keys().cloned().collect()
    };
    let mut visible_body_vertices: Vec<_> = visible_groups
        .iter()
        .flat_map(|g| groups[g].iter().copied())
        .collect();
    visible_body_vertices.sort_unstable();
    visible_body_vertices.dedup();
    let base = BaseModel {
        id,
        digest: ContentDigest::of(bytes),
        logical_positions: positions,
        uvs,
        polygons,
        groups,
        visible_body_vertices,
    };
    base.validate()?;
    let mut model = ImportedModel {
        base,
        metadata: GeometryMetadata {
            normal_policy: crate::data::NormalPolicy::ObjGroups,
            source_units_to_meters: scale,
            uv_v_flipped: true,
            visible_groups,
            geometry_ranges: BTreeMap::new(),
            joint_ranges: BTreeMap::new(),
            smoothing: smoothings,
            materials,
            removed_source_vertices: Vec::new(),
        },
        render: RenderTopology::default(),
    };
    model.render = crate::geometry::build_topology(&model)?;
    Ok(model)
}

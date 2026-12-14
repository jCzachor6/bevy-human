use super::*;
use crate::{
    AssetError, AssetResult, PackageLimits,
    data::{GeometryMetadata, ImportedModel, RenderTopology},
};
use human_core::{
    AssetId, ContentDigest, Vec2, Vec3,
    geometry::{BaseModel, Corner, Polygon},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
struct Metadata {
    id: AssetId,
    digest: ContentDigest,
    metadata: GeometryMetadata,
    polygon_groups: Vec<String>,
    groups: BTreeMap<String, Vec<u32>>,
}

/// Writes the base model. The render topology, the adjacency, and the normals come from
/// the model, so the decoder makes them again and the file does not hold them.
pub fn encode_model(model: &ImportedModel) -> AssetResult<Vec<u8>> {
    let mut offsets = vec![0];
    let mut corners = Vec::new();
    for polygon in &model.base.polygons {
        for corner in &polygon.corners {
            corners.push(corner.logical_vertex);
            corners.push(corner.uv);
        }
        offsets.push((corners.len() / 2) as u32);
    }
    encode(vec![
        json_section(
            *b"META",
            &Metadata {
                id: model.base.id.clone(),
                digest: model.base.digest,
                metadata: model.metadata.clone(),
                polygon_groups: model
                    .base
                    .polygons
                    .iter()
                    .map(|p| p.group.clone())
                    .collect(),
                groups: model.base.groups.clone(),
            },
        )?,
        floats_section(
            *b"POSI",
            VEC3,
            model
                .base
                .logical_positions
                .iter()
                .flat_map(|p| p.to_array()),
        ),
        floats_section(
            *b"TEXC",
            VEC2,
            model.base.uvs.iter().flat_map(|p| p.to_array()),
        ),
        u32_section(*b"FACE", &offsets),
        u32_section(*b"CORN", &corners),
        u32_section(*b"VIDX", &model.base.visible_body_vertices),
    ])
}

pub fn decode_model(bytes: &[u8], limits: &PackageLimits) -> AssetResult<ImportedModel> {
    let bytes = unpack(bytes, limits)?;
    let container = Container::decode(
        &bytes,
        &[
            *b"META", *b"POSI", *b"TEXC", *b"FACE", *b"CORN", *b"VIDX", *b"RMAP", *b"RUVS",
            *b"TRIS", *b"TPOL", *b"ADJO", *b"ADJI", *b"NORM",
        ],
        limits,
    )?;
    let meta: Metadata = json_from(&container, *b"META", limits)?;
    let positions = read_f32(container.get(*b"POSI", VEC3)?, limits.vertices * 3)?
        .as_chunks::<3>()
        .0
        .iter()
        .map(|v| Vec3::from_array(*v))
        .collect::<Vec<_>>();
    let uvs = read_f32(container.get(*b"TEXC", VEC2)?, limits.vertices * 8)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| Vec2::from_array(*v))
        .collect::<Vec<_>>();
    let offsets = read_u32(container.get(*b"FACE", U32)?, limits.polygons + 1)?;
    let corners = read_u32(container.get(*b"CORN", U32)?, limits.polygons * 8)?;
    if offsets.first() != Some(&0)
        || offsets.last().copied().map(|n| n as usize * 2) != Some(corners.len())
        || offsets.len() != meta.polygon_groups.len() + 1
    {
        return Err(AssetError::data("faces", "invalid corner offsets"));
    }
    let mut polygons = Vec::new();
    for (index, range) in offsets.windows(2).enumerate() {
        let (start, end) = (range[0] as usize, range[1] as usize);
        if end < start || !(3..=4).contains(&(end - start)) || end * 2 > corners.len() {
            return Err(AssetError::data("faces", "unsupported corner range"));
        }
        let face = corners[start * 2..end * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| Corner {
                logical_vertex: p[0],
                uv: p[1],
            })
            .collect();
        polygons.push(Polygon {
            corners: face,
            group: meta.polygon_groups[index].clone(),
        });
    }
    let visible_body_vertices = read_u32(container.get(*b"VIDX", U32)?, limits.vertices)?;
    let mut model = ImportedModel {
        base: BaseModel {
            id: meta.id,
            digest: meta.digest,
            logical_positions: positions,
            uvs,
            polygons,
            groups: meta.groups,
            visible_body_vertices,
        },
        metadata: meta.metadata,
        render: RenderTopology::default(),
    };
    model.base.validate()?;
    if model.metadata.source_units_to_meters <= 0.0
        || !model.metadata.source_units_to_meters.is_finite()
        || model.base.visible_body_vertices.is_empty()
    {
        return Err(AssetError::data(
            "metadata",
            "invalid units or empty visible body",
        ));
    }
    for range in model.metadata.geometry_ranges.values() {
        if range[0] > range[1] || range[1] as usize >= model.base.logical_positions.len() {
            return Err(AssetError::data("geometry ranges", "invalid vertex range"));
        }
    }
    for range in model.metadata.joint_ranges.values() {
        if range.start > range.end
            || range.end as usize >= model.base.logical_positions.len()
            || !range.display_radius_meters.is_finite()
            || range.display_radius_meters <= 0.0
        {
            return Err(AssetError::data(
                "joint ranges",
                "invalid joint helper range",
            ));
        }
    }
    // The render topology comes from trusted rules. Files of package format 1 also hold
    // it: then every redundant mapping and index array must be the same.
    let expected = crate::geometry::build_topology(&model)?;
    if let Some(rmap) = container.optional(*b"RMAP", U32)? {
        let render_to_logical = read_u32(rmap, limits.polygons * 4)?;
        let render_uvs = read_u32(container.get(*b"RUVS", U32)?, limits.polygons * 4)?;
        let indices = read_u32(container.get(*b"TRIS", U32)?, limits.polygons * 6)?;
        let triangle_polygons = read_u32(container.get(*b"TPOL", U32)?, limits.polygons * 2)?;
        let normals = read_f32(container.get(*b"NORM", VEC3)?, limits.polygons * 12)?
            .as_chunks::<3>()
            .0
            .iter()
            .map(|v| Vec3::from_array(*v))
            .collect::<Vec<_>>();
        let adjacency_offsets = read_u32(container.get(*b"ADJO", U32)?, limits.vertices + 1)?;
        let adjacency = read_u32(container.get(*b"ADJI", U32)?, limits.polygons * 4)?;
        let mut expected_offsets = vec![0];
        let mut expected_adjacency: Vec<u32> = Vec::new();
        for entries in &expected.logical_to_render {
            expected_adjacency.extend(entries);
            expected_offsets.push(expected_adjacency.len() as u32);
        }
        if render_to_logical != expected.render_to_logical
            || render_uvs != expected.render_uvs
            || indices != expected.indices
            || triangle_polygons != expected.triangle_polygons
            || adjacency_offsets != expected_offsets
            || adjacency != expected_adjacency
            || normals.len() != expected.normals.len()
            || normals
                .iter()
                .zip(&expected.normals)
                .any(|(a, b)| a.distance(*b) > 1e-5)
        {
            return Err(AssetError::data(
                "render topology",
                "inconsistent render mapping, adjacency, triangles, or normals",
            ));
        }
    } else if [*b"RUVS", *b"TRIS", *b"TPOL", *b"NORM", *b"ADJO", *b"ADJI"]
        .into_iter()
        .any(|tag| container.contains(tag))
    {
        return Err(AssetError::data(
            "render topology",
            "render topology sections without RMAP",
        ));
    }
    model.render = expected;
    Ok(model)
}

use super::*;
use crate::{AssetError, AssetResult, PackageLimits, data::*};
use human_core::{
    AssetId, ContentDigest, Vec3,
    attachment::{Cloth, Fabric},
    refine::MAX_SUBDIVISION,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
struct Metadata {
    id: AssetId,
    source_uuid: String,
    base_digest: ContentDigest,
    scale: [Option<ScaleReference>; 3],
    z_depth: i32,
    material: AssetId,
    affine_sum_tolerance: f32,
    /// The fabric of a moving garment. The section `FREE` has its free weights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fabric: Option<Fabric>,
    #[serde(default, skip_serializing_if = "is_zero")]
    subdivision: u8,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

pub fn encode_attachment(data: &ImportedAttachment) -> AssetResult<Vec<u8>> {
    let mesh = model::encode_model(&data.mesh)?;
    let mut sections = vec![
        json_section(
            *b"META",
            &Metadata {
                id: data.id.clone(),
                source_uuid: data.source_uuid.clone(),
                base_digest: data.base_digest,
                scale: data.scale.clone(),
                z_depth: data.z_depth,
                material: data.material.clone(),
                affine_sum_tolerance: data.affine_sum_tolerance,
                fabric: data.cloth.as_ref().map(|cloth| cloth.fabric),
                subdivision: data.subdivision,
            },
        )?,
        Section {
            tag: *b"GEOM",
            format: BYTES,
            count: mesh.len() as u64,
            bytes: mesh,
            required: true,
        },
        u32_section(
            *b"VREF",
            &data
                .references
                .iter()
                .flat_map(|r| r.vertices)
                .collect::<Vec<_>>(),
        ),
        floats_section(
            *b"WGHT",
            VEC3,
            data.references.iter().flat_map(|r| r.weights),
        ),
        floats_section(
            *b"OFFS",
            VEC3,
            data.references.iter().flat_map(|r| r.offset.to_array()),
        ),
        u32_section(*b"DELV", &data.delete_vertices),
    ];
    if let Some(cloth) = &data.cloth {
        sections.push(floats_section(*b"FREE", F32, cloth.free.iter().copied()));
    }
    encode(sections)
}
pub fn decode_attachment(
    bytes: &[u8],
    digest: ContentDigest,
    body_vertices: usize,
    limits: &PackageLimits,
) -> AssetResult<ImportedAttachment> {
    let bytes = unpack(bytes, limits)?;
    let c = Container::decode(
        &bytes,
        &[
            *b"META", *b"GEOM", *b"VREF", *b"WGHT", *b"OFFS", *b"DELV", *b"FREE",
        ],
        limits,
    )?;
    let m: Metadata = json_from(&c, *b"META", limits)?;
    let mesh = model::decode_model(c.get(*b"GEOM", BYTES)?.bytes, limits)?;
    let refs = read_u32(c.get(*b"VREF", U32)?, limits.vertices * 3)?;
    let weights = read_f32(c.get(*b"WGHT", VEC3)?, limits.vertices * 3)?;
    let offsets = read_f32(c.get(*b"OFFS", VEC3)?, limits.vertices * 3)?;
    if m.base_digest != digest
        || refs.len() != mesh.base.logical_positions.len() * 3
        || weights.len() != refs.len()
        || offsets.len() != refs.len()
    {
        return Err(AssetError::data(
            "attachment",
            "wrong base or fitting array sizes",
        ));
    }
    let references = refs
        .as_chunks::<3>()
        .0
        .iter()
        .zip(weights.as_chunks::<3>().0.iter())
        .zip(offsets.as_chunks::<3>().0.iter())
        .map(|((v, w), o)| FitReference {
            vertices: *v,
            weights: *w,
            offset: Vec3::from_slice(o),
        })
        .collect();
    let cloth = match (m.fabric, c.optional(*b"FREE", F32)?) {
        (Some(fabric), Some(free)) => Some(Cloth {
            free: read_f32(free, limits.vertices)?,
            fabric,
        }),
        (None, None) => None,
        _ => {
            return Err(AssetError::data(
                "attachment",
                "a moving garment needs a fabric and free weights",
            ));
        }
    };
    let result = ImportedAttachment {
        id: m.id,
        source_uuid: m.source_uuid,
        base_digest: m.base_digest,
        mesh,
        references,
        scale: m.scale,
        delete_vertices: read_u32(c.get(*b"DELV", U32)?, limits.vertices)?,
        z_depth: m.z_depth,
        material: m.material,
        affine_sum_tolerance: m.affine_sum_tolerance,
        cloth,
        subdivision: m.subdivision,
    };
    validate_attachment(&result, body_vertices)?;
    Ok(result)
}
pub fn validate_attachment(data: &ImportedAttachment, body_vertices: usize) -> AssetResult<()> {
    if data.references.len() != data.mesh.base.logical_positions.len()
        || !data.affine_sum_tolerance.is_finite()
        || !(1e-6..=1e-3).contains(&data.affine_sum_tolerance)
    {
        return Err(AssetError::data(
            &data.id,
            "invalid fitting profile or count",
        ));
    }
    for reference in &data.references {
        if reference
            .vertices
            .iter()
            .any(|v| *v as usize >= body_vertices)
            || reference.weights.iter().any(|v| !v.is_finite())
            || (reference.weights.iter().sum::<f32>() - 1.0).abs() > data.affine_sum_tolerance
            || !reference.offset.is_finite()
        {
            return Err(AssetError::data(
                &data.id,
                "invalid affine reference (negative finite weights are permitted)",
            ));
        }
    }
    for scale in data.scale.iter().flatten() {
        if scale.vertices.iter().any(|v| *v as usize >= body_vertices)
            || !scale.source_distance_meters.is_finite()
            || scale.source_distance_meters <= 1e-8
        {
            return Err(AssetError::data(&data.id, "invalid scale denominator"));
        }
    }
    if data
        .delete_vertices
        .iter()
        .any(|v| *v as usize >= body_vertices)
        || data.delete_vertices.iter().collect::<BTreeSet<_>>().len() != data.delete_vertices.len()
    {
        return Err(AssetError::data(&data.id, "invalid delete mask"));
    }
    if let Some(cloth) = &data.cloth
        && let Err(error) = cloth.validate(data.references.len())
    {
        return Err(AssetError::data(&data.id, error.message));
    }
    if data.subdivision > MAX_SUBDIVISION {
        return Err(AssetError::data(
            &data.id,
            "a garment is refined 0, 1 or 2 times",
        ));
    }
    Ok(())
}

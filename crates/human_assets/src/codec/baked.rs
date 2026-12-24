//! Built human artifact. Its version is separate from recipes and package formats.
use super::*;
use crate::{AssetError, AssetResult, PackageLimits};
use human_core::{
    AssetId, ContentDigest, Mat4, Quat, Vec2, Vec3,
    export::{ExportHuman, ExportIdentity, ExportMesh, ExportRig},
    geometry::Bounds,
    rig::{Influence, LocalTransform},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Serialization version of a baked human file.
pub const BAKED_ARTIFACT_VERSION: u32 = 1;
const WEIGHT_SUM_TOLERANCE: f32 = 1e-4;
mod prebuilt;
use prebuilt::GameData;
pub use prebuilt::{
    PREBUILT_VERSION, PrebuiltDependencies, PrebuiltHair, decode_prebuilt, encode_prebuilt,
    prebuilt_dependencies,
};
const TAGS: [[u8; 4]; 15] = [
    *b"META", *b"POSI", *b"NORM", *b"TEXC", *b"TRIS", *b"WOFF", *b"WIDX", *b"WGHT", *b"IBND",
    *b"JLOC", *b"GAME", *b"LOGI", *b"HAIU", *b"HAIF", *b"HASH",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshEntry {
    name: String,
    asset: Option<AssetId>,
    material: AssetId,
    vertices: u32,
    indices: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RigEntry {
    asset: AssetId,
    signature: ContentDigest,
    names: Vec<String>,
    parents: Vec<Option<u32>>,
    canonical_joints: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    artifact: String,
    artifact_version: u32,
    identity: ExportIdentity,
    meshes: Vec<MeshEntry>,
    rig: Option<RigEntry>,
    bounds: Bounds,
}

fn invalid(message: &str) -> AssetError {
    AssetError::data("baked human", message)
}

fn transform_floats(values: &[LocalTransform]) -> impl Iterator<Item = f32> + '_ {
    values.iter().flat_map(|local| {
        local
            .translation
            .to_array()
            .into_iter()
            .chain(local.rotation.to_array())
            .chain(local.scale.to_array())
    })
}

pub fn encode_baked(human: &ExportHuman) -> AssetResult<Vec<u8>> {
    encode_native(human, None)
}

fn encode_native(human: &ExportHuman, game: Option<&GameData>) -> AssetResult<Vec<u8>> {
    let mut offsets = vec![0u32];
    let mut bones = Vec::new();
    let mut weights = Vec::new();
    for influences in human
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.weights)
        .chain(game.into_iter().flat_map(|data| &data.weights))
    {
        for influence in influences {
            bones.push(influence.bone);
            weights.push(influence.weight);
        }
        offsets.push(u32::try_from(bones.len()).map_err(|_| AssetError::limit("weights"))?);
    }
    let count = |n: usize| u32::try_from(n).map_err(|_| AssetError::limit("baked mesh"));
    let metadata = Metadata {
        artifact: "bevy-human-baked".into(),
        artifact_version: if game.is_some() {
            PREBUILT_VERSION
        } else {
            BAKED_ARTIFACT_VERSION
        },
        identity: human.identity.clone(),
        meshes: human
            .meshes
            .iter()
            .map(|mesh| {
                Ok(MeshEntry {
                    name: mesh.name.clone(),
                    asset: mesh.asset.clone(),
                    material: mesh.material.clone(),
                    vertices: count(mesh.positions.len())?,
                    indices: count(mesh.indices.len())?,
                })
            })
            .collect::<AssetResult<_>>()?,
        rig: human.rig.as_ref().map(|rig| RigEntry {
            asset: rig.asset.clone(),
            signature: rig.signature,
            names: rig.names.clone(),
            parents: rig.parents.clone(),
            canonical_joints: rig.canonical_joints,
        }),
        bounds: human.bounds,
    };
    let meshes = || human.meshes.iter();
    let mut sections = vec![
        json_section(*b"META", &metadata)?,
        floats_section(
            *b"POSI",
            VEC3,
            meshes().flat_map(|m| m.positions.iter().flat_map(|v| v.to_array())),
        ),
        floats_section(
            *b"NORM",
            VEC3,
            meshes().flat_map(|m| m.normals.iter().flat_map(|v| v.to_array())),
        ),
        floats_section(
            *b"TEXC",
            VEC2,
            meshes().flat_map(|m| m.uvs.iter().flat_map(|v| v.to_array())),
        ),
        u32_section(
            *b"TRIS",
            &meshes()
                .flat_map(|m| m.indices.iter().copied())
                .collect::<Vec<_>>(),
        ),
    ];
    if let Some(rig) = &human.rig {
        sections.extend([
            u32_section(*b"WOFF", &offsets),
            u32_section(*b"WIDX", &bones),
            floats_section(*b"WGHT", F32, weights),
            floats_section(
                *b"IBND",
                MAT4,
                rig.inverse_binds.iter().flat_map(|m| m.to_cols_array()),
            ),
            // Ten floats for each joint: rest TRS for all joints, then the initial pose TRS.
            floats_section(
                *b"JLOC",
                F32,
                transform_floats(&rig.rest_local).chain(transform_floats(&rig.pose_local)),
            ),
        ]);
    }
    if let Some(data) = game {
        sections.push(json_section(*b"GAME", data)?);
        sections.push(floats_section(
            *b"LOGI",
            VEC3,
            data.positions.iter().flat_map(|p| p.to_array()),
        ));
        // The guides behind the surfaces of the hair and the beard, one after the other.
        if !data.guides.is_empty() {
            let integers = data.guides.iter().flat_map(|g| g.integers.iter().copied());
            sections.push(u32_section(*b"HAIU", &integers.collect::<Vec<_>>()));
            let floats = data.guides.iter().flat_map(|g| g.floats.iter().copied());
            sections.push(floats_section(*b"HAIF", F32, floats));
        }
        sections.push(Section {
            tag: *b"HASH",
            format: BYTES,
            count: 32,
            bytes: vec![0; 32],
            required: true,
        });
    }
    let mut bytes = encode(sections)?;
    if game.is_some() {
        let end = bytes.len() - 32;
        let (payload, hash) = bytes.split_at_mut(end);
        hash.copy_from_slice(&ContentDigest::of(payload).0);
    }
    // Do not write a file that this build cannot read again.
    decode_baked(&bytes, &PackageLimits::default())?;
    Ok(bytes)
}

fn transforms(values: &[f32]) -> AssetResult<Vec<LocalTransform>> {
    values
        .as_chunks::<10>()
        .0
        .iter()
        .map(|v| {
            let local = LocalTransform {
                translation: Vec3::new(v[0], v[1], v[2]),
                rotation: Quat::from_xyzw(v[3], v[4], v[5], v[6]),
                scale: Vec3::new(v[7], v[8], v[9]),
            };
            local
                .is_valid()
                .then_some(local)
                .ok_or_else(|| invalid("invalid joint transform"))
        })
        .collect()
}

/// Decode and check a baked human. Every index and weight is checked before use.
pub fn decode_baked(bytes: &[u8], limits: &PackageLimits) -> AssetResult<ExportHuman> {
    let (mut human, game) = decode_native(bytes, limits)?;
    if game.is_some() {
        human.compact_meshes()?;
    }
    Ok(human)
}

fn decode_native(
    bytes: &[u8],
    limits: &PackageLimits,
) -> AssetResult<(ExportHuman, Option<GameData>)> {
    let c = Container::decode(bytes, &TAGS, limits)?;
    let m: Metadata = json_from(&c, *b"META", limits)?;
    if m.artifact != "bevy-human-baked"
        || !matches!(
            m.artifact_version,
            BAKED_ARTIFACT_VERSION | PREBUILT_VERSION
        )
    {
        return Err(invalid("unsupported baked artifact version"));
    }
    let mut game = if m.artifact_version == PREBUILT_VERSION {
        let hash = c.get(*b"HASH", BYTES)?.bytes;
        if hash.len() != 32
            || !std::ptr::eq(hash, &bytes[bytes.len() - 32..])
            || hash != ContentDigest::of(&bytes[..bytes.len() - 32]).0
        {
            return Err(invalid("prebuilt checksum mismatch"));
        }
        let mut data: GameData = json_from(&c, *b"GAME", limits)?;
        let positions = read_f32(c.get(*b"LOGI", VEC3)?, limits.vertices * 3)?;
        data.positions = positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&v| Vec3::from_array(v))
            .collect();
        if !data.hair.is_empty() {
            // Fewer than one row for each vertex, and a little for each guide.
            let most = limits.vertices * 4;
            let mut integers = &read_u32(c.get(*b"HAIU", U32)?, most)?[..];
            let mut floats = &read_f32(c.get(*b"HAIF", F32)?, most)?[..];
            for hair in &data.hair {
                let [i, f] = hair.guides.map(|n| n as usize);
                let short = || invalid("the hair has too few guides");
                data.guides.push(bevy_human_hair::PackedHair {
                    integers: integers.split_off(..i).ok_or_else(short)?.to_vec(),
                    floats: floats.split_off(..f).ok_or_else(short)?.to_vec(),
                });
            }
            if !integers.is_empty() || !floats.is_empty() {
                return Err(invalid("the hair has too many guides"));
            }
        }
        Some(data)
    } else {
        None
    };
    if m.meshes.is_empty() || m.meshes.len() > limits.files {
        return Err(invalid("invalid mesh count"));
    }
    // Each entry is checked before the sum, so the sum cannot overflow on a 32-bit target.
    if m.meshes
        .iter()
        .any(|e| e.vertices as usize > limits.vertices || e.indices as usize / 3 > limits.polygons)
    {
        return Err(AssetError::limit("baked geometry"));
    }
    let vertices: usize = m.meshes.iter().map(|e| e.vertices as usize).sum();
    let indices: usize = m.meshes.iter().map(|e| e.indices as usize).sum();
    if vertices == 0 || vertices > limits.vertices || indices / 3 > limits.polygons {
        return Err(AssetError::limit("baked geometry"));
    }
    let positions = read_f32(c.get(*b"POSI", VEC3)?, vertices * 3)?;
    let normals = read_f32(c.get(*b"NORM", VEC3)?, vertices * 3)?;
    let uvs = read_f32(c.get(*b"TEXC", VEC2)?, vertices * 2)?;
    let triangles = read_u32(c.get(*b"TRIS", U32)?, indices)?;
    if positions.len() != vertices * 3
        || normals.len() != vertices * 3
        || uvs.len() != vertices * 2
        || triangles.len() != indices
    {
        return Err(invalid("geometry sections do not match the mesh table"));
    }
    let mut rig = None;
    let mut influences = None;
    if let Some(entry) = m.rig {
        let joints = entry.names.len();
        if joints == 0
            || joints > limits.joints
            || entry.parents.len() != joints
            || entry.canonical_joints > joints
            || entry.names.iter().collect::<BTreeSet<_>>().len() != joints
            || entry
                .parents
                .iter()
                .enumerate()
                .any(|(index, parent)| parent.is_some_and(|p| p as usize >= index))
        {
            return Err(invalid("invalid rig hierarchy"));
        }
        let binds = read_f32(c.get(*b"IBND", MAT4)?, joints * 16)?;
        let locals = read_f32(c.get(*b"JLOC", F32)?, joints * 20)?;
        if binds.len() != joints * 16 || locals.len() != joints * 20 {
            return Err(invalid("rig sections do not match the joint count"));
        }
        let locals = transforms(&locals)?;
        let weighted = vertices + game.as_ref().map_or(0, |d| d.positions.len());
        let offsets = read_u32(c.get(*b"WOFF", U32)?, weighted + 1)?;
        let bones = read_u32(c.get(*b"WIDX", U32)?, limits.influences)?;
        let weights = read_f32(c.get(*b"WGHT", F32)?, limits.influences)?;
        if offsets.len() != weighted + 1
            || offsets[0] != 0
            || offsets[weighted] as usize != bones.len()
            || bones.len() != weights.len()
        {
            return Err(invalid("invalid weight offsets"));
        }
        let mut lists = Vec::with_capacity(weighted);
        for pair in offsets.windows(2) {
            let (start, end) = (pair[0] as usize, pair[1] as usize);
            if start >= end || end > bones.len() || end - start > joints {
                return Err(invalid("invalid weight range"));
            }
            let list: Vec<_> = (start..end)
                .map(|i| Influence {
                    bone: bones[i],
                    weight: weights[i],
                })
                .collect();
            let mut seen = BTreeSet::new();
            let sum: f32 = list.iter().map(|i| i.weight).sum();
            if list
                .iter()
                .any(|i| i.bone as usize >= joints || i.weight < 0.0 || !seen.insert(i.bone))
                || (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE
            {
                return Err(invalid("invalid skin influence"));
            }
            lists.push(list);
        }
        influences = Some(lists.into_iter());
        rig = Some(ExportRig {
            asset: entry.asset,
            signature: entry.signature,
            names: entry.names,
            parents: entry.parents,
            rest_local: locals[..joints].to_vec(),
            pose_local: locals[joints..].to_vec(),
            inverse_binds: binds
                .as_chunks::<16>()
                .0
                .iter()
                .map(Mat4::from_cols_array)
                .collect(),
            canonical_joints: entry.canonical_joints,
        });
    }
    // A static human has no rig data. Its identity can still name the rig that posed it.
    if let Some(rig) = &rig
        && m.identity
            .rig
            .as_ref()
            .map(|r| (&r.asset, r.signature, r.joints, r.canonical_joints))
            != Some((
                &rig.asset,
                rig.signature,
                rig.names.len(),
                rig.canonical_joints,
            ))
    {
        return Err(invalid("rig identity differs from the rig data"));
    }
    let (mut vertex, mut index) = (0usize, 0usize);
    let mut meshes = Vec::with_capacity(m.meshes.len());
    for entry in m.meshes {
        let (count, triangle_count) = (entry.vertices as usize, entry.indices as usize);
        let mesh_indices = triangles[index..index + triangle_count].to_vec();
        if !triangle_count.is_multiple_of(3) || mesh_indices.iter().any(|i| *i as usize >= count) {
            return Err(invalid("triangle index is outside its mesh"));
        }
        let range = vertex..vertex + count;
        let vec3 = |values: &[f32]| -> Vec<Vec3> {
            values[range.start * 3..range.end * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|v| Vec3::from_array(*v))
                .collect()
        };
        meshes.push(ExportMesh {
            name: entry.name,
            asset: entry.asset,
            material: entry.material,
            positions: vec3(&positions),
            normals: vec3(&normals),
            uvs: uvs[range.start * 2..range.end * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| Vec2::from_array(*v))
                .collect(),
            indices: mesh_indices,
            weights: influences
                .as_mut()
                .map_or_else(Vec::new, |lists| lists.take(count).collect()),
        });
        vertex += count;
        index += triangle_count;
    }
    if !(m.bounds.min.is_finite()
        && m.bounds.max.is_finite()
        && m.bounds.min.cmple(m.bounds.max).all())
    {
        return Err(invalid("bounds are not finite and ordered"));
    }
    if let (Some(data), Some(weights)) = (&mut game, influences) {
        data.weights = weights.collect();
    }
    Ok((
        ExportHuman {
            identity: m.identity,
            meshes,
            rig,
            bounds: m.bounds,
        },
        game,
    ))
}

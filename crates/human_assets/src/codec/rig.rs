use super::*;
use crate::{AssetError, AssetResult, PackageLimits, data::*};
use human_core::{ContentDigest, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
struct LandmarkMetadata {
    base_digest: ContentDigest,
    joints: BTreeMap<String, Vec<u32>>,
    planes: BTreeMap<String, Vec<String>>,
    bones: Vec<SourceBone>,
}

pub fn encode_landmarks(rig: &LandmarksAndWeights) -> AssetResult<Vec<u8>> {
    let mut offsets = vec![0];
    let mut indices = Vec::new();
    let mut weights = Vec::new();
    for influences in &rig.weights {
        for value in influences {
            indices.push(value.bone);
            weights.push(value.weight);
        }
        offsets.push(indices.len() as u32);
    }
    encode(vec![
        json_section(
            *b"META",
            &LandmarkMetadata {
                base_digest: rig.base_digest,
                joints: rig.joints.clone(),
                planes: rig.planes.clone(),
                bones: rig.bones.clone(),
            },
        )?,
        u32_section(*b"WOFF", &offsets),
        u32_section(*b"WIDX", &indices),
        floats_section(*b"WGHT", F32, weights),
    ])
}
pub fn decode_landmarks(
    bytes: &[u8],
    digest: ContentDigest,
    vertices: usize,
    limits: &PackageLimits,
) -> AssetResult<LandmarksAndWeights> {
    let bytes = unpack(bytes, limits)?;
    let c = Container::decode(&bytes, &[*b"META", *b"WOFF", *b"WIDX", *b"WGHT"], limits)?;
    let m: LandmarkMetadata = json_from(&c, *b"META", limits)?;
    let offsets = read_u32(c.get(*b"WOFF", U32)?, limits.vertices + 1)?;
    let indices = read_u32(c.get(*b"WIDX", U32)?, limits.influences)?;
    let weights = read_f32(c.get(*b"WGHT", F32)?, limits.influences)?;
    if m.base_digest != digest
        || offsets.len() != vertices + 1
        || offsets.first() != Some(&0)
        || offsets.last().copied().map(|n| n as usize) != Some(indices.len())
        || indices.len() != weights.len()
    {
        return Err(AssetError::data(
            "landmarks",
            "wrong base digest or weight offsets",
        ));
    }
    let mut lists = Vec::new();
    for p in offsets.windows(2) {
        if p[0] > p[1] || p[1] as usize > indices.len() || (p[1] - p[0]) as usize > limits.joints {
            return Err(AssetError::data("weights", "invalid weight range"));
        }
        lists.push(
            (p[0] as usize..p[1] as usize)
                .map(|i| RawInfluence {
                    bone: indices[i],
                    weight: weights[i],
                })
                .collect(),
        );
    }
    let rig = LandmarksAndWeights {
        base_digest: digest,
        joints: m.joints,
        planes: m.planes,
        bones: m.bones,
        weights: lists,
    };
    validate_landmarks(&rig, vertices, limits)?;
    Ok(rig)
}
pub fn validate_landmarks(
    rig: &LandmarksAndWeights,
    vertices: usize,
    limits: &PackageLimits,
) -> AssetResult<()> {
    if rig.bones.is_empty()
        || rig.bones.len() > limits.joints
        || rig.joints.len() > limits.joints * 4
        || rig.weights.len() != vertices
    {
        return Err(AssetError::limit("landmarks and weights"));
    }
    validate_parents(
        &rig.bones.iter().map(|b| b.parent).collect::<Vec<_>>(),
        true,
    )?;
    let mut names = BTreeSet::new();
    for bone in &rig.bones {
        if !names.insert(&bone.name)
            || !rig.joints.contains_key(&bone.head)
            || !rig.joints.contains_key(&bone.tail)
            || !rig.planes.contains_key(&bone.rotation_plane)
        {
            return Err(AssetError::data(&bone.name, "unresolved landmark or plane"));
        }
    }
    for (name, indices) in &rig.joints {
        if indices.is_empty()
            || indices.len() > vertices
            || indices.iter().any(|v| *v as usize >= vertices)
        {
            return Err(AssetError::data(name, "invalid joint vertices"));
        }
    }
    for (name, plane) in &rig.planes {
        if plane.len() != 3 || plane.iter().any(|joint| !rig.joints.contains_key(joint)) {
            return Err(AssetError::data(name, "invalid rotation plane"));
        }
    }
    let mut total = 0usize;
    for list in &rig.weights {
        let mut bones = BTreeSet::new();
        total += list.len();
        for value in list {
            if value.bone as usize >= rig.bones.len()
                || !value.weight.is_finite()
                || value.weight < 0.0
                || !bones.insert(value.bone)
            {
                return Err(AssetError::data("weights", "invalid raw influence"));
            }
        }
    }
    if total > limits.influences {
        return Err(AssetError::limit("weights"));
    }
    Ok(())
}

pub fn validate_parents(parents: &[Option<u32>], single_root: bool) -> AssetResult<()> {
    if single_root && parents.iter().filter(|p| p.is_none()).count() != 1 {
        return Err(AssetError::data("hierarchy", "expected one root"));
    }
    for parent in parents {
        let mut current = *parent;
        let mut steps = 0;
        while let Some(index) = current {
            steps += 1;
            if steps > parents.len() {
                return Err(AssetError::data("hierarchy", "cycle detected"));
            }
            current = *parents
                .get(index as usize)
                .ok_or_else(|| AssetError::data("hierarchy", "invalid parent index"))?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct UalMetadata {
    source_digest: ContentDigest,
    names: Vec<String>,
    parents: Vec<Option<u32>>,
}
pub fn encode_ual_rig(rig: &UalRig) -> AssetResult<Vec<u8>> {
    encode(vec![
        json_section(
            *b"META",
            &UalMetadata {
                source_digest: rig.source_digest,
                names: rig.nodes.iter().map(|n| n.name.clone()).collect(),
                parents: rig.nodes.iter().map(|n| n.parent).collect(),
            },
        )?,
        floats_section(
            *b"REST",
            F32,
            rig.nodes
                .iter()
                .flat_map(|n| n.translation.into_iter().chain(n.rotation).chain(n.scale)),
        ),
        u32_section(*b"JONT", &rig.joint_nodes),
        u32_section(*b"ROOT", &rig.scene_roots),
        floats_section(*b"IBND", MAT4, rig.inverse_binds.iter().flatten().copied()),
    ])
}
pub fn decode_ual_rig(bytes: &[u8], limits: &PackageLimits) -> AssetResult<UalRig> {
    let bytes = unpack(bytes, limits)?;
    let c = Container::decode(
        &bytes,
        &[*b"META", *b"REST", *b"JONT", *b"ROOT", *b"IBND"],
        limits,
    )?;
    let m: UalMetadata = json_from(&c, *b"META", limits)?;
    let values = read_f32(c.get(*b"REST", F32)?, limits.joints * 40)?;
    if values.len() % 10 != 0
        || values.len() / 10 != m.names.len()
        || m.names.len() != m.parents.len()
        || m.names.len() > limits.joints * 4
    {
        return Err(AssetError::data("UAL rig", "invalid rest array size"));
    }
    let nodes = values
        .as_chunks::<10>()
        .0
        .iter()
        .enumerate()
        .map(|(i, v)| UalNode {
            name: m.names[i].clone(),
            parent: m.parents[i],
            translation: v[..3].try_into().unwrap(),
            rotation: v[3..7].try_into().unwrap(),
            scale: v[7..10].try_into().unwrap(),
        })
        .collect();
    let rig = UalRig {
        source_digest: m.source_digest,
        nodes,
        joint_nodes: read_u32(c.get(*b"JONT", U32)?, limits.joints)?,
        scene_roots: read_u32(c.get(*b"ROOT", U32)?, limits.joints)?,
        inverse_binds: read_f32(c.get(*b"IBND", MAT4)?, limits.joints * 16)?
            .as_chunks::<16>()
            .0
            .to_vec(),
    };
    validate_ual_rig(&rig, limits)?;
    Ok(rig)
}
pub fn validate_ual_rig(rig: &UalRig, limits: &PackageLimits) -> AssetResult<()> {
    if rig.nodes.is_empty()
        || rig.nodes.len() > limits.joints * 4
        || rig.joint_nodes.len() != 65
        || rig.inverse_binds.len() != 65
    {
        return Err(AssetError::data(
            "UAL rig",
            "expected the 65-joint UAL1 skin",
        ));
    }
    validate_parents(
        &rig.nodes.iter().map(|n| n.parent).collect::<Vec<_>>(),
        false,
    )?;
    let mut joints = BTreeSet::new();
    let mut names = BTreeSet::new();
    for index in &rig.joint_nodes {
        let node = rig
            .nodes
            .get(*index as usize)
            .ok_or_else(|| AssetError::data("UAL rig", "invalid joint node"))?;
        if !joints.insert(index) || !names.insert(&node.name) {
            return Err(AssetError::data("UAL rig", "duplicate joint node or name"));
        }
    }
    if rig.nodes[rig.joint_nodes[0] as usize].name != "root"
        || rig.nodes[rig.joint_nodes[1] as usize].name != "pelvis"
        || rig.nodes[rig.joint_nodes[6] as usize].name != "Head"
    {
        return Err(AssetError::data(
            "UAL rig",
            "canonical UAL1 skin order was changed",
        ));
    }
    let root_set: BTreeSet<_> = rig.scene_roots.iter().copied().collect();
    if root_set.is_empty()
        || root_set.len() != rig.scene_roots.len()
        || root_set.iter().any(|n| {
            rig.nodes
                .get(*n as usize)
                .is_none_or(|node| node.parent.is_some())
        })
    {
        return Err(AssetError::data("UAL rig", "invalid scene roots"));
    }
    for node in &rig.nodes {
        let rotation = Quat::from_array(node.rotation);
        let scale = Vec3::from_array(node.scale);
        if !Vec3::from_array(node.translation).is_finite()
            || !rotation.is_finite()
            || (rotation.length_squared() - 1.0).abs() > 1e-3
            || !scale.is_finite()
            || scale.abs().min_element() < 1e-8
        {
            return Err(AssetError::data(&node.name, "invalid rest TRS"));
        }
    }
    for matrix in &rig.inverse_binds {
        let m = Mat4::from_cols_array(matrix);
        if !m.is_finite() || m.determinant().abs() < 1e-8 {
            return Err(AssetError::data(
                "UAL inverse binds",
                "non-finite or singular matrix",
            ));
        }
    }
    Ok(())
}

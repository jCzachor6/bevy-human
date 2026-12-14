use super::{
    context::{ImportManifest, SourceContext},
    remove::VertexMap,
};
use crate::{AssetError, AssetResult, data::*};
use human_core::ContentDigest;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Bone {
    parent: Option<String>,
    head: String,
    tail: String,
    rotation_plane: String,
    reference: Option<String>,
}
#[derive(Deserialize)]
struct Skeleton {
    bones: BTreeMap<String, Bone>,
    joints: BTreeMap<String, Vec<u32>>,
    planes: BTreeMap<String, Vec<String>>,
    license: String,
}
#[derive(Deserialize)]
struct Weights {
    weights: BTreeMap<String, Vec<(u32, f32)>>,
    license: String,
}

pub(super) fn import_landmarks(
    context: &mut SourceContext,
    manifest: &ImportManifest,
    digest: ContentDigest,
    map: &VertexMap,
) -> AssetResult<LandmarksAndWeights> {
    let skeleton: Skeleton = context.json(&manifest.skeleton)?;
    let weights: Weights = context.json(&manifest.weights)?;
    if skeleton.license != "CC0" || weights.license != "CC0" {
        return Err(AssetError::data(
            "rig license",
            "initial hm08 adapter requires the reviewed CC0 source files",
        ));
    }
    let indices: BTreeMap<_, _> = skeleton
        .bones
        .keys()
        .enumerate()
        .map(|(i, name)| (name.clone(), i as u32))
        .collect();
    let mut bones = Vec::new();
    for (name, bone) in skeleton.bones {
        let parent = bone
            .parent
            .as_ref()
            .map(|p| {
                indices
                    .get(p)
                    .copied()
                    .ok_or_else(|| AssetError::data(&name, "unknown source parent"))
            })
            .transpose()?;
        bones.push(SourceBone {
            name,
            parent,
            head: bone.head,
            tail: bone.tail,
            rotation_plane: bone.rotation_plane,
            reference: bone.reference,
        });
    }
    let mut lists = vec![Vec::new(); map.vertices()];
    for (name, values) in weights.weights {
        let bone = *indices
            .get(&name)
            .ok_or_else(|| AssetError::data(&name, "weight refers to an unknown bone"))?;
        for (vertex, weight) in values {
            let vertex = map
                .get(vertex)
                .map_err(|_| AssetError::data(&name, "weight has an invalid vertex"))?;
            // The weights of a removed helper group go with the group.
            if let Some(vertex) = vertex {
                lists[vertex as usize].push(RawInfluence { bone, weight });
            }
        }
    }
    let mut joints = BTreeMap::new();
    for (name, vertices) in skeleton.joints {
        let vertices = vertices
            .into_iter()
            .map(|vertex| map.kept(vertex, &name))
            .collect::<AssetResult<Vec<_>>>()?;
        joints.insert(name, vertices);
    }
    let result = LandmarksAndWeights {
        base_digest: digest,
        joints,
        planes: skeleton.planes,
        bones,
        weights: lists,
    };
    crate::codec::rig::validate_landmarks(&result, map.vertices(), &context.limits)?;
    Ok(result)
}

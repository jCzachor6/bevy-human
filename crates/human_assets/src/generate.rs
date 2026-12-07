//! Connect a decoded package to the pure body evaluator.
use crate::{
    AssetError, AssetResult,
    data::{ImportedModel, ImportedTargets, UalNode, UalRig},
};
use human_core::{
    Mat4, Quat, Vec3,
    deform::{
        BodyAssets, DeformationProgram, DetailBinding, MacroComponentSpec, MacroGroupSpec,
        MacroLink, RenderSurface, VertexRange,
    },
    rig::{
        Influence, RigAssets, SourceBoneDefinition, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES,
        UAL1_JOINT_PARENTS, Ual1Profile,
    },
};
use std::collections::BTreeMap;

pub fn body_assets(model: &ImportedModel, targets: &ImportedTargets) -> AssetResult<BodyAssets> {
    if model.base.digest != targets.base_digest {
        return Err(AssetError::data(
            &model.base.id,
            "targets were built for a different base mesh",
        ));
    }
    let mut uvs = Vec::with_capacity(model.render.render_uvs.len());
    for uv in &model.render.render_uvs {
        let Some(value) = model.base.uvs.get(*uv as usize).copied() else {
            return Err(AssetError::data(
                &model.base.id,
                "render UV is out of range",
            ));
        };
        uvs.push(value);
    }
    let program = DeformationProgram {
        details: targets
            .controls
            .details
            .iter()
            .map(|(id, detail)| {
                (
                    id.clone(),
                    DetailBinding {
                        negative: detail.negative.clone(),
                        positive: detail.positive.clone(),
                    },
                )
            })
            .collect(),
        components: targets
            .controls
            .components
            .iter()
            .map(|(name, component)| {
                (
                    name.clone(),
                    MacroComponentSpec {
                        body_field: component.body_field.clone(),
                        values: component.values.clone(),
                        knots: component.knots.clone(),
                    },
                )
            })
            .collect(),
        groups: targets
            .controls
            .groups
            .iter()
            .map(|group| MacroGroupSpec {
                name: group.name.clone(),
                components: group.components.clone(),
                entries: group
                    .entries
                    .iter()
                    .map(|entry| MacroLink {
                        indices: entry.components.clone(),
                        target: entry.target.clone(),
                    })
                    .collect(),
            })
            .collect(),
    };
    let ranges = model
        .metadata
        .geometry_ranges
        .iter()
        .map(|(name, span)| VertexRange {
            name: name.clone(),
            start: span[0],
            end: span[1],
        })
        .collect();
    Ok(BodyAssets {
        targets: targets.targets.clone(),
        program,
        render: RenderSurface {
            render_to_logical: model.render.render_to_logical.clone(),
            uvs,
            indices: model.render.indices.clone(),
        },
        ranges,
        visible_indices: Some(crate::geometry::visible_indices(model)),
    })
}

pub fn attachment_definition(
    asset: &crate::data::ImportedAttachment,
) -> AssetResult<human_core::attachment::AttachmentDefinition> {
    let render = render_surface(&asset.mesh)?;
    Ok(human_core::attachment::AttachmentDefinition {
        id: asset.id.clone(),
        base_digest: asset.base_digest,
        // Slot compatibility is checked by the catalog before generation.
        slot: human_core::recipe::AttachmentSlot::Clothes,
        mesh: asset.mesh.base.clone(),
        render,
        bindings: asset
            .references
            .iter()
            .map(|reference| human_core::attachment::AffineBinding {
                vertices: reference.vertices,
                weights: reference.weights,
                offset: reference.offset,
            })
            .collect(),
        scale: asset.scale.clone().map(|scale| {
            scale.map(|s| human_core::attachment::AxisScale {
                vertices: s.vertices,
                source_distance_meters: s.source_distance_meters,
            })
        }),
        delete_vertices: asset.delete_vertices.clone(),
        z_depth: asset.z_depth,
        material: asset.material.clone(),
    })
}

fn render_surface(model: &ImportedModel) -> AssetResult<RenderSurface> {
    let uvs = model
        .render
        .render_uvs
        .iter()
        .map(|index| {
            model
                .base
                .uvs
                .get(*index as usize)
                .copied()
                .ok_or_else(|| AssetError::data(&model.base.id, "invalid render UV"))
        })
        .collect::<AssetResult<_>>()?;
    Ok(RenderSurface {
        render_to_logical: model.render.render_to_logical.clone(),
        uvs,
        indices: model.render.indices.clone(),
    })
}

/// Resolve the selected UAL rig profile and MakeHuman landmarks against the actual body.
pub fn rig_assets(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<Option<RigAssets>> {
    let Some(selected) = recipe.recipe().rig.as_ref() else {
        return Ok(None);
    };
    let rig_package = packages
        .iter()
        .find(|package| package.catalog.rigs.contains_key(&selected.asset))
        .ok_or_else(|| AssetError::data(&selected.asset, "required rig package is absent"))?;
    let in_place = rig_package.load_ual_rig("in_place")?;
    let root_motion = rig_package.load_ual_rig("root_motion")?;
    let profile = ual_profile(&in_place, &root_motion)?;
    let model_package = packages
        .iter()
        .find(|package| package.catalog.models.contains_key(&model.id))
        .ok_or_else(|| AssetError::data(&model.id, "required model package is absent"))?;
    let landmarks = model_package.load_landmarks(&model.id)?;
    if landmarks.base_digest != model.digest {
        return Err(AssetError::data(
            &model.id,
            "landmarks belong to a different model digest",
        ));
    }
    Ok(Some(RigAssets {
        id: selected.asset.clone(),
        base_digest: model.digest,
        profile,
        joints: landmarks.joints,
        planes: landmarks.planes,
        source_bones: landmarks
            .bones
            .into_iter()
            .map(|bone| SourceBoneDefinition {
                name: bone.name,
                parent: bone.parent,
                head: bone.head,
                tail: bone.tail,
                plane: bone.rotation_plane,
            })
            .collect(),
        source_weights: landmarks
            .weights
            .into_iter()
            .map(|influences| {
                influences
                    .into_iter()
                    .map(|influence| Influence {
                        bone: influence.bone,
                        weight: influence.weight,
                    })
                    .collect()
            })
            .collect(),
    }))
}

fn ual_profile(in_place: &UalRig, root_motion: &UalRig) -> AssetResult<Ual1Profile> {
    if in_place.joint_nodes.len() != UAL1_JOINT_COUNT
        || root_motion.joint_nodes.len() != UAL1_JOINT_COUNT
    {
        return Err(AssetError::data("UAL rig", "expected 65 skin joints"));
    }
    let global = |rig: &UalRig| -> AssetResult<Vec<Mat4>> {
        let local: Vec<Mat4> = rig.nodes.iter().map(node_matrix).collect();
        let mut globals: Vec<Option<Mat4>> = vec![None; rig.nodes.len()];
        fn resolve(
            index: usize,
            rig: &UalRig,
            local: &[Mat4],
            globals: &mut [Option<Mat4>],
        ) -> AssetResult<Mat4> {
            if let Some(matrix) = globals[index] {
                return Ok(matrix);
            }
            let matrix = match rig.nodes[index].parent {
                Some(parent) => resolve(parent as usize, rig, local, globals)? * local[index],
                None => local[index],
            };
            if !matrix.is_finite() {
                return Err(AssetError::data(
                    &rig.nodes[index].name,
                    "non-finite UAL rest transform",
                ));
            }
            globals[index] = Some(matrix);
            Ok(matrix)
        }
        for index in 0..rig.nodes.len() {
            resolve(index, rig, &local, &mut globals)?;
        }
        Ok(globals.into_iter().map(|m| m.expect("resolved")).collect())
    };
    let all = global(in_place)?;
    let all_motion = global(root_motion)?;
    let node_to_joint: BTreeMap<u32, usize> = in_place
        .joint_nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (*node, index))
        .collect();
    let mut names = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut parents = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut rest = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut inverse = Vec::with_capacity(UAL1_JOINT_COUNT);
    for (index, joint_node) in in_place.joint_nodes.iter().enumerate() {
        let node_index = *joint_node as usize;
        let node = &in_place.nodes[node_index];
        names.push(node.name.clone());
        let parent = match node.parent {
            Some(parent) => match node_to_joint.get(&parent) {
                Some(index) => Some(*index as u32),
                None if node.name == "root" => None,
                None => {
                    return Err(AssetError::data(
                        &node.name,
                        "UAL joint parent is outside the skin",
                    ));
                }
            },
            None => None,
        };
        parents.push(parent);
        rest.push(all[node_index]);
        inverse.push(Mat4::from_cols_array(&in_place.inverse_binds[index]));
        let motion_node = &root_motion.nodes[root_motion.joint_nodes[index] as usize];
        if motion_node.name != node.name {
            return Err(AssetError::data(
                &node.name,
                "UAL variants use different canonical joint names",
            ));
        }
        let motion_rest = all_motion[root_motion.joint_nodes[index] as usize];
        if (motion_rest - rest[index])
            .to_cols_array()
            .iter()
            .any(|value| value.abs() > 1e-4)
        {
            return Err(AssetError::data(
                &node.name,
                "UAL variants use different canonical rest transforms",
            ));
        }
    }
    for index in 0..UAL1_JOINT_COUNT {
        if names[index] != UAL1_JOINT_NAMES[index] || parents[index] != UAL1_JOINT_PARENTS[index] {
            return Err(AssetError::data(
                "UAL rig",
                "canonical UAL1 names or parent order differ from the reviewed profile",
            ));
        }
        let expected = inverse[index];
        if !expected.is_finite() || expected.determinant().abs() < 1e-10 {
            return Err(AssetError::data(
                &names[index],
                "UAL inverse bind is non-finite or singular",
            ));
        }
        let computed = rest[index].inverse();
        if (computed - expected)
            .to_cols_array()
            .iter()
            .any(|value| value.abs() > 1e-4)
        {
            return Err(AssetError::data(
                &names[index],
                "UAL rest transforms and inverse binds disagree",
            ));
        }
    }
    Ok(Ual1Profile {
        source_digest: in_place.source_digest,
        joint_names: names,
        joint_parents: parents,
        source_rest_global: rest,
        source_inverse_binds: inverse,
    })
}

fn node_matrix(node: &UalNode) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::from_array(node.scale),
        Quat::from_array(node.rotation).normalize(),
        Vec3::from_array(node.translation),
    )
}

/// Resolve selected fitting buffers against the actual loaded base, including external packages.
pub fn outfit_assets(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<human_core::attachment::OutfitAssets> {
    let mut result = human_core::attachment::OutfitAssets::default();
    for part in recipe
        .recipe()
        .attachments
        .iter()
        .filter(|part| part.enabled)
    {
        let package = packages
            .iter()
            .find(|p| p.catalog.attachments.contains_key(&part.asset))
            .ok_or_else(|| {
                AssetError::data(&part.asset, "required attachment package is absent")
            })?;
        let imported =
            package.load_attachment(&part.asset, model.digest, model.logical_positions.len())?;
        let mut definition = attachment_definition(&imported)?;
        definition.slot = part.slot;
        result.attachments.insert(part.asset.clone(), definition);
    }
    if let Some(id) = &recipe.recipe().geometry.proxy {
        let package = packages
            .iter()
            .find(|p| p.catalog.proxies.contains_key(id))
            .ok_or_else(|| AssetError::data(id, "required proxy package is absent"))?;
        result.proxy = Some(attachment_definition(&package.load_attachment(
            id,
            model.digest,
            model.logical_positions.len(),
        )?)?);
    }
    Ok(result)
}

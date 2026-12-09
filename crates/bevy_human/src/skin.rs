//! CPU-full skinning keeps the generated mesh instance-owned and writes posed vertices.
use crate::HumanCpuSkin;
use bevy::{mesh::VertexAttributeValues, prelude::*};
use human_core::rig::{joint_matrices, skin_render_geometry_with_matrices};

pub(crate) fn update_cpu_skins(
    mut meshes: ResMut<Assets<Mesh>>,
    skins: Query<(Ref<HumanCpuSkin>, &Mesh3d, Ref<GlobalTransform>)>,
    joints: Query<Ref<GlobalTransform>>,
) {
    for (skin, mesh_handle, mesh_transform) in &skins {
        // A pose that did not change gives the same vertices. Do not write the mesh again,
        // because each write is also a new upload.
        let moved = skin.is_changed()
            || mesh_transform.is_changed()
            || skin
                .joints
                .iter()
                .any(|joint| joints.get(*joint).is_ok_and(|joint| joint.is_changed()));
        if !moved {
            continue;
        }
        let mesh_inverse = mesh_transform.to_matrix().inverse();
        if !mesh_inverse.is_finite() {
            continue;
        }
        let mut pose = Vec::with_capacity(skin.joints.len());
        let mut complete = true;
        for joint in &skin.joints {
            match joints.get(*joint) {
                Ok(transform) => pose.push(mesh_inverse * transform.to_matrix()),
                Err(_) => {
                    complete = false;
                    break;
                }
            }
        }
        if !complete {
            continue;
        }
        let Ok(matrices) = joint_matrices(&pose, &skin.inverse_binds) else {
            continue;
        };
        let Ok(posed) =
            skin_render_geometry_with_matrices(&skin.rest_geometry, &skin.weights, &matrices)
        else {
            continue;
        };
        let Some(mut mesh) = meshes.get_mut(&mesh_handle.0) else {
            continue;
        };
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            VertexAttributeValues::Float32x3(
                posed
                    .positions
                    .iter()
                    .map(|position| position.to_array())
                    .collect(),
            ),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            VertexAttributeValues::Float32x3(
                posed
                    .normals
                    .iter()
                    .map(|normal| normal.to_array())
                    .collect(),
            ),
        );
        if mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some() {
            let _ = mesh.generate_tangents();
        }
    }
}

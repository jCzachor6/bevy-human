//! CPU-full skinning keeps the generated mesh instance-owned and writes posed vertices.
use crate::HumanCpuSkin;
use bevy::{mesh::VertexAttributeValues, prelude::*};
use human_core::rig::{joint_matrices, skin_render_geometry_with_matrices};

/// Preserve the UV direction and handedness on anisotropic hair and
/// normal-mapped bodies. Garments use their own tangent reconstruction.
#[derive(Component)]
pub(crate) struct FittedTangents(pub Vec<[f32; 4]>);

impl FittedTangents {
    fn pose(
        &self,
        skin: &HumanCpuSkin,
        matrices: &[Mat4],
        normals: &[Vec3],
        mesh: &mut Mesh,
    ) -> bool {
        let Some(VertexAttributeValues::Float32x4(output)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT)
        else {
            return false;
        };
        if self.0.len() != output.len()
            || normals.len() != output.len()
            || skin.weights.len() != output.len()
        {
            return false;
        }
        // skin_render_geometry_with_matrices already checked the joint indices.
        for (i, (dst, src)) in output.iter_mut().zip(&self.0).enumerate() {
            let rest = Vec3::from_slice(src);
            let mut t = Vec3::ZERO;
            for influence in &skin.weights[i] {
                t += matrices[influence.bone as usize].transform_vector3(rest) * influence.weight;
            }
            // Tangents transform as vectors. Remove the component along the posed
            // normal after the weighted blend. Use the original UV handedness.
            let n = normals[i];
            let tangent = (t - n * n.dot(t))
                .try_normalize()
                .unwrap_or_else(|| n.any_orthonormal_vector());
            *dst = tangent.extend(src[3]).to_array();
        }
        true
    }
}

pub(crate) fn update_cpu_skins(
    mut meshes: ResMut<Assets<Mesh>>,
    skins: Query<(Entity, Ref<HumanCpuSkin>, &Mesh3d, Ref<GlobalTransform>)>,
    fitted: Query<(&FittedTangents, &crate::HumanPart)>,
    #[cfg(feature = "tinynedo")] cloth_roots: Query<(), crate::cloth::PhysicsRoot>,
    joints: Query<Ref<GlobalTransform>>,
) {
    for (entity, skin, mesh_handle, mesh_transform) in &skins {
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
        let tangents = fitted.get(entity).ok();
        #[cfg(feature = "tinynedo")]
        let tangents = tangents.filter(|(_, part)| {
            **part != crate::HumanPart::Body || cloth_roots.contains(skin.skeleton)
        });
        if let Some((rest, _)) = tangents
            && rest.pose(&skin, &matrices, &posed.normals, &mut mesh)
        {
            continue;
        }
        if mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some() {
            let _ = crate::surfaces::generate_tangents(&mut mesh, &posed.normals);
        }
    }
}

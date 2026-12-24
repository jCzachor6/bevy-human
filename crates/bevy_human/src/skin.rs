//! CPU-full skinning keeps the generated mesh instance-owned and writes posed vertices.
use crate::HumanCpuSkin;
use bevy::camera::primitives::Aabb;
use bevy::{mesh::VertexAttributeValues, prelude::*};
use human_core::rig::{FleshNormals, joint_matrices, moves_flesh, skin_vertices};
use std::{collections::HashMap, sync::Arc};

/// The rest tangents of a surface with a normal map or an anisotropy map. The pose turns
/// them with the skin and keeps their UV direction and handedness.
#[derive(Component)]
pub(crate) struct FittedTangents(pub Vec<[f32; 4]>);

impl FittedTangents {
    fn pose(&self, skin: &HumanCpuSkin, matrices: &[Mat4], normals: &[Vec3], mesh: &mut Mesh) {
        let Some(VertexAttributeValues::Float32x4(output)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT)
        else {
            return;
        };
        if self.0.len() != output.len()
            || normals.len() != output.len()
            || skin.weights.len() != output.len()
        {
            return;
        }
        // skin_vertices already checked the joint indices.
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
    }
}

#[derive(Resource)]
pub(crate) struct VisibilitySupport(pub bool);

/// A solver on the GPU writes every vertex of this surface and its bounds. The CPU copy of
/// the vertices sleeps, unless the host needs it.
#[derive(Component)]
pub(crate) struct GpuPosed;

/// The boxes contain rest vertices for every nonzero influence, including
/// influences outside the first four used by GPU skinning.
#[derive(Component, Default)]
pub(crate) struct CpuState {
    skipped: bool,
    bounds: Vec<(usize, Aabb)>,
    /// The skin that the joints of the face move, with the index of the head. Empty until the first pose.
    flesh: Option<Option<(FleshNormals, usize)>>,
}

/// The skin of a body that needs the normals of its posed shape.
fn flesh(skin: &HumanCpuSkin, skeleton: &crate::HumanSkeleton) -> Option<(FleshNormals, usize)> {
    let head = skeleton.names.iter().position(|name| name == "Head")?;
    let moves: Vec<bool> = skeleton
        .names
        .iter()
        .map(|name| moves_flesh(name))
        .collect();
    let moves = |bone: u32| moves.get(bone as usize).is_some_and(|moves| *moves);
    Some((
        FleshNormals::new(&skin.rest_geometry, &skin.weights, moves)?,
        head,
    ))
}

struct Frame {
    space: Mat4,
    joints: Vec<Entity>,
    binds: Arc<Vec<Mat4>>,
    moved: bool,
    matrices: Option<Vec<Mat4>>,
    normals: Option<Vec<Mat4>>,
}

#[derive(Resource, Default)]
pub(crate) struct PoseFrames(HashMap<Entity, Vec<Frame>>);

impl PoseFrames {
    fn get(
        &mut self,
        skin: &HumanCpuSkin,
        space: Mat4,
        joints: &Query<Ref<GlobalTransform>>,
    ) -> &mut Frame {
        let frames = self.0.entry(skin.skeleton).or_default();
        if let Some(i) = frames.iter().position(|f| {
            f.space == space
                && f.joints == skin.joints
                && (Arc::ptr_eq(&f.binds, &skin.inverse_binds) || f.binds == skin.inverse_binds)
        }) {
            return &mut frames[i];
        }
        let moved = skin
            .joints
            .iter()
            .any(|id| joints.get(*id).is_ok_and(|t| t.is_changed()));
        frames.push(Frame {
            space,
            joints: skin.joints.clone(),
            binds: skin.inverse_binds.clone(),
            moved,
            matrices: None,
            normals: None,
        });
        frames.last_mut().unwrap()
    }
}

impl Frame {
    fn prepare(&mut self, joints: &Query<Ref<GlobalTransform>>) -> Option<&[Mat4]> {
        if self.matrices.is_none() {
            let inverse = self.space.inverse();
            if !inverse.is_finite() {
                return None;
            }
            let pose = self
                .joints
                .iter()
                .map(|joint| Some(inverse * joints.get(*joint).ok()?.to_matrix()))
                .collect::<Option<Vec<_>>>()?;
            self.matrices = Some(joint_matrices(&pose, &self.binds).ok()?);
        }
        self.matrices.as_deref()
    }
}

fn influence_bounds(skin: &HumanCpuSkin) -> Vec<(usize, Aabb)> {
    let mut boxes =
        vec![(Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)); skin.joints.len()];
    for (point, weights) in skin.rest_geometry.positions.iter().zip(skin.weights.iter()) {
        for influence in weights {
            if influence.weight != 0.
                && let Some((lo, hi)) = boxes.get_mut(influence.bone as usize)
            {
                *lo = lo.min(*point);
                *hi = hi.max(*point);
            }
        }
    }
    boxes
        .into_iter()
        .enumerate()
        .filter(|(_, (lo, _))| lo.is_finite())
        .map(|(i, (lo, hi))| (i, Aabb::from_min_max(lo, hi)))
        .collect()
}

type BoundSurface<'w> = (
    Ref<'w, HumanCpuSkin>,
    Ref<'w, GlobalTransform>,
    Ref<'w, InheritedVisibility>,
    &'w mut CpuState,
    &'w mut Aabb,
);

/// Cull against the current pose, even if the vertex buffer has slept for many
/// frames. The weighted point is inside the union box of its transformed bounds.
pub(crate) fn prepare_bounds(
    support: Res<VisibilitySupport>,
    mut frames: ResMut<PoseFrames>,
    mut skins: Query<BoundSurface, Without<GpuPosed>>,
    joints: Query<Ref<GlobalTransform>>,
) {
    frames.0.clear();
    if !support.0 {
        return;
    }
    for (skin, transform, inherited, mut state, mut bounds) in &mut skins {
        if skin.is_changed() {
            state.bounds.clear();
        }
        if !inherited.get() {
            continue;
        }
        let frame = frames.get(&skin, transform.to_matrix(), &joints);
        if !frame.moved
            && !transform.is_changed()
            && !inherited.is_changed()
            && !state.bounds.is_empty()
            && !bounds.is_changed()
        {
            continue;
        }
        if state.bounds.is_empty() {
            state.bounds = influence_bounds(&skin);
        }
        let Some(matrices) = frame.prepare(&joints) else {
            continue;
        };
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for &(i, rest) in &state.bounds {
            let m = matrices[i];
            let center = m.transform_point3(rest.center.into());
            let half = m.x_axis.truncate().abs() * rest.half_extents.x
                + m.y_axis.truncate().abs() * rest.half_extents.y
                + m.z_axis.truncate().abs() * rest.half_extents.z;
            min = min.min(center - half);
            max = max.max(center + half);
        }
        if min.is_finite() && max.is_finite() {
            bounds.set_if_neq(Aabb::from_min_max(min, max));
        }
    }
}

// A minimal host can use CPU geometry without installing Bevy's visibility systems.
// In that case the hierarchy alone determines whether the mesh is requested.
fn enabled(mut entity: Entity, parents: &Query<(Option<&Visibility>, Option<&ChildOf>)>) -> bool {
    while let Ok((visibility, parent)) = parents.get(entity) {
        match visibility {
            Some(Visibility::Hidden) => return false,
            Some(Visibility::Visible) => return true,
            _ => {}
        }
        let Some(parent) = parent else { break };
        entity = parent.parent();
    }
    true
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update_cpu_skins(
    mut meshes: ResMut<Assets<Mesh>>,
    mut changed: MessageWriter<AssetEvent<Mesh>>,
    support: Res<VisibilitySupport>,
    mut frames: ResMut<PoseFrames>,
    mut skins: Query<(
        Entity,
        Ref<HumanCpuSkin>,
        Ref<Mesh3d>,
        Ref<GlobalTransform>,
        &mut CpuState,
        Option<&ViewVisibility>,
        Has<GpuPosed>,
        Option<&crate::HumanPart>,
    )>,
    skeletons: Query<&crate::HumanSkeleton>,
    required: Query<(), With<crate::HumanMeshRequired>>,
    parents: Query<(Option<&Visibility>, Option<&ChildOf>)>,
    fitted: Query<&FittedTangents>,
    #[cfg(feature = "tinynedo")] solvers: crate::cloth::SolverNeeds,
    joints: Query<Ref<GlobalTransform>>,
) {
    for (entity, skin, mesh_handle, transform, mut state, view, gpu, part) in &mut skins {
        let seen = || {
            if support.0 {
                view.is_none_or(|v| v.get())
            } else {
                enabled(entity, &parents)
            }
        };
        let needed =
            required.contains(entity) || required.contains(skin.skeleton) || (!gpu && seen());
        #[cfg(feature = "tinynedo")]
        let needed = needed || solvers.requires(skin.skeleton, entity);
        if !needed {
            if !state.skipped {
                state.skipped = true;
            }
            continue;
        }
        let frame = frames.get(&skin, transform.to_matrix(), &joints);
        if !state.skipped
            && !skin.is_changed()
            && !mesh_handle.is_changed()
            && !transform.is_changed()
            && !frame.moved
        {
            continue;
        }
        frame.prepare(&joints);
        let Some(matrices) = frame.matrices.as_deref() else {
            continue;
        };
        let normal_matrices = frame
            .normals
            .get_or_insert_with(|| matrices.iter().map(|m| m.inverse().transpose()).collect());
        if skin.is_changed() {
            state.flesh = None;
        }
        let Ok((positions, mut normals)) = skin_vertices(
            &skin.rest_geometry,
            &skin.weights,
            matrices,
            normal_matrices,
        ) else {
            continue;
        };
        if part == Some(&crate::HumanPart::Body)
            && let Some((flesh, head)) = state.flesh.get_or_insert_with(|| {
                let skeleton = skeletons.get(skin.skeleton).ok()?;
                flesh(&skin, skeleton)
            })
        {
            flesh.apply(&positions, matrices[*head], &mut normals);
        }
        // Bevy flushes asset events before culling. Publish exactly one change now
        // so render extraction sees the current pose on the first visible frame.
        let Some(mesh) = meshes.get_mut_untracked(&mesh_handle.0) else {
            continue;
        };
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            VertexAttributeValues::Float32x3(positions.into_iter().map(|p| p.to_array()).collect()),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            VertexAttributeValues::Float32x3(normals.iter().map(|p| p.to_array()).collect()),
        );
        if let Ok(rest) = fitted.get(entity) {
            rest.pose(&skin, matrices, &normals, mesh);
        }
        changed.write(AssetEvent::Modified {
            id: mesh_handle.id(),
        });
        if state.skipped {
            state.skipped = false;
        }
    }
    frames.0.clear();
}

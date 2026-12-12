//! Optional world-space tinyNeDO v3 cloth for the pinned casual-suit wardrobe profile.
mod gpu;
mod topology;
mod weights;

use crate::{
    HumanActive, HumanAnimation, HumanCpuSkin, HumanInspection, HumanOwned, HumanSkeleton,
};
use bevy::{
    core_pipeline::schedule::camera_driver,
    mesh::VertexAttributeValues,
    prelude::*,
    render::{
        RenderApp,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        mesh::{
            RenderMesh,
            allocator::{MeshAllocator, MeshAllocatorSettings},
        },
        render_asset::RenderAssets,
        renderer::{RenderAdapter, RenderContext, RenderDevice, RenderGraph, RenderQueue},
    },
};
use human_core::recipe::RootMotion;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use topology::Topology;

pub(crate) const SUIT: &str = "human.wardrobe/clothes/casual-suit";
pub(crate) const WARDROBE_REVISION: &str = "system-20240414-hm08-v3";

#[derive(Component)]
pub(crate) struct CasualSuit;

/// Add to a human root to simulate its shirt after the current build becomes ready.
/// Remove the marker to restore the skinned mesh and release the solver.
#[derive(Component, Default)]
#[require(HumanClothStatus, ClothEpoch)]
pub struct HumanCloth;

#[derive(Component, Default)]
pub(crate) struct ClothEpoch(pub u64);

/// Render feedback for the active human generation.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum HumanClothStatus {
    /// The human or its GPU mesh is not ready yet.
    #[default]
    Waiting,
    /// Cumulative counts for this instance. A reset starts from the current pose.
    Simulating { steps: u64, resets: u64 },
    /// The host sees the original skinned outfit. The message gives the reason.
    Skinned(String),
}

/// Install after the renderer and HumanPlugin. Each marked root owns a separate solver.
#[derive(Default)]
pub struct HumanClothPlugin;

type Key = (Entity, u64);
#[derive(Clone)]
struct Report {
    epoch: u64,
    status: HumanClothStatus,
}
#[derive(Default, Resource, Clone)]
struct Feedback(Arc<Mutex<HashMap<Key, Report>>>);
#[derive(Resource, Default, Clone, ExtractResource)]
#[extract_app(RenderApp)]
struct Frames {
    number: u64,
    inputs: Vec<Input>,
}

#[derive(Clone)]
struct Input {
    key: Key,
    mesh: Handle<Mesh>,
    topology: Arc<Topology>,
    pose: Arc<Vec<[f32; 4]>>,
    inverse: Mat4,
    elapsed: f64,
    discontinuity: (u64, u64),
    clip: Option<Arc<human_core::animation::AdaptedClip>>,
    policy: Option<RootMotion>,
}

impl Plugin for HumanClothPlugin {
    fn build(&self, app: &mut App) {
        let feedback = Feedback::default();
        app.insert_resource(feedback.clone())
            .init_resource::<Frames>();
        // The allocator reads its settings in Plugin::finish. A host may install
        // the render sub-app without the mesh plugin, or omit the renderer entirely.
        let available = if let Some(mut settings) =
            app.get_sub_app_mut(RenderApp).and_then(|render| {
                render
                    .world_mut()
                    .get_resource_mut::<MeshAllocatorSettings>()
            }) {
            settings.extra_buffer_usages |= wgpu::BufferUsages::COPY_SRC;
            true
        } else {
            false
        };
        app.insert_resource(RenderAvailable(available)).add_systems(
            PostUpdate,
            (remove_inactive_status, collect)
                .after(crate::skin::update_cpu_skins)
                .before(bevy::asset::AssetEventSystems),
        );
        if available {
            app.add_plugins(ExtractResourcePlugin::<Frames>::default());
            app.sub_app_mut(RenderApp)
                .insert_resource(feedback)
                .init_resource::<RenderState>()
                .add_systems(RenderGraph, render.before(camera_driver));
        }
    }
}

#[derive(Resource)]
struct RenderAvailable(bool);

/// Keep fitted tangents for the supported profile only when the renderer is installed.
pub(super) fn live_renderer(world: &World) -> bool {
    world
        .get_resource::<RenderAvailable>()
        .is_some_and(|available| available.0)
}

// Removing a marker in Bevy normally leaves its required components on the entity.
// Check the final state so a remove and insert in the same frame keeps the new status.
fn remove_inactive_status(
    mut commands: Commands,
    disabled: Query<Entity, (With<ClothEpoch>, Without<HumanCloth>)>,
) {
    for entity in &disabled {
        commands
            .entity(entity)
            .remove::<(HumanClothStatus, ClothEpoch)>();
    }
}

type MarkedRoot<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static HumanActive,
        &'static HumanInspection,
        &'static ClothEpoch,
        Option<&'static HumanAnimation>,
        Option<&'static HumanSkeleton>,
        &'static mut HumanClothStatus,
    ),
    With<HumanCloth>,
>;
type Suits<'w, 's> = Query<
    'w,
    's,
    (
        &'static HumanOwned,
        &'static Mesh3d,
        &'static GlobalTransform,
        Option<&'static HumanCpuSkin>,
    ),
    With<CasualSuit>,
>;

#[allow(clippy::too_many_arguments)]
fn collect(
    mut frames: ResMut<Frames>,
    available: Res<RenderAvailable>,
    feedback: Res<Feedback>,
    time: Res<Time>,
    mut roots: MarkedRoot,
    suits: Suits,
    joints: Query<&GlobalTransform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut cache: Local<HashMap<Key, Result<Arc<Topology>, String>>>,
) {
    let previous = std::mem::take(&mut frames.inputs);
    frames.number = frames.number.wrapping_add(1);
    let mut live = HashSet::new();
    let mut reports = feedback.0.lock().unwrap();
    for (entity, active, human, epoch, anim, skeleton, mut status) in &mut roots {
        let key = (entity, active.generation);
        live.insert(key);
        let last = reports
            .get(&key)
            .filter(|r| r.epoch == epoch.0)
            .map(|r| &r.status);
        let mut prepare = || -> Result<Input, String> {
            if !available.0 {
                return Err("Bevy render device is unavailable".into());
            }
            if let Some(HumanClothStatus::Skinned(reason)) = last {
                return Err(reason.clone());
            }
            let (_, mesh, transform, skin) = suits
                .iter()
                .find(|(o, ..)| o.root == entity && o.generation == key.1)
                .ok_or_else(|| format!("requires casual-suit from wardrobe {WARDROBE_REVISION}"))?;
            let skin = skin.ok_or("requires cpu_full skinning")?;
            let skeleton = skeleton.ok_or("requires a fitted UAL1 skeleton")?;
            let rig = human
                .generated
                .rig
                .as_ref()
                .filter(|r| r.id.as_str() == "ual.core/rigs/ual1")
                .ok_or("requires ual.core/rigs/ual1")?;
            let world = transform.to_matrix();
            let linear = Mat3::from_mat4(world);
            if !world.is_finite()
                || !(linear.transpose() * linear).abs_diff_eq(Mat3::IDENTITY, 1e-4)
                || linear.determinant() < 0.0
            {
                return Err("requires a world scale of 1".into());
            }
            let topology = cache
                .entry(key)
                .or_insert_with(|| {
                    Topology::suit(&skin.rest_geometry, &human.generated.body.positions, rig)
                        .map(Arc::new)
                })
                .clone()?;
            let Some(VertexAttributeValues::Float32x3(positions)) = meshes
                .get(&mesh.0)
                .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
            else {
                return Err("missing CPU-skinned garment positions".into());
            };
            let mut pose = Vec::with_capacity(topology.rest.len() + 4);
            for &id in &topology.representative {
                let p = positions
                    .get(id)
                    .ok_or("skinned garment topology changed")?;
                pose.push(
                    world
                        .transform_point3(Vec3::from_array(*p))
                        .extend(0.)
                        .to_array(),
                );
            }
            for c in &topology.capsules {
                let id = skeleton
                    .joints
                    .get(c.joint)
                    .ok_or("missing capsule joint")?;
                let joint = joints.get(*id).map_err(|_| "missing capsule joint")?;
                for endpoint in [c.a, c.b] {
                    pose.push(joint.transform_point(endpoint).extend(c.radius).to_array());
                }
            }
            if pose.iter().flatten().any(|v| !v.is_finite()) {
                return Err("non-finite skinned pose".into());
            }
            Ok(Input {
                key,
                mesh: mesh.0.clone(),
                topology,
                pose: Arc::new(pose),
                inverse: world.inverse(),
                elapsed: if anim.is_some_and(|a| a.playback.paused) {
                    0.0
                } else {
                    time.delta_secs_f64()
                },
                discontinuity: (epoch.0, anim.map_or(0, |a| a.playback.discontinuity())),
                clip: anim.map(|a| a.clip.clone()),
                policy: anim.map(|a| a.playback.root_motion),
            })
        };
        let next = match prepare() {
            Ok(input) => {
                frames.inputs.push(input);
                last.cloned().unwrap_or_default()
            }
            Err(reason) => HumanClothStatus::Skinned(reason),
        };
        if *status != next {
            if let HumanClothStatus::Skinned(reason) = &next {
                warn!("tinyNeDO v3 {entity:?} generation {}: {reason}", key.1);
            }
            *status = next;
        }
    }
    reports.retain(|key, _| live.contains(key));
    cache.retain(|key, _| live.contains(key));
    // Re-upload the CPU mesh if cloth was disabled or failed while animation was paused.
    for old in previous {
        if !frames.inputs.iter().any(|input| input.key == old.key)
            && let Some(mesh) = meshes.get_mut(&old.mesh)
        {
            // AssetMut emits Modified when the inner mesh is borrowed.
            mesh.into_inner();
        }
    }
}

#[derive(Resource, Default)]
struct RenderState {
    programs: Option<Result<gpu::Programs, String>>,
    instances: HashMap<Key, Instance>,
}
struct Instance {
    solver: gpu::Solver,
    number: u64,
    discontinuity: (u64, u64),
    clip: Option<Arc<human_core::animation::AdaptedClip>>,
    policy: Option<RootMotion>,
}

#[allow(clippy::too_many_arguments)]
fn render(
    mut context: RenderContext,
    frames: Res<Frames>,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    feedback: Res<Feedback>,
    mut state: ResMut<RenderState>,
) {
    let RenderState {
        programs,
        instances,
    } = &mut *state;
    instances.retain(|key, _| frames.inputs.iter().any(|f| f.key == *key));
    if frames.inputs.is_empty() {
        return;
    }
    let programs = programs.get_or_insert_with(|| {
        let needed =
            wgpu::DownlevelFlags::COMPUTE_SHADERS | wgpu::DownlevelFlags::INDIRECT_EXECUTION;
        if !adapter.get_downlevel_capabilities().flags.contains(needed) {
            return Err("device lacks indirect compute dispatch".into());
        }
        gpu::Programs::new(device.wgpu_device())
    });
    for f in &frames.inputs {
        let report = (|| -> Result<HumanClothStatus, String> {
            let p = programs.as_ref().map_err(Clone::clone)?;
            let id = f.mesh.id();
            let (Some(m), Some(slice)) = (meshes.get(id), allocator.mesh_vertex_slice(&id)) else {
                return Ok(HumanClothStatus::Waiting);
            };
            let layout = m
                .layout
                .0
                .get_layout(&[
                    Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                    Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
                    Mesh::ATTRIBUTE_TANGENT.at_shader_location(2),
                ])
                .map_err(|_| "shirt needs position, normal, and tangent attributes")?;
            let attrs = &layout.attributes;
            if attrs[0].format != wgpu::VertexFormat::Float32x3
                || attrs[1].format != wgpu::VertexFormat::Float32x3
                || attrs[2].format != wgpu::VertexFormat::Float32x4
                || layout.array_stride % 4 != 0
            {
                return Err("unsupported shirt vertex layout".into());
            }
            let stride = layout.array_stride;
            let size = f.topology.render_map.len() as u64 * stride;
            if size > (slice.range.len() as u64) * stride {
                return Err("shirt exceeds its mesh allocation".into());
            }
            if !slice
                .buffer
                .usage()
                .contains(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST)
            {
                return Err("shirt vertex buffer does not support GPU copies".into());
            }
            let instance = match instances.entry(f.key) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    if e.get().solver.shirt_bytes() != size {
                        return Err("shirt vertex layout changed after initialization".into());
                    }
                    e.into_mut()
                }
                std::collections::hash_map::Entry::Vacant(e) => e.insert(Instance {
                    solver: gpu::Solver::new(device.wgpu_device(), p, &f.topology, stride as u32)?,
                    number: 0,
                    discontinuity: f.discontinuity,
                    clip: f.clip.clone(),
                    policy: f.policy,
                }),
            };
            let same_clip = match (&instance.clip, &f.clip) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            let reset = instance.number.wrapping_add(1) != frames.number
                || instance.discontinuity != f.discontinuity
                || instance.policy != f.policy
                || !same_clip;
            let encoder = context.command_encoder();
            instance
                .solver
                .advance(&queue, encoder, &f.topology, &f.pose, f.elapsed, reset);
            let offsets = [
                stride / 4,
                attrs[0].offset / 4,
                attrs[1].offset / 4,
                attrs[2].offset / 4,
            ]
            .map(|v| v as u32);
            let start = slice.range.start as u64 * stride;
            instance.solver.draw(
                &queue,
                encoder,
                slice.buffer,
                start..start + size,
                f.inverse,
                offsets,
            );
            instance.solver.check_health(encoder)?;
            instance.number = frames.number;
            instance.discontinuity = f.discontinuity;
            instance.clip = f.clip.clone();
            instance.policy = f.policy;
            Ok(HumanClothStatus::Simulating {
                steps: instance.solver.steps,
                resets: instance.solver.resets,
            })
        })()
        .unwrap_or_else(HumanClothStatus::Skinned);
        if matches!(report, HumanClothStatus::Skinned(_)) {
            instances.remove(&f.key);
        }
        feedback.0.lock().unwrap().insert(
            f.key,
            Report {
                epoch: f.discontinuity.0,
                status: report,
            },
        );
    }
}

#[cfg(test)]
mod acceptance;

//! tinyNeDO v3 simulation for hm08 Jelly and the tunic.
mod gpu;
mod jelly;
pub(crate) use jelly::Profile;
mod topology;
mod weights;

use crate::{
    HumanActive, HumanAnimation, HumanCpuSkin, HumanInspection, HumanOwned, HumanSkeleton,
    simulation::SimulationEpoch,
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

pub(crate) use human_core::profile::hm08::TUNIC;
use human_core::profile::{
    hm08::{BELT, WARDROBE_REVISION},
    ual1,
};

#[derive(Component)]
pub(crate) struct Tunic;

/// Stable across changes to paint, facial controls and other non-solver products.
#[derive(Component)]
pub(crate) struct SolverGeneration(pub u64);

/// Optional settings for both solvers on one human root.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumanSimulationSettings {
    /// When false, release the solvers and use ordinary skinning. The
    /// simulation markers and their individual settings stay on the root.
    pub enabled: bool,
    /// Simulate in the upright character's frame, centred on the chest.
    /// The chest translation and root yaw carry the whole simulation.
    pub local_space: bool,
    /// Limit solver iterations per fixed step. The minimum is two. This
    /// changes convergence, not the time step or the number of steps.
    pub max_iterations: usize,
}

impl Default for HumanSimulationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            local_space: false,
            max_iterations: usize::MAX,
        }
    }
}

// All generated meshes share the root transform. Convert the colliders,
// bone anchors, and wind to the same frame as the simulated vertices.
struct Space {
    from_mesh: Mat4,
    from_world: Mat4,
}

impl Space {
    fn new(
        transform: &GlobalTransform,
        local: bool,
        skeleton: &HumanSkeleton,
        joints: &Query<&GlobalTransform>,
    ) -> Result<Self, String> {
        let world = transform.to_matrix();
        let linear = Mat3::from_mat4(world);
        if !unit_scale(world) {
            return Err("requires a world scale of 1".into());
        }
        if !local {
            return Ok(Self {
                from_mesh: world,
                from_world: Mat4::IDENTITY,
            });
        }
        // The chest also moves quickly relative to the root when crouching
        // or landing. Keep the character axes so bone rotations still drive
        // the simulation and gravity stays vertical.
        let chest = skeleton
            .names
            .iter()
            .position(|name| name == ual1::CHEST)
            .and_then(|i| skeleton.joints.get(i))
            .and_then(|id| joints.get(*id).ok())
            .ok_or("missing chest transform")?
            .translation();
        let from_world = Mat4::from_mat3(linear.transpose()) * Mat4::from_translation(-chest);
        Ok(Self {
            from_mesh: Mat4::from_translation(
                linear.transpose() * (transform.translation() - chest),
            ),
            from_world,
        })
    }
}

/// Add to a human root to simulate its tunic after the current build becomes ready.
/// Remove the marker to restore the skinned mesh and release the solver.
#[derive(Component, Default)]
#[require(HumanClothStatus, SimulationEpoch)]
pub struct HumanCloth;

/// Asset and device eligibility for each optional solver. Runtime errors and
/// sleep are reported separately by the status components.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct HumanSimulationSupport {
    pub cloth: Result<(), &'static str>,
    pub jelly: Result<(), &'static str>,
}

#[derive(Component)]
struct SupportedParts(human_core::profile::hm08::Simulation);

fn unit_scale(world: Mat4) -> bool {
    let linear = Mat3::from_mat4(world);
    world.is_finite()
        && (linear.transpose() * linear).abs_diff_eq(Mat3::IDENTITY, 1e-4)
        && linear.determinant() > 0.
}

impl HumanSimulationSupport {
    fn resolve(
        parts: &SupportedParts,
        device: bool,
        skin: &crate::HumanSkinning,
        world: Mat4,
    ) -> Self {
        let common = if !device {
            Err("Bevy render device is unavailable")
        } else if skin.mode != Some(human_core::recipe::Skinning::CpuFull) {
            Err("requires cpu_full skinning")
        } else if !unit_scale(world) {
            Err("requires a world scale of 1")
        } else {
            Ok(())
        };
        let supported = |yes: bool, reason| common.and(yes.then_some(()).ok_or(reason));
        Self {
            cloth: supported(parts.0.cloth, "requires hm08 and a supported tunic"),
            jelly: supported(
                parts.0.jelly,
                "requires the adult hm08 body without a proxy",
            ),
        }
    }
}

type SimulationRoot<'a> = (
    Entity,
    &'a GlobalTransform,
    &'a SupportedParts,
    &'a crate::HumanSkinning,
    Option<&'a mut SimulationEpoch>,
    Option<&'a HumanSimulationSupport>,
);

fn resolve_support(
    mut commands: Commands,
    device: Res<RenderAvailable>,
    mut roots: Query<SimulationRoot>,
) {
    for (entity, transform, parts, skin, epoch, old) in &mut roots {
        let support = HumanSimulationSupport::resolve(parts, device.0, skin, transform.to_matrix());
        if old != Some(&support) {
            commands.entity(entity).insert(support);
            if let Some(mut epoch) = epoch {
                epoch.next();
            }
        }
    }
}

/// Render feedback for the active human generation.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum HumanClothStatus {
    /// The host suspended simulation or the human or GPU mesh is not ready.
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

/// Simulate the fitted hm08 chest. Values multiply the automatic material.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
#[require(HumanSoftBodyStatus, SimulationEpoch)]
pub struct HumanSoftBody {
    pub stiffness: f32,
    pub damping: f32,
}

impl Default for HumanSoftBody {
    fn default() -> Self {
        Self {
            stiffness: 1.,
            damping: 1.,
        }
    }
}

/// A coupled human has one solver and one status for both surfaces.
pub use HumanClothStatus as HumanSoftBodyStatus;

/// Install after HumanPlugin. Both physics plugins share the same render systems.
#[derive(Default)]
pub struct HumanSoftBodyPlugin;
impl Plugin for HumanSoftBodyPlugin {
    fn build(&self, app: &mut App) {
        install_runtime(app);
    }
}

#[derive(Component, Default)]
struct FromRecipe {
    cloth: bool,
    jelly: Option<HumanSoftBody>,
}

// Only update components previously installed by the recipe. A host may
// supply its own component before the request, or override it at run time.
pub(crate) fn install(
    world: &mut World,
    entity: Entity,
    profile: Profile,
    support: human_core::profile::hm08::Simulation,
    physics: human_core::recipe::Physics,
) {
    if !world.contains_resource::<RenderAvailable>() {
        return;
    }
    let mut root = world.entity_mut(entity);
    let old = root.take::<FromRecipe>().unwrap_or_default();
    let mut next = FromRecipe::default();
    if old.cloth {
        root.remove::<HumanCloth>();
    }
    if old.jelly.is_some() && root.get::<HumanSoftBody>() == old.jelly.as_ref() {
        root.remove::<HumanSoftBody>();
    }
    if physics.cloth.enabled && !root.contains::<HumanCloth>() {
        root.insert(HumanCloth);
        next.cloth = true;
    }
    if physics.breasts.enabled && !root.contains::<HumanSoftBody>() {
        let marker = HumanSoftBody {
            stiffness: physics.breasts.stiffness as f32,
            damping: physics.breasts.damping as f32,
        };
        root.insert(marker);
        next.jelly = Some(marker);
    }
    root.insert((profile, SupportedParts(support), next));
}

type Key = (Entity, u64, bool, Option<[u32; 2]>);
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
    body_mesh: Option<Handle<Mesh>>,
    topology: Arc<Topology>,
    pose: Arc<Vec<[f32; 4]>>,
    inverse: Mat4,
    elapsed: f64,
    discontinuity: (u64, u64, bool),
    settings: HumanSimulationSettings,
    clip: Option<Arc<human_core::animation::AdaptedClip>>,
    policy: Option<RootMotion>,
    /// The number that the hair gives the garment among the surfaces of the actor.
    #[cfg(feature = "hair-motion")]
    garment: Option<u32>,
}

impl Plugin for HumanClothPlugin {
    fn build(&self, app: &mut App) {
        install_runtime(app);
    }
}

fn install_runtime(app: &mut App) {
    if app.world().contains_resource::<RenderAvailable>() {
        return;
    }
    let feedback = Feedback::default();
    app.insert_resource(feedback.clone())
        .init_resource::<Frames>();
    // The allocator reads its settings in Plugin::finish. A host may install
    // the render sub-app without the mesh plugin, or omit the renderer entirely.
    let available = if let Some(mut settings) = app.get_sub_app_mut(RenderApp).and_then(|render| {
        render
            .world_mut()
            .get_resource_mut::<MeshAllocatorSettings>()
    }) {
        settings.extra_buffer_usages |= wgpu::BufferUsages::COPY_SRC;
        true
    } else {
        false
    };
    app.insert_resource(RenderAvailable(available))
        .add_systems(
            PostUpdate,
            resolve_support
                .after(crate::simulation::EpochSystems)
                .before(crate::skin::update_cpu_skins),
        )
        .add_systems(
            PostUpdate,
            (remove_inactive_status, collect)
                .chain()
                .after(crate::skin::update_cpu_skins),
        );
    if available {
        app.add_plugins(ExtractResourcePlugin::<Frames>::default());
        app.sub_app_mut(RenderApp)
            .insert_resource(feedback)
            .init_resource::<RenderState>()
            .add_systems(RenderGraph, render.before(camera_driver));
        // The hair touches the clothes of this frame.
        #[cfg(feature = "hair-motion")]
        app.sub_app_mut(RenderApp).configure_sets(
            RenderGraph,
            bevy_human_hair::motion::HairMotionSystems.after(render),
        );
    }
}

#[derive(Resource)]
pub(crate) struct RenderAvailable(pub bool);

/// Keep fitted tangents for the supported profile only when the renderer is installed.
#[cfg(test)]
fn live_renderer(world: &World) -> bool {
    world
        .get_resource::<RenderAvailable>()
        .is_some_and(|available| available.0)
}

// Removing a marker in Bevy normally leaves its required components on the entity.
// Check the final state so a remove and insert in the same frame keeps the new status.
pub(crate) type PhysicsRoot = Or<(With<HumanCloth>, With<HumanSoftBody>)>;

type Inactive<'w, 's> =
    Query<'w, 's, (Entity, Has<HumanCloth>, Has<HumanSoftBody>), With<HumanClothStatus>>;

fn remove_inactive_status(mut commands: Commands, roots: Inactive) {
    for (entity, cloth, soft) in &roots {
        if !cloth && !soft {
            commands.entity(entity).remove::<HumanClothStatus>();
        }
    }
}

type MarkedRoot<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static HumanActive,
        Option<&'static SolverGeneration>,
        &'static HumanInspection,
        &'static SimulationEpoch,
        Option<&'static HumanAnimation>,
        Option<&'static HumanSkeleton>,
        &'static mut HumanClothStatus,
        Has<HumanCloth>,
        Option<&'static HumanSoftBody>,
        &'static Profile,
        &'static HumanSimulationSupport,
        Option<&'static HumanSimulationSettings>,
    ),
    PhysicsRoot,
>;
type Surfaces<'w, 's> = Query<
    'w,
    's,
    (
        &'static HumanOwned,
        &'static Mesh3d,
        &'static GlobalTransform,
        Option<&'static HumanCpuSkin>,
        &'static crate::HumanPart,
        Has<Tunic>,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn collect(
    mut frames: ResMut<Frames>,
    displays: Query<&crate::lod::pose::Display>,
    available: Res<RenderAvailable>,
    feedback: Res<Feedback>,
    time: Res<Time>,
    mut roots: MarkedRoot,
    surfaces: Surfaces,
    joints: Query<&GlobalTransform>,
    meshes: Res<Assets<Mesh>>,
    mut changed: MessageWriter<AssetEvent<Mesh>>,
    mut cache: Local<HashMap<Key, Result<Arc<Topology>, String>>>,
) {
    let previous = std::mem::take(&mut frames.inputs);
    frames.number = frames.number.wrapping_add(1);
    let mut live = HashSet::new();
    let mut reports = feedback.0.lock().unwrap();
    for (
        entity,
        active,
        solver,
        human,
        epoch,
        anim,
        skeleton,
        mut status,
        cloth,
        soft,
        profile,
        support,
        settings,
    ) in &mut roots
    {
        let settings = settings.copied().unwrap_or_default();
        if !settings.enabled || displays.get(entity).is_ok_and(|d| d.suspended()) {
            status.set_if_neq(HumanClothStatus::Waiting);
            continue;
        }
        // The two surfaces share a solver only when both qualify.
        let requested_cloth = cloth;
        let cloth = cloth && support.cloth.is_ok();
        let soft = soft.filter(|_| support.jelly.is_ok());
        if !cloth && soft.is_none() {
            let reason = if requested_cloth {
                support.cloth
            } else {
                support.jelly
            };
            status.set_if_neq(HumanClothStatus::Skinned(reason.unwrap_err().into()));
            continue;
        }
        let key = (
            entity,
            solver.map_or(active.generation, |s| s.0),
            cloth,
            soft.map(|m| [m.stiffness.to_bits(), m.damping.to_bits()]),
        );
        live.insert(key);
        let last = reports
            .get(&key)
            .filter(|r| r.epoch == epoch.count)
            .map(|r| &r.status);
        let mut prepare = || -> Result<Input, String> {
            if !available.0 {
                return Err("Bevy render device is unavailable".into());
            }
            if let Some(HumanClothStatus::Skinned(reason)) = last {
                return Err(reason.clone());
            }
            let owned = |o: &HumanOwned| o.root == entity && o.generation == active.generation;
            let (_, body_mesh, transform, body_skin, ..) = surfaces
                .iter()
                .find(|(o, _, _, _, part, _)| owned(o) && matches!(part, crate::HumanPart::Body))
                .ok_or("missing body")?;
            body_skin.ok_or("requires cpu_full skinning")?;
            let garment = if cloth {
                let (_, mesh, _, skin, ..) = surfaces
                    .iter()
                    .find(|(o, _, _, _, _, tunic)| owned(o) && *tunic)
                    .ok_or_else(|| format!("requires tunic from wardrobe {WARDROBE_REVISION}"))?;
                Some((mesh, skin.ok_or("requires cpu_full skinning")?))
            } else {
                None
            };
            let skeleton = skeleton.ok_or("requires a fitted UAL1 skeleton")?;
            let rig = human
                .generated
                .rig
                .as_ref()
                .filter(|r| r.id.as_str() == ual1::RIG)
                .ok_or("requires ual.core/rigs/ual1")?;
            let space = Space::new(transform, settings.local_space, skeleton, &joints)?;
            let topology = cache
                .entry(key)
                .or_insert_with(|| {
                    let jelly = soft
                        .map(|settings| {
                            jelly::Jelly::fit(&human.generated, rig, *profile, *settings)
                        })
                        .transpose()?;
                    let geometry = garment.map(|(_, skin)| skin.rest_geometry.as_ref());
                    let belt: Vec<u32> = match geometry {
                        Some(_) => human
                            .outfit
                            .attachments
                            .values()
                            .find(|d| d.id.as_str() == TUNIC)
                            .and_then(|d| d.mesh.groups.get(BELT))
                            .ok_or("tunic has no belt group")?
                            .clone(),
                        None => Vec::new(),
                    };
                    let mut topology = match geometry {
                        Some(g) => Topology::tunic(
                            g,
                            &belt,
                            &human.generated.body.positions,
                            rig,
                            jelly.as_ref(),
                        )?,
                        None => Topology::standalone()?,
                    };
                    if let Some(jelly) = jelly {
                        jelly.attach(&mut topology, geometry);
                    }
                    Ok(Arc::new(topology))
                })
                .clone()?;
            let positions = |mesh: &Mesh3d| match meshes
                .get(&mesh.0)
                .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
            {
                Some(VertexAttributeValues::Float32x3(p)) => Ok(p),
                _ => Err("missing skinned positions"),
            };
            let mut pose = Vec::with_capacity(topology.rest.len() + 4);
            let surface_point =
                |p: &[f32; 3]| space.from_mesh.transform_point3(Vec3::from_array(*p));
            let garment_positions = garment.map(|(mesh, _)| positions(mesh)).transpose()?;
            let chest = if let Some(j) = &topology.jelly {
                let id = skeleton.joints.get(j.chest).ok_or("missing chest joint")?;
                space.from_world
                    * joints
                        .get(*id)
                        .map_err(|_| "missing chest transform")?
                        .to_matrix()
                    * rig.inverse_binds[j.chest]
            } else {
                Mat4::IDENTITY
            };
            let garment_point = |i: usize| -> Result<[f32; 4], String> {
                let mut p = surface_point(
                    garment_positions
                        .and_then(|ps| ps.get(topology.representative[i]))
                        .ok_or("garment topology changed")?,
                );
                if let Some(lift) = topology.jelly.as_ref().and_then(|j| j.lift.get(i)) {
                    p += chest.transform_vector3(Vec3::Z * *lift);
                }
                Ok(p.extend(0.).to_array())
            };
            for i in 0..topology.simulated {
                pose.push(garment_point(i)?);
            }
            if topology.jelly.is_some() {
                for &point in &topology.rest[topology.simulated..topology.simulated + jelly::NODES]
                {
                    pose.push(chest.transform_point3(point).extend(0.).to_array());
                }
            }
            if let Some(j) = &topology.jelly {
                let body = positions(body_mesh)?;
                for &i in &j.surface {
                    pose.push(
                        surface_point(body.get(i).ok_or("body topology changed")?)
                            .extend(0.)
                            .to_array(),
                    );
                }
            }
            for c in &topology.capsules {
                let id = skeleton
                    .joints
                    .get(c.joint)
                    .ok_or("missing capsule joint")?;
                let joint = joints.get(*id).map_err(|_| "missing capsule joint")?;
                let joint = space.from_world * joint.to_matrix();
                for endpoint in [c.a, c.b] {
                    pose.push(joint.transform_point3(endpoint).extend(c.radius).to_array());
                }
            }
            if pose.iter().flatten().any(|v| !v.is_finite()) {
                return Err("non-finite skinned pose".into());
            }
            Ok(Input {
                key,
                mesh: garment.map_or(body_mesh, |(m, _)| m).0.clone(),
                body_mesh: soft.map(|_| body_mesh.0.clone()),
                topology,
                pose: Arc::new(pose),
                inverse: space.from_mesh.inverse(),
                elapsed: if anim.is_some_and(|a| a.playback.paused) {
                    0.0
                } else {
                    time.delta_secs_f64()
                },
                discontinuity: (
                    epoch.count,
                    anim.map_or(0, |a| a.playback.discontinuity()),
                    settings.local_space,
                ),
                settings,
                clip: anim.map(|a| a.clip.clone()),
                policy: anim.map(|a| a.playback.root_motion),
                #[cfg(feature = "hair-motion")]
                garment: crate::hair_motion::garments(human)
                    .position(|part| part.asset.as_str() == TUNIC)
                    .map(|i| i as u32 + 1),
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
            match &next {
                HumanClothStatus::Skinned(reason) => {
                    warn!("tinyNeDO v3 {entity:?} generation {}: {reason}", key.1)
                }
                HumanClothStatus::Simulating { .. }
                    if !matches!(*status, HumanClothStatus::Simulating { .. }) =>
                {
                    info!(
                        "tinyNeDO v3 {entity:?} generation {} active, Jelly={}, tunic={cloth}",
                        key.1,
                        soft.is_some()
                    );
                }
                _ => {}
            }
            *status = next;
        }
    }
    reports.retain(|key, _| live.contains(key));
    cache.retain(|key, _| live.contains(key));
    // Re-upload the CPU mesh if cloth was disabled or failed while animation was paused.
    for old in previous {
        if !frames.inputs.iter().any(|input| input.key == old.key) {
            for id in std::iter::once(&old.mesh).chain(&old.body_mesh) {
                if meshes.contains(id) {
                    changed.write(AssetEvent::Modified { id: id.id() });
                }
            }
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
    discontinuity: (u64, u64, bool),
    clip: Option<Arc<human_core::animation::AdaptedClip>>,
    policy: Option<RootMotion>,
    /// The deformed surfaces for the hair of the same actor.
    #[cfg(feature = "hair-motion")]
    live: Vec<bevy_human_hair::motion::HairLiveSurface>,
}

#[cfg(feature = "hair-motion")]
impl Instance {
    /// Name the surfaces that this solver moves. The hair only reads them.
    fn share(&mut self, garment: Option<(u32, [u32; 4])>, body: Option<(u32, [u32; 4])>) {
        let drawn = self.solver.drawn();
        let named = drawn.into_iter().zip([garment, body]);
        self.live = named
            .filter_map(|(vertices, name)| {
                let (surface, [stride, position, normal, _]) = name?;
                Some(bevy_human_hair::motion::HairLiveSurface {
                    surface,
                    vertices: vertices?.clone().into(),
                    stride,
                    position,
                    normal,
                })
            })
            .collect();
    }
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
    #[cfg(feature = "hair-motion")] mut hair: Option<
        ResMut<bevy_human_hair::motion::HairLiveSurfaces>,
    >,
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
    let slice_for =
        |handle: &Handle<Mesh>, vertices: usize| -> Result<Option<gpu::MeshSlice>, String> {
            let id = handle.id();
            let (Some(m), Some(slice)) = (meshes.get(id), allocator.mesh_vertex_slice(&id)) else {
                return Ok(None);
            };
            let mut attributes = vec![
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            ];
            if m.layout.0.contains(Mesh::ATTRIBUTE_TANGENT) {
                attributes.push(Mesh::ATTRIBUTE_TANGENT.at_shader_location(2));
            }
            let layout = m
                .layout
                .0
                .get_layout(&attributes)
                .map_err(|_| "missing positions or normals")?;
            let attrs = &layout.attributes;
            let stride = layout.array_stride;
            if attrs[0].format != wgpu::VertexFormat::Float32x3
                || attrs[1].format != wgpu::VertexFormat::Float32x3
                || attrs
                    .get(2)
                    .is_some_and(|a| a.format != wgpu::VertexFormat::Float32x4)
                || stride % 4 != 0
                || vertices > slice.range.len()
                || !slice
                    .buffer
                    .usage()
                    .contains(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST)
            {
                return Err("unsupported tinyNeDO mesh allocation".into());
            }
            Ok(Some(gpu::MeshSlice {
                buffer: wgpu::Buffer::clone(slice.buffer),
                start: slice.range.start as u64 * stride,
                bytes: vertices as u64 * stride,
                layout: [
                    (stride / 4) as u32,
                    (attrs[0].offset / 4) as u32,
                    (attrs[1].offset / 4) as u32,
                    attrs.get(2).map_or(u32::MAX, |a| (a.offset / 4) as u32),
                ],
            }))
        };
    for f in &frames.inputs {
        let report = (|| -> Result<HumanClothStatus, String> {
            let p = programs.as_ref().map_err(Clone::clone)?;
            let simulated = if f.topology.simulated > 0 {
                let Some(slice) = slice_for(&f.mesh, f.topology.render_map.len())? else {
                    return Ok(HumanClothStatus::Waiting);
                };
                Some(slice)
            } else {
                None
            };
            let body = if let (Some(id), Some(j)) = (&f.body_mesh, &f.topology.jelly) {
                let Some(slice) = slice_for(id, j.body_len)? else {
                    return Ok(HumanClothStatus::Waiting);
                };
                Some(slice)
            } else {
                None
            };
            let instance = match instances.entry(f.key) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(Instance {
                    solver: gpu::Solver::with_meshes(
                        device.wgpu_device(),
                        p,
                        &f.topology,
                        simulated.as_ref().map_or(0, |s| s.layout[0] * 4),
                        body.as_ref().map_or(0, |s| s.layout[0] * 4),
                    )?,
                    number: 0,
                    discontinuity: f.discontinuity,
                    clip: f.clip.clone(),
                    policy: f.policy,
                    #[cfg(feature = "hair-motion")]
                    live: Vec::new(),
                }),
            };
            #[cfg(feature = "hair-motion")]
            if instance.live.is_empty() {
                let layout = |slice: &Option<gpu::MeshSlice>| slice.as_ref().map(|s| s.layout);
                instance.share(
                    f.garment.zip(layout(&simulated)),
                    Some(0).zip(layout(&body)),
                );
            }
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
            instance.solver.settings = f.settings;
            instance
                .solver
                .advance(&queue, encoder, &f.topology, &f.pose, f.elapsed, reset);
            instance
                .solver
                .draw(&queue, encoder, f.inverse, simulated, body)?;
            instance.solver.check_health(encoder)?;
            #[cfg(feature = "hair-motion")]
            if let Some(hair) = &mut hair {
                hair.0.insert(f.key.0, instance.live.clone());
            }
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

type SolverMarkers = (
    Has<HumanCloth>,
    Has<HumanSoftBody>,
    &'static HumanSimulationSupport,
    Option<&'static HumanSimulationSettings>,
);

/// Only live solvers consume hidden CPU meshes. Cloth reads the tunic and Jelly
/// reads the body.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct SolverNeeds<'w, 's> {
    available: Option<Res<'w, RenderAvailable>>,
    roots: Query<'w, 's, SolverMarkers>,
    displays: Query<'w, 's, &'static crate::lod::pose::Display>,
    parts: Query<'w, 's, (&'static crate::HumanPart, Has<Tunic>)>,
}

impl SolverNeeds<'_, '_> {
    pub fn physics(&self, root: Entity) -> bool {
        if self.displays.get(root).is_ok_and(|d| d.suspended()) {
            return false;
        }
        self.roots
            .get(root)
            .is_ok_and(|(cloth, soft, support, settings)| {
                ((cloth && support.cloth.is_ok()) || (soft && support.jelly.is_ok()))
                    && settings.is_none_or(|s| s.enabled)
            })
    }

    pub fn requires(&self, root: Entity, surface: Entity) -> bool {
        if self.displays.get(root).is_ok_and(|d| d.suspended()) {
            return false;
        }
        if !self.available.as_ref().is_some_and(|a| a.0) {
            return false;
        }
        let Ok((cloth, soft, support, settings)) = self.roots.get(root) else {
            return false;
        };
        if settings.is_some_and(|s| !s.enabled) {
            return false;
        }
        let cloth = cloth && support.cloth.is_ok();
        let soft = soft && support.jelly.is_ok();
        self.parts.get(surface).is_ok_and(|(part, tunic)| {
            (soft && *part == crate::HumanPart::Body) || (cloth && tunic)
        })
    }
}

#[cfg(test)]
mod acceptance;

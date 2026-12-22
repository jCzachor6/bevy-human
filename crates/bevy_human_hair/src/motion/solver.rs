//! The fixed steps of the moving hair on the GPU. Each actor has its own buffers. The rest
//! data is on the GPU once for all actors with the same [`HairRig`].
use super::{
    HairMotionStatus,
    rig::{self, HairRig, skin_matrix, turn},
};
use crate::HairFrame;
use bevy::{
    math::Vec4,
    prelude::*,
    render::{
        mesh::{RenderMesh, allocator::MeshAllocator},
        render_asset::RenderAssets,
        render_resource::{
            BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
            BindGroupLayoutEntry, BindingResource, BindingType, Buffer, BufferBinding,
            BufferBindingType, BufferDescriptor, BufferId, BufferInitDescriptor, BufferUsages,
            CachedComputePipelineId, CachedPipelineState, CommandEncoder, ComputePassDescriptor,
            ComputePipeline, ComputePipelineDescriptor, MapMode, PipelineCache, ShaderStages,
            ShaderType,
            encase::{DynamicUniformBuffer, StorageBuffer, internal::WriteInto},
        },
        renderer::{RenderDevice, RenderQueue},
    },
    shader::ShaderCacheError,
};
use human_core::{Mat4, Quat, Vec3};
use std::{
    collections::HashMap,
    num::NonZeroU64,
    sync::{
        Arc, Weak,
        atomic::{AtomicU8, Ordering},
    },
};

/// The length of a step, in seconds.
const STEP: f64 = 1.0 / 120.0;
/// The most steps in a frame. The head carries the hair through the time beyond them.
const MOST_STEPS: usize = 8;
/// The hair starts again after a longer frame, in seconds.
const LONGEST: f64 = 0.25;

/// The time of one actor between two steps.
#[derive(Default)]
struct Clock {
    /// The time since the last step.
    left: f64,
}

/// The steps of one frame between the pose of the last step and the pose of the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Steps {
    count: usize,
    /// Where the first step begins, and the length of each, as shares of the way between
    /// the two poses.
    begin: f32,
    each: f32,
    /// How far the frame is past the last step, as a share of a step.
    blend: f32,
}

impl Steps {
    fn end(&self) -> f32 {
        self.begin + self.each * self.count as f32
    }
}

impl Clock {
    /// `None` after an interruption that no motion can bridge.
    fn advance(&mut self, delta: f64) -> Option<Steps> {
        if !(0.0..=LONGEST).contains(&delta) {
            return None;
        }
        let time = self.left + delta;
        // A frame of exactly two steps has two steps, whatever its last digit is.
        let due = (time / STEP + 1e-4).floor() as usize;
        let count = due.min(MOST_STEPS);
        self.left = (time - due as f64 * STEP).max(0.0);
        let share = |steps: usize| (steps as f64 * STEP / time.max(STEP * 1e-3)).min(1.0) as f32;
        Some(Steps {
            count,
            begin: share(due - count),
            each: share(1),
            blend: (self.left / STEP).min(1.0) as f32,
        })
    }
}

/// The values that a step reads. The shader has the same structure.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Step {
    root: Vec4,
    shift: Vec3,
    reached: f32,
    unit: f32,
    start: u32,
    head: u32,
    side: u32,
    wind: Vec3,
    time: f32,
    begin: f32,
    end: f32,
    delta: f32,
    blend: f32,
    center: Vec3,
    width: f32,
    low: f32,
    scale: f32,
    reach: f32,
    chains: u32,
    nodes: u32,
    points: u32,
    vertices: u32,
    stride: u32,
    position: u32,
    normal: u32,
    tangent: u32,
}

/// The rows of a skin matrix, and its turn.
#[derive(Clone, Copy, Debug, ShaderType)]
struct Pose {
    rows: [Vec4; 3],
    turn: Vec4,
}

impl Pose {
    fn new(m: &Mat4) -> Self {
        Self {
            rows: [m.row(0), m.row(1), m.row(2)],
            turn: turn(m).into(),
        }
    }

    fn mix(&self, other: &Self, t: f32) -> Self {
        let turned = Quat::from_vec4(self.turn).lerp(Quat::from_vec4(other.turn), t);
        Self {
            rows: std::array::from_fn(|i| self.rows[i].lerp(other.rows[i], t)),
            turn: turned.into(),
        }
    }

    fn moved(mut self, by: Vec3) -> Self {
        for (row, by) in self.rows.iter_mut().zip(by.to_array()) {
            row.w += by;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, ShaderType)]
struct Anchor {
    before: Pose,
    now: Pose,
    shown: Pose,
}

#[derive(Clone, Copy, Debug, ShaderType)]
struct Point {
    place: Vec4,
    normal: Vec4,
}

#[derive(Clone, Copy, Debug, ShaderType)]
struct State {
    place: Vec4,
    last: Vec4,
    speed: Vec4,
}

/// The bindings of the shader.
mod slot {
    pub const STEP: u32 = 0;
    pub const CHAINS: u32 = 1;
    pub const NODES: u32 = 2;
    pub const SKULL: u32 = 3;
    pub const TIES: u32 = 4;
    pub const REST: u32 = 5;
    pub const ANCHORS: u32 = 6;
    pub const SKIN: u32 = 7;
    pub const BODY: u32 = 8;
    pub const LINKS: u32 = 9;
    pub const STATE: u32 = 10;
    pub const SHOWN: u32 = 11;
    pub const VERTICES: u32 = 12;
    pub const FAULT: u32 = 13;
    pub const LIVE: u32 = 14;
    pub const MOVED: u32 = 15;

    pub fn written(slot: u32) -> bool {
        (SKIN..=FAULT).contains(&slot)
    }
}

/// The passes of the shader and what each of them binds. No pass has more than eight storage
/// buffers, the least that every device has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Surface,
    Follow,
    Link,
    Solve,
    Show,
    Dress,
}

impl Pass {
    const ALL: [Self; 6] = [
        Self::Surface,
        Self::Follow,
        Self::Link,
        Self::Solve,
        Self::Show,
        Self::Dress,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Surface => "surface",
            Self::Follow => "follow",
            Self::Link => "link",
            Self::Solve => "solve",
            Self::Show => "show",
            Self::Dress => "dress",
        }
    }

    fn slots(self) -> &'static [u32] {
        use slot::*;
        match self {
            Self::Surface => &[SKIN, LIVE, MOVED],
            Self::Follow => &[STEP, SKIN, BODY],
            Self::Link => &[STEP, CHAINS, NODES, ANCHORS, LINKS, STATE],
            Self::Solve => &[
                STEP, CHAINS, NODES, SKULL, ANCHORS, BODY, LINKS, STATE, FAULT,
            ],
            Self::Show => &[STEP, CHAINS, NODES, ANCHORS, STATE, SHOWN],
            Self::Dress => &[STEP, TIES, REST, ANCHORS, SHOWN, VERTICES],
        }
    }

    fn layout(self) -> BindGroupLayoutDescriptor {
        let entries = self
            .slots()
            .iter()
            .map(|&binding| BindGroupLayoutEntry {
                binding,
                visibility: ShaderStages::COMPUTE,
                ty: if binding == slot::STEP {
                    BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: Some(Step::min_size()),
                    }
                } else {
                    BindingType::Buffer {
                        ty: BufferBindingType::Storage {
                            read_only: !slot::written(binding),
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    }
                },
                count: None,
            })
            .collect::<Vec<_>>();
        BindGroupLayoutDescriptor::new(self.name(), &entries)
    }
}

struct Pipelines([(BindGroupLayoutDescriptor, CachedComputePipelineId); 6]);

impl Pipelines {
    fn new(cache: &PipelineCache, shader: &Handle<Shader>) -> Self {
        Self(Pass::ALL.map(|pass| {
            let layout = pass.layout();
            let id = cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(format!("hair {}", pass.name()).into()),
                layout: vec![layout.clone()],
                shader: shader.clone(),
                entry_point: Some(pass.name().into()),
                ..default()
            });
            (layout, id)
        }))
    }

    /// All pipelines, `None` while one of them is not ready.
    fn ready<'a>(
        &self,
        cache: &'a PipelineCache,
    ) -> Result<Option<[&'a ComputePipeline; 6]>, String> {
        let mut ready = Vec::with_capacity(6);
        for (_, id) in &self.0 {
            match cache.get_compute_pipeline_state(*id) {
                CachedPipelineState::Err(
                    ShaderCacheError::ShaderNotLoaded(_)
                    | ShaderCacheError::ShaderImportNotYetAvailable,
                ) => return Ok(None),
                CachedPipelineState::Err(error) => {
                    return Err(format!("the hair solver does not compile: {error}"));
                }
                _ => match cache.get_compute_pipeline(*id) {
                    Some(pipeline) => ready.push(pipeline),
                    None => return Ok(None),
                },
            }
        }
        Ok(ready.try_into().ok())
    }
}

fn bytes<T: ShaderType + WriteInto>(value: &T) -> Vec<u8> {
    let mut buffer = StorageBuffer::new(Vec::new());
    buffer.write(value).expect("a vector grows");
    buffer.into_inner()
}

/// A buffer with these bytes. A binding cannot be empty.
fn filled(
    device: &RenderDevice,
    label: &str,
    mut contents: Vec<u8>,
    usage: BufferUsages,
) -> Buffer {
    contents.resize(contents.len().max(16), 0);
    device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some(label),
        contents: &contents,
        usage: usage | BufferUsages::STORAGE,
    })
}

fn empty(device: &RenderDevice, label: &str, size: u64, usage: BufferUsages) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: usage | BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

/// The rest data on the GPU.
struct Shared {
    /// The buffers in the order of their bindings, from [`slot::CHAINS`] to [`slot::REST`].
    buffers: [Buffer; 5],
    /// The state of a start.
    state: Buffer,
}

impl Shared {
    fn new(device: &RenderDevice, rig: &HairRig) -> Self {
        let none = BufferUsages::empty();
        let state = rig
            .nodes
            .iter()
            .map(|n| State {
                place: n.place.extend(1.0),
                last: n.place.extend(0.0),
                speed: Vec4::ZERO,
            })
            .collect::<Vec<_>>();
        Self {
            buffers: [
                filled(device, "hair chains", bytes(&rig.chains), none),
                filled(device, "hair nodes", bytes(&rig.nodes), none),
                filled(
                    device,
                    "head map",
                    bytes(&rig.contact.skull().0.to_vec()),
                    none,
                ),
                filled(device, "hair bindings", bytes(&rig.bindings), none),
                filled(device, "hair rest vertices", rig.rest(), none),
            ],
            state: filled(
                device,
                "hair rest state",
                bytes(&state),
                BufferUsages::COPY_SRC,
            ),
        }
    }
}

/// A surface of the dressed body that another solver moves on the GPU, in the space of the
/// root. Its vertices are those of the surface in [`super::HairBody::surfaces`].
#[derive(Clone, Debug)]
pub struct HairLiveSurface {
    /// The place of the surface in [`super::HairBody::surfaces`].
    pub surface: u32,
    /// The vertices of this frame. The hair only reads them.
    pub vertices: Buffer,
    /// The length of a vertex, and where its position and its normal begin, in words of four
    /// bytes.
    pub stride: u32,
    pub position: u32,
    pub normal: u32,
}

/// The moving hair of one actor.
struct Actor {
    rig: Arc<HairRig>,
    shared: Arc<Shared>,
    clock: Clock,
    /// The value of [`HairFrame::start`] of the current start, and its count.
    start: Option<u64>,
    steps: u64,
    starts: u64,
    /// The steps since the start.
    since: u64,
    /// The poses of the anchors at the last step, and the root then.
    before: Vec<Pose>,
    root: Root,
    /// How far the last steps came between the poses of their frame.
    reached: f32,
    uniforms: Buffer,
    anchors: Buffer,
    skin: Buffer,
    state: Buffer,
    vertices: Buffer,
    fault: Buffer,
    readback: Buffer,
    health: Arc<AtomicU8>,
    groups: [BindGroup; 5],
    live: Vec<(u32, BufferId, BindGroup, u32)>,
}

/// The place of an actor in the world: a turn, one scale and a translation.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Root {
    turn: Quat,
    scale: f32,
    place: Vec3,
}

impl Root {
    fn new(m: &Mat4) -> Option<Self> {
        let axes = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate());
        let scale = axes[0].length();
        let even = axes
            .iter()
            .all(|a| (a.length() - scale).abs() < 1e-3 * scale)
            && axes[0].dot(axes[1]).abs() < 1e-3 * scale * scale
            && axes[0].cross(axes[1]).dot(axes[2]) > 0.0;
        (m.is_finite() && scale > 1e-4 && even).then(|| Self {
            turn: turn(m),
            scale,
            place: m.w_axis.truncate(),
        })
    }
}

/// Everything that a frame of the solver needs from the renderer.
pub(super) struct Gpu<'a> {
    pub device: &'a RenderDevice,
    pub queue: &'a RenderQueue,
    pub cache: &'a PipelineCache,
    pub meshes: &'a RenderAssets<RenderMesh>,
    pub allocator: &'a MeshAllocator,
}

/// One actor in one frame.
#[derive(Clone)]
pub(super) struct Input {
    pub entity: Entity,
    pub actor: Entity,
    pub rig: Arc<HairRig>,
    pub mesh: AssetId<Mesh>,
    pub frame: HairFrame,
}

/// The solver of all actors.
#[derive(Resource)]
pub(super) struct Solver {
    shader: Handle<Shader>,
    pipelines: Option<Pipelines>,
    shared: Vec<(Weak<HairRig>, Weak<Shared>)>,
    actors: HashMap<Entity, Actor>,
}

impl Solver {
    pub fn new(shader: Handle<Shader>) -> Self {
        Self {
            shader,
            pipelines: None,
            shared: Vec::new(),
            actors: HashMap::new(),
        }
    }

    /// Release the buffers of the actors that are no longer among the inputs.
    pub fn retain(&mut self, inputs: &[Input]) {
        self.actors.retain(|entity, actor| {
            let same = |i: &Input| i.entity == *entity && Arc::ptr_eq(&i.rig, &actor.rig);
            inputs.iter().any(same)
        });
        self.shared.retain(|(_, shared)| shared.strong_count() > 0);
    }

    pub fn release(&mut self, entity: Entity) {
        self.actors.remove(&entity);
    }

    fn shared(&mut self, device: &RenderDevice, rig: &Arc<HairRig>) -> Arc<Shared> {
        let known = self.shared.iter().find_map(|(of, shared)| {
            let same = of.as_ptr() == Arc::as_ptr(rig);
            same.then(|| shared.upgrade()).flatten()
        });
        known.unwrap_or_else(|| {
            let shared = Arc::new(Shared::new(device, rig));
            let entry = (Arc::downgrade(rig), Arc::downgrade(&shared));
            self.shared.push(entry);
            shared
        })
    }

    /// Advance the hair of one actor to its frame and write its mesh.
    pub fn advance(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        input: &Input,
        live: &[HairLiveSurface],
    ) -> Result<HairMotionStatus, String> {
        let pipelines = self
            .pipelines
            .get_or_insert_with(|| Pipelines::new(gpu.cache, &self.shader));
        let layouts = pipelines.0.each_ref().map(|(layout, _)| layout.clone());
        let Some(pipelines) = pipelines.ready(gpu.cache)? else {
            return Ok(HairMotionStatus::Pending);
        };
        let layouts = layouts.map(|l| gpu.cache.get_bind_group_layout(&l));
        let (Some(mesh), Some(slice)) = (
            gpu.meshes.get(input.mesh),
            gpu.allocator.mesh_vertex_slice(&input.mesh),
        ) else {
            return Ok(HairMotionStatus::Pending);
        };
        let rig = &input.rig;
        let stride = u64::from(rig.words.stride) * 4;
        let size = rig.bindings.len() as u64 * stride;
        if mesh.layout.0.layout().array_stride != stride || slice.range.len() != rig.bindings.len()
        {
            return Err("the mesh is not the mesh of its hair".into());
        }
        if !self.actors.contains_key(&input.entity) {
            let shared = self.shared(gpu.device, rig);
            let actor = Actor::new(gpu.device, rig.clone(), shared, &layouts)?;
            self.actors.insert(input.entity, actor);
        }
        let actor = self.actors.get_mut(&input.entity).expect("inserted above");
        actor.check_health(encoder)?;
        let offsets = actor.update(gpu, encoder, &input.frame)?;
        actor.bind_live(gpu.device, &layouts[0], live);
        actor.dispatch(encoder, &pipelines, &offsets);
        let start = u64::from(slice.range.start) * stride;
        encoder.copy_buffer_to_buffer(&actor.vertices, 0, slice.buffer, start, size);
        Ok(HairMotionStatus::Simulated {
            steps: actor.steps,
            starts: actor.starts,
        })
    }
}

impl Actor {
    fn new(
        device: &RenderDevice,
        rig: Arc<HairRig>,
        shared: Arc<Shared>,
        layouts: &[BindGroupLayout; 6],
    ) -> Result<Self, String> {
        let limits = device.limits();
        let vertices = rig.bindings.len() as u64 * u64::from(rig.words.stride) * 4;
        if vertices > limits.max_storage_buffer_binding_size
            || limits.max_storage_buffers_per_shader_stage < 8
        {
            return Err("the device has too little storage for moving hair".into());
        }
        let none = BufferUsages::empty();
        let (write, read) = (BufferUsages::COPY_DST, BufferUsages::COPY_SRC);
        let align = u64::from(limits.min_uniform_buffer_offset_alignment);
        let slots = MOST_STEPS as u64 * Step::min_size().get().next_multiple_of(align);
        let uniforms = device.create_buffer(&BufferDescriptor {
            label: Some("hair steps"),
            size: slots,
            usage: BufferUsages::UNIFORM | write,
            mapped_at_creation: false,
        });
        let nodes = rig.nodes.len() as u64;
        let points = rig.samples.len() as u64;
        let sized = |label, count: u64, one: NonZeroU64, usage| {
            empty(device, label, count * one.get(), usage)
        };
        let anchors = sized(
            "hair anchors",
            rig.anchors.len() as u64,
            Anchor::min_size(),
            write,
        );
        let skin = sized("hair contact points", points, Point::min_size(), write);
        let body = empty(
            device,
            "hair body",
            points * 2 * Point::min_size().get(),
            none,
        );
        let links = empty(device, "hair links", nodes * 16, none);
        let state = sized("hair state", nodes, State::min_size(), write);
        let shown = empty(device, "hair nodes shown", nodes * 32, none);
        let out = empty(device, "hair vertices", vertices, read);
        let fault = empty(device, "hair fault", 16, read);
        let buffers = |binding: u32| -> &Buffer {
            match binding {
                slot::CHAINS..=slot::REST => &shared.buffers[(binding - 1) as usize],
                slot::ANCHORS => &anchors,
                slot::SKIN => &skin,
                slot::BODY => &body,
                slot::LINKS => &links,
                slot::STATE => &state,
                slot::SHOWN => &shown,
                slot::VERTICES => &out,
                _ => &fault,
            }
        };
        let groups = std::array::from_fn(|i| {
            let pass = Pass::ALL[i + 1];
            let entries = pass
                .slots()
                .iter()
                .map(|&binding| BindGroupEntry {
                    binding,
                    resource: if binding == slot::STEP {
                        BindingResource::Buffer(BufferBinding {
                            buffer: &uniforms,
                            offset: 0,
                            size: Some(Step::min_size()),
                        })
                    } else {
                        buffers(binding).as_entire_binding()
                    },
                })
                .collect::<Vec<_>>();
            device.create_bind_group(pass.name(), &layouts[i + 1], &entries)
        });
        let readback = device.create_buffer(&BufferDescriptor {
            label: Some("hair fault readback"),
            size: 4,
            usage: BufferUsages::MAP_READ | write,
            mapped_at_creation: false,
        });
        Ok(Self {
            shared,
            clock: Clock::default(),
            start: None,
            steps: 0,
            starts: 0,
            since: 0,
            before: Vec::new(),
            root: Root {
                turn: Quat::IDENTITY,
                scale: 1.0,
                place: Vec3::ZERO,
            },
            reached: 0.0,
            uniforms,
            anchors,
            skin,
            state,
            vertices: out,
            fault,
            readback,
            health: Arc::default(),
            groups,
            live: Vec::new(),
            rig,
        })
    }

    /// Take the pose of a frame, write the values of its steps and give their offsets.
    fn update(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        frame: &HairFrame,
    ) -> Result<Vec<u32>, String> {
        let rig = self.rig.clone();
        let root = Root::new(&frame.root).ok_or("moving hair needs one scale on all axes")?;
        let poses = rig
            .anchors
            .iter()
            .map(|weights| skin_matrix(weights, &frame.joints))
            .collect::<Option<Vec<_>>>()
            .filter(|all| all.iter().all(Mat4::is_finite))
            .ok_or("the pose of the hair is not finite")?;
        // The place of the root now is the origin of the solver, so a step far from the
        // origin of the world is as exact as a step near it.
        let turned = Mat4::from_quat(root.turn);
        let now = poses.iter().map(|m| Pose::new(&(turned * *m)));
        let now = now.collect::<Vec<_>>();
        let steps = self.clock.advance(f64::from(frame.delta));
        // The state is in units of the actor, so a root that grows needs no new start.
        let same = self.start == Some(frame.start);
        let (steps, started) = match steps.filter(|_| same) {
            Some(steps) => (steps, false),
            None => {
                self.start = Some(frame.start);
                self.starts += 1;
                self.since = 0;
                self.clock = Clock::default();
                self.before.clone_from(&now);
                self.root = root;
                self.reached = 0.0;
                let size = self.state.size();
                encoder.copy_buffer_to_buffer(&self.shared.state, 0, &self.state, 0, size);
                // The first steps stand still in the new pose. They take the hair out of the
                // body and the garments before a view shows it.
                let still = Steps {
                    count: MOST_STEPS,
                    begin: 0.0,
                    each: 0.0,
                    blend: 0.0,
                };
                (still, true)
            }
        };
        let shift = (self.root.place - root.place) / root.scale;
        for pose in &mut self.before {
            *pose = pose.moved(shift);
        }
        let anchors = (self.before.iter().zip(&now))
            .zip(&poses)
            .map(|((before, now), shown)| Anchor {
                before: *before,
                now: *now,
                shown: Pose::new(shown),
            })
            .collect::<Vec<_>>();
        gpu.queue.write_buffer(&self.anchors, 0, &bytes(&anchors));
        gpu.queue
            .write_buffer(&self.skin, 0, &bytes(&rig.skinned(&frame.joints)));

        let (skull, side, low, scale) = rig.contact.skull();
        debug_assert_eq!(skull.len(), side * side);
        let unit = root.scale.recip();
        let common = Step {
            root: root.turn.into(),
            shift,
            reached: self.reached,
            unit,
            start: started.into(),
            head: rig.head,
            side: side as u32,
            wind: frame.wind * unit,
            delta: STEP as f32,
            blend: steps.blend,
            center: rig.contact.center,
            width: rig.contact.width,
            low,
            scale,
            reach: rig.reach,
            chains: rig.chains.len() as u32,
            nodes: rig.nodes.len() as u32,
            points: rig.samples.len() as u32,
            vertices: rig.bindings.len() as u32,
            stride: rig.words.stride,
            position: rig.words.position,
            normal: rig.words.normal,
            tangent: rig.words.tangent,
            ..default()
        };
        let align = u64::from(gpu.device.limits().min_uniform_buffer_offset_alignment);
        let mut uniforms = DynamicUniformBuffer::new_with_alignment(Vec::new(), align);
        let mut offsets = Vec::with_capacity(steps.count.max(1));
        for k in 0..steps.count.max(1) {
            let step = Step {
                // The waves of the wind repeat after a long time.
                time: ((self.since + k as u64) as f64 * STEP).rem_euclid(3600.0) as f32,
                begin: steps.begin + steps.each * k as f32,
                end: steps.begin + steps.each * (k + 1) as f32,
                ..common
            };
            offsets.push(uniforms.write(&step).expect("a vector grows") as u32);
        }
        gpu.queue
            .write_buffer(&self.uniforms, 0, &uniforms.into_inner());

        self.reached = steps.end();
        for (before, now) in self.before.iter_mut().zip(&now) {
            *before = before.mix(now, self.reached);
        }
        self.root = root;
        self.steps += steps.count as u64;
        self.since += steps.count as u64;
        offsets.truncate(steps.count);
        Ok(offsets)
    }

    /// Bind the surfaces that another solver moves in this frame.
    fn bind_live(
        &mut self,
        device: &RenderDevice,
        layout: &BindGroupLayout,
        live: &[HairLiveSurface],
    ) {
        self.live.retain(|(surface, id, ..)| {
            let same = |s: &HairLiveSurface| s.surface == *surface && s.vertices.id() == *id;
            live.iter().any(same)
        });
        for surface in live {
            let known = |(of, ..): &(u32, _, _, _)| *of == surface.surface;
            if self.live.iter().any(known) {
                continue;
            }
            let samples = self.rig.samples.iter().enumerate();
            let pairs = samples
                .filter(|(_, s)| s.surface == surface.surface)
                .map(|(i, s)| UVec4::new(i as u32, s.vertex, 0, 0));
            let mut words = vec![UVec4::ZERO];
            words.extend(pairs);
            let count = words.len() as u32 - 1;
            if count == 0 {
                continue;
            }
            words[0] = UVec4::new(count, surface.stride, surface.position, surface.normal);
            let map = filled(
                device,
                "live contact points",
                bytes(&words),
                BufferUsages::empty(),
            );
            let entry = |binding, buffer: &Buffer| (binding, buffer.clone());
            let buffers = [
                entry(slot::SKIN, &self.skin),
                entry(slot::LIVE, &map),
                entry(slot::MOVED, &surface.vertices),
            ];
            let entries = buffers.each_ref().map(|(binding, buffer)| BindGroupEntry {
                binding: *binding,
                resource: buffer.as_entire_binding(),
            });
            let group = device.create_bind_group(Pass::Surface.name(), layout, &entries);
            self.live
                .push((surface.surface, surface.vertices.id(), group, count));
        }
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipelines: &[&ComputePipeline; 6],
        steps: &[u32],
    ) {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("hair motion"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipelines[0]);
        for (_, _, group, count) in &self.live {
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }
        let mut run = |which: Pass, count: usize, size: u32, offset: u32| {
            let i = which as usize;
            pass.set_pipeline(pipelines[i]);
            pass.set_bind_group(0, &self.groups[i - 1], &[offset]);
            pass.dispatch_workgroups((count as u32).div_ceil(size), 1, 1);
        };
        let rig = &self.rig;
        run(Pass::Follow, rig.samples.len(), 64, 0);
        for &offset in steps {
            run(Pass::Link, rig.nodes.len(), 64, offset);
            run(Pass::Solve, rig.chains.len(), 16, offset);
        }
        run(Pass::Show, rig.chains.len(), 16, 0);
        run(Pass::Dress, rig.bindings.len(), 64, 0);
    }

    /// Look at the fault flag of an earlier frame, and ask for the current one.
    fn check_health(&mut self, encoder: &mut CommandEncoder) -> Result<(), String> {
        const WAITING: u8 = 1;
        match self.health.load(Ordering::Acquire) {
            0 => {}
            WAITING => return Ok(()),
            2 => return Err("the hair solver gave a place that is not finite".into()),
            _ => return Err("the state of the hair solver is not readable".into()),
        }
        self.health.store(WAITING, Ordering::Release);
        encoder.copy_buffer_to_buffer(&self.fault, 0, &self.readback, 0, 4);
        let (health, buffer) = (self.health.clone(), self.readback.clone());
        encoder.map_buffer_on_submit(&self.readback, MapMode::Read, 0..4, move |result| {
            let word = result.ok().and_then(|()| {
                let view = buffer.slice(..4).get_mapped_range().ok()?;
                Some(u32::from_le_bytes(view[..4].try_into().ok()?))
            });
            buffer.unmap();
            let state = word.map_or(3, |word| if word == 0 { 0 } else { 2 });
            health.store(state, Ordering::Release);
        });
        Ok(())
    }
}

impl HairRig {
    /// The points of the body for these skin matrices, in the space of the root.
    fn skinned(&self, joints: &[Mat4]) -> Vec<Point> {
        self.samples
            .iter()
            .map(|sample| {
                let m = skin_matrix(&sample.weights, joints).unwrap_or(Mat4::IDENTITY);
                Point {
                    place: m.transform_point3(sample.place).extend(1.0),
                    normal: m.transform_vector3(sample.normal).extend(0.0),
                }
            })
            .collect()
    }
}

const _: () = assert!(rig::MOST_NODES == 20);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_makes_whole_steps_and_keeps_the_rest() {
        let mut clock = Clock::default();
        for _ in 0..600 {
            let steps = clock.advance(1.0 / 60.0).unwrap();
            assert_eq!(steps.count, 2);
            assert!((steps.end() - 1.0).abs() < 1e-3, "{steps:?}");
        }
        // Slow and fast frames give the steps of their time.
        for rate in [24.0, 31.0, 75.0, 144.0, 500.0] {
            let mut clock = Clock::default();
            let frames = (rate * 10.0) as usize;
            let count: usize = (0..frames)
                .map(|_| {
                    let steps = clock.advance(1.0 / rate).unwrap();
                    assert!((0.0..=1.0).contains(&steps.blend));
                    assert!(steps.begin >= 0.0 && steps.end() <= 1.0 + 1e-5, "{steps:?}");
                    steps.count
                })
                .sum();
            assert!(count.abs_diff(1200) <= 1, "{rate}: {count}");
        }
    }

    #[test]
    fn a_pause_makes_no_step_and_a_long_frame_starts_again() {
        let mut clock = Clock::default();
        clock.advance(0.012).unwrap();
        let left = clock.left;
        for _ in 0..5 {
            let steps = clock.advance(0.0).unwrap();
            assert_eq!((steps.count, clock.left), (0, left));
        }
        // The head carries the hair through the time that the steps do not reach.
        let steps = clock.advance(0.2).unwrap();
        assert_eq!(steps.count, MOST_STEPS);
        assert!(steps.begin > 0.5 && steps.end() <= 1.0, "{steps:?}");
        assert!(clock.advance(0.3).is_none());
        assert!(clock.advance(-0.1).is_none());
        assert!(clock.advance(f64::NAN).is_none());
    }

    #[test]
    fn a_root_needs_one_scale() {
        let place = Vec3::new(3.0, 0.0, -2.0);
        let turned = Quat::from_rotation_y(0.7);
        let m = Mat4::from_scale_rotation_translation(Vec3::splat(1.3), turned, place);
        let root = Root::new(&m).unwrap();
        assert!((root.scale - 1.3).abs() < 1e-5 && root.place == place);
        assert!(root.turn.dot(turned).abs() > 0.999_99);
        for scale in [
            Vec3::new(1.0, 1.2, 1.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::ZERO,
        ] {
            let m = Mat4::from_scale_rotation_translation(scale, turned, place);
            assert_eq!(Root::new(&m), None, "{scale}");
        }
    }
}

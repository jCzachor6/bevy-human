//! The fixed steps of the moving garments on the GPU. Each actor has its own state. The rest data
//! is on the GPU once for all actors with the same [`ClothRig`].
use super::{
    limbs::{LimbPose, MOST_LIMBS, MOST_SOFT},
    rig::{ClothDress, ClothRig},
};
use bevy::{
    math::{Mat3, Vec4},
    prelude::*,
    render::{
        mesh::{RenderMesh, allocator::MeshAllocator},
        render_asset::RenderAssets,
        render_resource::{
            BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
            BindGroupLayoutEntry, BindingResource, BindingType, Buffer, BufferBinding,
            BufferBindingType, BufferDescriptor, BufferInitDescriptor, BufferUsages,
            CachedComputePipelineId, CachedPipelineState, CommandEncoder, ComputePass,
            ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor, MapMode,
            PipelineCache, ShaderStages, ShaderType,
            encase::{DynamicUniformBuffer, StorageBuffer, internal::WriteInto},
        },
        renderer::{RenderDevice, RenderQueue},
    },
    shader::ShaderCacheError,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Weak,
        atomic::{AtomicU8, Ordering},
    },
};

/// The length of a step, in seconds, and the parts that the solver divides it into.
const STEP: f64 = 1.0 / 120.0;
const PARTS: usize = 4;
/// How often each part gives the links their length. An even number: the places come back to
/// the first of two buffers.
const PULLS: usize = 4;
/// The most steps in a frame. The skin carries the cloth through the time beyond them.
const MOST_STEPS: usize = 8;
/// The steps in which a start carries the body from its rest pose into the pose of the frame.
const START_STEPS: usize = 24;
/// Then the body stands, and the cloth comes to rest before a view shows it. In the first steps the
/// air comes toward the body with this speed in meters per second, as if it had just walked up. It
/// lays back the panels of a cloak, which else can stand on an edge and fall over in view. In the
/// other steps the cloth hangs out.
const AIR_STEPS: usize = 100;
const AIR: f32 = 1.4;
const REST_STEPS: usize = 60;
/// The part of its speed that the cloth loses in a second meanwhile, beside the usual one, so that it
/// falls into its place and does not swing there.
const STILL: f32 = 6.0;
/// The cloth starts again after a longer frame, in seconds. A start can make a long frame itself, so
/// the next frames take no notice of it.
const LONGEST: f64 = 0.25;
pub(super) const YOUNG: u32 = 8;
/// The part of a change of the speed of the body that the cloth takes over at once. The clips
/// bob more than a walker does, and all of it would throw a skirt up to the waist.
const CARRIED: f32 = 0.4;

const LITTLE_STORAGE: &str = "the device has too little storage for moving cloth";

/// A pose for the cloth of one actor.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClothFrame {
    /// The skin matrix of each joint, in the space of the root.
    pub joints: Vec<Mat4>,
    /// The place of the root in the world. It has one scale.
    pub root: Mat4,
    /// The time since the last frame, in seconds. 0 in a pause.
    pub delta: f32,
    /// The velocity of the air in meters per second, in the world.
    pub wind: Vec3,
    /// The velocity of the root in meters per second, in the world. A start gives it to the cloth.
    pub speed: Vec3,
    /// The root jumped when this value changes. The cloth goes along as it is.
    pub jumps: u64,
    /// The cloth starts again from the pose of this frame when the value changes.
    pub start: u64,
}

/// What the solver did for an actor in its last frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Report {
    /// The solver or a mesh is not ready.
    Pending,
    Simulated {
        steps: u64,
        starts: u64,
    },
    Failed(String),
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
    /// Steps that follow no clock, spread over the way to the pose of the frame.
    fn spread(count: usize) -> Self {
        Self {
            count,
            begin: 0.0,
            each: 1.0 / count as f32,
            blend: 0.0,
        }
    }

    fn end(&self) -> f32 {
        self.begin + self.each * self.count as f32
    }
}

/// The time of one actor since its last step, in seconds.
#[derive(Default)]
struct Clock(f64);

/// Whether motion can bridge a frame of this length.
fn within(delta: f32) -> bool {
    (0.0..=LONGEST).contains(&f64::from(delta))
}

impl Clock {
    fn advance(&mut self, delta: f64) -> Steps {
        let time = self.0 + if delta > 0.0 { delta.min(LONGEST) } else { 0.0 };
        // A frame of exactly two steps has two steps, whatever its last digit is.
        let due = (time / STEP + 1e-4).floor() as usize;
        let count = due.min(MOST_STEPS);
        self.0 = (time - due as f64 * STEP).max(0.0);
        let share = |steps: usize| (steps as f64 * STEP / time.max(STEP * 1e-3)).min(1.0) as f32;
        Steps {
            count,
            begin: share(due - count),
            each: share(1),
            blend: (self.0 / STEP).min(1.0) as f32,
        }
    }
}

/// The values that a part of a step reads. The shader has the same structure.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Step {
    root: Vec4,
    turned: Vec4,
    rest_turn: Vec4,
    rest_place: Vec3,
    shift: Vec3,
    reached: f32,
    wind: Vec3,
    unit: f32,
    carry: Vec3,
    ride: Vec3,
    leave: Vec3,
    still: f32,
    begin: f32,
    end: f32,
    delta: f32,
    blend: f32,
    time: f32,
    start: u32,
    particles: u32,
    limbs: u32,
    last: u32,
    before: [LimbPose; MOST_LIMBS],
    after: [LimbPose; MOST_LIMBS],
    soft: [Vec4; MOST_SOFT],
}

/// The mesh of a garment, for the pass that writes its vertices.
#[derive(Clone, Copy, Debug, ShaderType)]
struct Dressing {
    vertices: u32,
    stride: u32,
    position: u32,
    normal: u32,
    tangent: u32,
    maps: u32,
}

/// The parts of the body in a frame, in the space of the root.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Body {
    limbs: [LimbPose; MOST_LIMBS],
    soft: [Vec4; MOST_SOFT],
}

/// The bindings of the shader.
mod slot {
    pub const STEP: u32 = 0;
    pub const PARTICLES: u32 = 1;
    pub const LINKS: u32 = 2;
    pub const SKINS: u32 = 3;
    pub const FABRICS: u32 = 4;
    pub const MAPS: u32 = 5;
    pub const JOINTS: u32 = 6;
    pub const GOALS: u32 = 7;
    pub const STATE: u32 = 8;
    pub const GUESS: u32 = 9;
    pub const NEXT: u32 = 10;
    pub const NEAR: u32 = 11;
    pub const SHOWN: u32 = 12;
    pub const FAULT: u32 = 13;
    pub const GARMENT: u32 = 14;
    pub const TIES: u32 = 15;
    pub const REST: u32 = 16;
    pub const VERTICES: u32 = 17;
    pub const BODY: u32 = 18;

    pub fn uniform(slot: u32) -> bool {
        matches!(slot, STEP | GARMENT | BODY)
    }

    pub fn written(slot: u32) -> bool {
        matches!(slot, GOALS | STATE | NEXT..=FAULT | VERTICES)
    }
}

/// The passes of the shader. No pass has more than eight storage buffers, the least that every
/// device has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    Skin,
    Begin,
    Track,
    Fall,
    Pull,
    Touch,
    Show,
    Turn,
    Dress,
}

impl Pass {
    const ALL: [Self; 9] = [
        Self::Skin,
        Self::Begin,
        Self::Track,
        Self::Fall,
        Self::Pull,
        Self::Touch,
        Self::Show,
        Self::Turn,
        Self::Dress,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Begin => "begin",
            Self::Track => "track",
            Self::Fall => "fall",
            Self::Pull => "pull",
            Self::Touch => "touch",
            Self::Show => "show",
            Self::Turn => "turn",
            Self::Dress => "dress",
        }
    }

    fn slots(self) -> &'static [u32] {
        use slot::*;
        match self {
            Self::Skin => &[STEP, PARTICLES, SKINS, JOINTS, GOALS, STATE],
            Self::Begin => &[STEP, PARTICLES, GOALS, STATE, NEAR],
            Self::Track => &[STEP, LINKS, STATE, NEAR],
            Self::Fall => &[STEP, PARTICLES, LINKS, FABRICS, GOALS, STATE, NEXT],
            Self::Pull => &[STEP, PARTICLES, LINKS, FABRICS, STATE, GUESS, NEXT, NEAR],
            Self::Touch => &[
                STEP, PARTICLES, LINKS, FABRICS, MAPS, GOALS, STATE, GUESS, FAULT,
            ],
            Self::Show => &[STEP, PARTICLES, GOALS, STATE, NEXT],
            Self::Turn => &[STEP, PARTICLES, LINKS, GOALS, STATE, GUESS, SHOWN],
            Self::Dress => &[
                PARTICLES, MAPS, JOINTS, NEAR, SHOWN, GARMENT, TIES, REST, VERTICES, BODY,
            ],
        }
    }

    fn layout(self) -> BindGroupLayoutDescriptor {
        let entries = self
            .slots()
            .iter()
            .map(|&binding| BindGroupLayoutEntry {
                binding,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: match binding {
                        _ if slot::uniform(binding) => BufferBindingType::Uniform,
                        _ => BufferBindingType::Storage {
                            read_only: !slot::written(binding),
                        },
                    },
                    has_dynamic_offset: binding == slot::STEP,
                    min_binding_size: match binding {
                        slot::STEP => Some(Step::min_size()),
                        _ => None,
                    },
                },
                count: None,
            })
            .collect::<Vec<_>>();
        BindGroupLayoutDescriptor::new(format!("cloth {}", self.name()), &entries)
    }
}

const PASSES: usize = Pass::ALL.len();

struct Pipelines([(BindGroupLayoutDescriptor, CachedComputePipelineId); PASSES]);

impl Pipelines {
    fn new(cache: &PipelineCache, shader: &Handle<Shader>) -> Self {
        Self(Pass::ALL.map(|pass| {
            let layout = pass.layout();
            let id = cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(format!("cloth {}", pass.name()).into()),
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
    ) -> Result<Option<[&'a ComputePipeline; PASSES]>, String> {
        let mut ready = Vec::with_capacity(PASSES);
        for (_, id) in &self.0 {
            match cache.get_compute_pipeline_state(*id) {
                CachedPipelineState::Err(
                    ShaderCacheError::ShaderNotLoaded(_)
                    | ShaderCacheError::ShaderImportNotYetAvailable,
                ) => return Ok(None),
                CachedPipelineState::Err(error) => {
                    return Err(format!("the cloth solver does not compile: {error}"));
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

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn filled(device: &RenderDevice, label: &str, contents: &[u8], usage: BufferUsages) -> Buffer {
    device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

/// The rest data of a rig on the GPU.
struct Shared {
    particles: Buffer,
    links: Buffer,
    skins: Buffer,
    fabrics: Buffer,
    maps: Buffer,
    /// How the vertices of each garment move.
    ties: Vec<Buffer>,
}

impl Shared {
    fn new(device: &RenderDevice, rig: &ClothRig) -> Self {
        let storage =
            |label: &str, contents: &[u8]| filled(device, label, contents, BufferUsages::STORAGE);
        let ties = rig.garments.iter();
        let ties = ties.map(|garment| storage("cloth ties", &words(&garment.ties)));
        Self {
            particles: storage("cloth particles", &bytes(&rig.particles)),
            links: storage("cloth links", &bytes(&rig.links)),
            skins: storage("cloth skins", &words(&rig.skins)),
            fabrics: storage("cloth fabrics", &bytes(&rig.fabrics)),
            maps: storage("cloth body", &words(&rig.maps)),
            ties: ties.collect(),
        }
    }
}

/// The meshes of one form on the GPU: the values of each garment, and its rest vertices.
struct SharedDress(Vec<[Buffer; 2]>);

impl SharedDress {
    fn new(device: &RenderDevice, dress: &ClothDress) -> Self {
        let garments = dress.meshes.iter().zip(&dress.rig.fabrics);
        let garments = garments.map(|((mesh, words), fabric)| {
            let dressing = Dressing {
                vertices: mesh.count_vertices() as u32,
                stride: words.stride,
                position: words.position,
                normal: words.normal,
                tangent: words.tangent.unwrap_or(u32::MAX),
                maps: fabric.maps,
            };
            let rest = mesh.create_packed_vertex_buffer_data();
            [
                filled(
                    device,
                    "cloth garment",
                    &bytes(&dressing),
                    BufferUsages::UNIFORM,
                ),
                filled(device, "cloth rest vertices", &rest, BufferUsages::STORAGE),
            ]
        });
        Self(garments.collect())
    }
}

/// The vertices of the garments of one actor in one form.
struct Dressed {
    dress: Arc<ClothDress>,
    /// Other actors find the rest vertices through this one.
    _shared: Arc<SharedDress>,
    vertices: Vec<Buffer>,
    groups: Vec<BindGroup>,
}

/// The moving garments of one actor.
struct Actor {
    rig: Arc<ClothRig>,
    /// Other actors find the rest data through this one.
    shared: Arc<Shared>,
    clock: Clock,
    /// The value of [`ClothFrame::start`] of the current start, and its count.
    start: Option<u64>,
    /// The last value of [`ClothFrame::jumps`].
    jumps: u64,
    steps: u64,
    starts: u64,
    /// The steps and the frames since the start.
    since: u64,
    frames: u32,
    /// The poses of the parts of the body at the last step, and the root then.
    before: Vec<LimbPose>,
    root: Root,
    /// The speed of the first part of the body in the last frame, in units per second.
    speed: Vec3,
    /// How far the last steps came between the poses of their frame.
    reached: f32,
    uniforms: Buffer,
    body: Buffer,
    joints: Buffer,
    near: Buffer,
    shown: Buffer,
    fault: Buffer,
    readback: Buffer,
    health: Arc<AtomicU8>,
    /// The groups of all passes but the last one. The two groups of a pull swap its buffers.
    groups: [BindGroup; PASSES - 1],
    swapped: BindGroup,
    /// The forms that a view draws now.
    dressed: Vec<Dressed>,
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

/// The turn of a matrix, without its scale and shear.
pub(super) fn turn(m: &Mat4) -> Quat {
    let x = m.x_axis.truncate().normalize_or(Vec3::X);
    let y = m.y_axis.truncate().reject_from_normalized(x);
    let y = y.normalize_or(x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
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
    pub actor: Entity,
    /// The forms that a view draws, with the mesh of each garment, which the solver writes. The one
    /// that stays comes first. All of them have the same rig.
    pub dresses: Vec<(Arc<ClothDress>, Vec<AssetId<Mesh>>)>,
    pub frame: ClothFrame,
}

impl Input {
    pub fn rig(&self) -> &Arc<ClothRig> {
        &self.dresses[0].0.rig
    }
}

/// The solver of all actors.
#[derive(Resource)]
pub(super) struct Solver {
    shader: Handle<Shader>,
    pipelines: Option<Pipelines>,
    shared: Vec<(Weak<ClothRig>, Weak<Shared>)>,
    dresses: Vec<(Weak<ClothDress>, Weak<SharedDress>)>,
    actors: HashMap<Entity, Actor>,
}

/// The buffers of some rest data: those that an actor has already, or new ones.
fn known<K, V>(
    list: &mut Vec<(Weak<K>, Weak<V>)>,
    key: &Arc<K>,
    make: impl FnOnce() -> V,
) -> Arc<V> {
    let known = list.iter().find_map(|(of, value)| {
        let same = of.as_ptr() == Arc::as_ptr(key);
        same.then(|| value.upgrade()).flatten()
    });
    known.unwrap_or_else(|| {
        let value = Arc::new(make());
        list.push((Arc::downgrade(key), Arc::downgrade(&value)));
        value
    })
}

impl Solver {
    pub fn new(shader: Handle<Shader>) -> Self {
        Self {
            shader,
            pipelines: None,
            shared: Vec::new(),
            dresses: Vec::new(),
            actors: HashMap::new(),
        }
    }

    /// Release the buffers of the actors that are no longer among the inputs.
    pub fn retain(&mut self, inputs: &[Input]) {
        self.actors.retain(|entity, actor| {
            let same = |i: &Input| i.actor == *entity && Arc::ptr_eq(i.rig(), &actor.rig);
            inputs.iter().any(same)
        });
        self.shared.retain(|(_, shared)| shared.strong_count() > 0);
        self.dresses.retain(|(_, shared)| shared.strong_count() > 0);
    }

    pub fn release(&mut self, entity: Entity) {
        self.actors.remove(&entity);
    }

    /// The moved vertices of each garment of an actor.
    #[cfg(any(test, feature = "hair-motion"))]
    pub fn vertices(&self, entity: Entity) -> &[Buffer] {
        let actor = self.actors.get(&entity);
        let first = actor.and_then(|actor| actor.dressed.first());
        first.map_or(&[], |dressed| &dressed.vertices)
    }

    /// Whether the shaders are compiled. The first call asks for them.
    pub fn ready(&mut self, cache: &PipelineCache) -> Result<bool, String> {
        let pipelines = self
            .pipelines
            .get_or_insert_with(|| Pipelines::new(cache, &self.shader));
        Ok(pipelines.ready(cache)?.is_some())
    }

    /// Advance the cloth of one actor to its frame and write its meshes. `left` are the starts that
    /// this frame has time for. A cloth that must start again waits for its turn, and goes on
    /// meanwhile. One that is new does not wait: a view draws it.
    pub fn advance(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        input: &Input,
        left: &mut usize,
    ) -> Result<Report, String> {
        let pipelines = self
            .pipelines
            .get_or_insert_with(|| Pipelines::new(gpu.cache, &self.shader));
        let layouts = pipelines.0.each_ref().map(|(layout, _)| layout.clone());
        let Some(pipelines) = pipelines.ready(gpu.cache)? else {
            return Ok(Report::Pending);
        };
        let layouts = layouts.map(|l| gpu.cache.get_bind_group_layout(&l));
        let rig = input.rig();
        let mut places = Vec::new();
        for (dress, meshes) in &input.dresses {
            for ((rest, words), id) in dress.meshes.iter().zip(meshes) {
                let (Some(mesh), Some(slice)) =
                    (gpu.meshes.get(*id), gpu.allocator.mesh_vertex_slice(id))
                else {
                    return Ok(Report::Pending);
                };
                let stride = u64::from(words.stride) * 4;
                let count = rest.count_vertices();
                if mesh.layout.0.layout().array_stride != stride || slice.range.len() != count {
                    return Err("the mesh is not the mesh of its garment".into());
                }
                let start = u64::from(slice.range.start) * stride;
                places.push((slice.buffer, start, count as u64 * stride));
            }
        }
        if !self.actors.contains_key(&input.actor) {
            let shared = known(&mut self.shared, rig, || Shared::new(gpu.device, rig));
            let actor = Actor::new(gpu.device, rig.clone(), shared, &layouts)?;
            self.actors.insert(input.actor, actor);
        }
        let actor = self.actors.get_mut(&input.actor).expect("inserted above");
        // The state goes on when the human changes its form.
        let mut before = std::mem::take(&mut actor.dressed);
        for (dress, _) in &input.dresses {
            let same = |old: &Dressed| Arc::ptr_eq(&old.dress, dress);
            let dressed = match before.iter().position(same) {
                Some(at) => before.swap_remove(at),
                None => {
                    let make = || SharedDress::new(gpu.device, dress);
                    let shared = known(&mut self.dresses, dress, make);
                    actor.wear(gpu.device, dress.clone(), shared, &layouts)?
                }
            };
            actor.dressed.push(dressed);
        }
        actor.check_health(encoder)?;
        let (offsets, started) = actor.update(gpu, &input.frame, *left > 0)?;
        *left = left.saturating_sub(started.into());
        actor.dispatch(encoder, &pipelines, &offsets, started);
        let vertices = actor.dressed.iter().flat_map(|dressed| &dressed.vertices);
        for (vertices, (buffer, start, size)) in vertices.zip(places) {
            encoder.copy_buffer_to_buffer(vertices, 0, buffer, start, size);
        }
        Ok(Report::Simulated {
            steps: actor.steps,
            starts: actor.starts,
        })
    }
}

impl Actor {
    fn new(
        device: &RenderDevice,
        rig: Arc<ClothRig>,
        shared: Arc<Shared>,
        layouts: &[BindGroupLayout; PASSES],
    ) -> Result<Self, String> {
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 8 {
            return Err(LITTLE_STORAGE.into());
        }
        let count = rig.particles.len() as u64;
        let empty = |label: &str, size: u64, usage: BufferUsages| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage: usage | BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let none = BufferUsages::empty();
        let align = u64::from(limits.min_uniform_buffer_offset_alignment);
        let part = Step::min_size().get().next_multiple_of(align);
        let uniforms = device.create_buffer(&BufferDescriptor {
            label: Some("cloth steps"),
            size: (START_STEPS * PARTS + 5) as u64 * part,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let body = device.create_buffer(&BufferDescriptor {
            label: Some("cloth body pose"),
            size: Body::min_size().get(),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let joints = empty(
            "cloth joints",
            rig.joints as u64 * 48,
            BufferUsages::COPY_DST,
        );
        let goals = empty("cloth goals", count * 64, none);
        let state = empty("cloth state", count * 80, none);
        let guesses = ["cloth guess", "cloth other guess"].map(|l| empty(l, count * 16, none));
        let near = empty("cloth contacts", count * 8, none);
        let shown = empty("cloth shown", count * 32, none);
        let fault = empty("cloth fault", 16, BufferUsages::COPY_SRC);
        let group = |pass: Pass, swap: bool| {
            let (from, to) = if swap { (1, 0) } else { (0, 1) };
            let steps = BindingResource::Buffer(BufferBinding {
                buffer: &uniforms,
                offset: 0,
                size: Some(Step::min_size()),
            });
            let buffer = |binding| match binding {
                slot::PARTICLES => &shared.particles,
                slot::LINKS => &shared.links,
                slot::SKINS => &shared.skins,
                slot::FABRICS => &shared.fabrics,
                slot::MAPS => &shared.maps,
                slot::JOINTS => &joints,
                slot::GOALS => &goals,
                slot::STATE => &state,
                slot::GUESS => &guesses[from],
                // The forces give the first guess.
                slot::NEXT if pass == Pass::Fall => &guesses[0],
                slot::NEXT => &guesses[to],
                slot::NEAR => &near,
                slot::SHOWN => &shown,
                _ => &fault,
            };
            let entries = pass.slots().iter().map(|&binding| BindGroupEntry {
                binding,
                resource: match binding {
                    slot::STEP => steps.clone(),
                    _ => buffer(binding).as_entire_binding(),
                },
            });
            let entries = entries.collect::<Vec<_>>();
            device.create_bind_group(pass.name(), &layouts[pass as usize], &entries)
        };
        // The turns come from what the pass before them wrote.
        let groups = std::array::from_fn(|i| {
            let pass = Pass::ALL[i];
            group(pass, pass == Pass::Turn)
        });
        let swapped = group(Pass::Pull, true);
        let readback = device.create_buffer(&BufferDescriptor {
            label: Some("cloth fault readback"),
            size: 4,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            clock: Clock::default(),
            start: None,
            jumps: 0,
            steps: 0,
            starts: 0,
            since: 0,
            frames: 0,
            before: Vec::new(),
            root: Root {
                turn: Quat::IDENTITY,
                scale: 1.0,
                place: Vec3::ZERO,
            },
            speed: Vec3::ZERO,
            reached: 0.0,
            uniforms,
            body,
            joints,
            near,
            shown,
            fault,
            readback,
            health: Arc::default(),
            groups,
            swapped,
            dressed: Vec::new(),
            shared,
            rig,
        })
    }

    /// The buffers for the meshes of a form.
    fn wear(
        &self,
        device: &RenderDevice,
        dress: Arc<ClothDress>,
        shared: Arc<SharedDress>,
        layouts: &[BindGroupLayout; PASSES],
    ) -> Result<Dressed, String> {
        let most = device.limits().max_storage_buffer_binding_size;
        let sizes = dress.meshes.iter();
        let sizes = sizes.map(|(mesh, _)| mesh.get_vertex_buffer_size() as u64);
        if sizes.clone().any(|size| size > most) {
            return Err(LITTLE_STORAGE.into());
        }
        let vertices = sizes.map(|size| {
            device.create_buffer(&BufferDescriptor {
                label: Some("cloth vertices"),
                size: size.max(16),
                usage: BufferUsages::COPY_SRC | BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        });
        let vertices = vertices.collect::<Vec<_>>();
        let garments = shared.0.iter().zip(&self.shared.ties).zip(&vertices);
        let groups = garments.map(|(([dressing, rest], ties), vertices)| {
            let buffer = |binding| match binding {
                slot::PARTICLES => &self.shared.particles,
                slot::MAPS => &self.shared.maps,
                slot::JOINTS => &self.joints,
                slot::NEAR => &self.near,
                slot::SHOWN => &self.shown,
                slot::BODY => &self.body,
                slot::GARMENT => dressing,
                slot::TIES => ties,
                slot::REST => rest,
                _ => vertices,
            };
            let entries = Pass::Dress.slots().iter().map(|&binding| BindGroupEntry {
                binding,
                resource: buffer(binding).as_entire_binding(),
            });
            let entries = entries.collect::<Vec<_>>();
            let layout = &layouts[Pass::Dress as usize];
            device.create_bind_group(Pass::Dress.name(), layout, &entries)
        });
        Ok(Dressed {
            groups: groups.collect(),
            dress,
            _shared: shared,
            vertices,
        })
    }

    /// Take the pose of a frame, write the values of all parts of its steps and give their
    /// offsets. Also tells whether the cloth starts again.
    fn update(
        &mut self,
        gpu: &Gpu,
        frame: &ClothFrame,
        may_start: bool,
    ) -> Result<(Vec<u32>, bool), String> {
        let rig = self.rig.clone();
        let root = Root::new(&frame.root).ok_or("moving cloth needs one scale on all axes")?;
        if frame.joints.len() != rig.joints || !frame.joints.iter().all(Mat4::is_finite) {
            return Err("the pose of the cloth is not finite".into());
        }
        // The place of the root now is the origin of the solver, so a step far from the
        // origin of the world is as exact as a step near it.
        let turned = Mat4::from_quat(root.turn);
        let now = rig
            .limbs
            .iter()
            .map(|limb| LimbPose::new(limb, &(turned * frame.joints[limb.joint as usize])))
            .collect::<Vec<_>>();
        // The state is in units of the actor, so a root that grows needs no new start.
        let long = !within(frame.delta);
        let due = self.start != Some(frame.start) || long && self.frames >= YOUNG;
        let started = self.start.is_none() || due && may_start;
        let steps = self.clock.advance(f64::from(frame.delta));
        // Without a start a jump of the root takes the cloth along as it is.
        let jumped = std::mem::replace(&mut self.jumps, frame.jumps) != frame.jumps;
        let mut jump = Quat::IDENTITY;
        if !started && (due || long || jumped) {
            jump = root.turn * self.root.turn.inverse();
            for pose in &mut self.before {
                *pose = pose.turned(jump);
            }
            self.speed = jump * self.speed;
            self.root = root;
        }
        let rest = rig.rest(&(turned * frame.joints[rig.hips()]));
        if started {
            self.start = Some(frame.start);
            self.starts += 1;
            self.since = 0;
            self.frames = 0;
            let limbs = rig.limbs.iter();
            self.before = limbs.map(|limb| LimbPose::new(limb, &rest)).collect();
            self.root = root;
            self.speed = frame.speed / root.scale;
            self.reached = 0.0;
        }
        self.frames = self.frames.saturating_add(1);
        let steps = match started {
            true => {
                self.clock = Clock::default();
                Steps::spread(START_STEPS)
            }
            false => steps,
        };
        let shift = (self.root.place - root.place) / root.scale;
        for pose in &mut self.before {
            *pose = pose.moved(shift);
        }
        let rows = frame
            .joints
            .iter()
            .flat_map(|m| [m.row(0), m.row(1), m.row(2)]);
        let rows = rows
            .flat_map(|row| row.to_array())
            .flat_map(f32::to_le_bytes);
        gpu.queue
            .write_buffer(&self.joints, 0, &rows.collect::<Vec<_>>());

        let limbs = rig.limbs.iter();
        let limbs = limbs.map(|limb| LimbPose::new(limb, &frame.joints[limb.joint as usize]));
        let mut body = Body::default();
        for (pose, limb) in body.limbs.iter_mut().zip(limbs) {
            *pose = limb;
        }
        // A soft joint only moves away from the joint above it, so their matrices differ by this way.
        let mut soft = [Vec4::ZERO; MOST_SOFT];
        for ((of_body, soft), joints) in body.soft.iter_mut().zip(&mut soft).zip(&rig.soft) {
            let [joint, above] = joints.map(|i| frame.joints[i as usize].w_axis);
            let way = (joint - above).truncate();
            *of_body = way.extend(0.0);
            *soft = (root.turn * way).extend(0.0);
        }
        gpu.queue.write_buffer(&self.body, 0, &bytes(&body));

        // The cloth takes over a part of each jolt of the body.
        let mut carry = Vec3::ZERO;
        if steps.count > 0 && !started && !now.is_empty() {
            let time = STEP as f32 / steps.each;
            let speed = (now[0].origin - self.before[0].origin) / time;
            carry = (speed - self.speed) * CARRIED;
            self.speed = speed;
        }

        let unit = root.scale.recip();
        let ride = if started {
            frame.speed * unit
        } else {
            Vec3::ZERO
        };
        let common = Step {
            root: root.turn.into(),
            turned: jump.into(),
            rest_turn: turn(&rest).into(),
            rest_place: rest.w_axis.truncate(),
            shift,
            reached: self.reached,
            wind: frame.wind * unit,
            ride,
            unit,
            delta: (STEP / PARTS as f64) as f32,
            blend: steps.blend,
            start: started.into(),
            particles: rig.particles.len() as u32,
            limbs: rig.limbs.len() as u32,
            soft,
            ..default()
        };
        let align = u64::from(gpu.device.limits().min_uniform_buffer_offset_alignment);
        let mut uniforms = DynamicUniformBuffer::new_with_alignment(Vec::new(), align);
        let mut write = |step: &Step| uniforms.write(step).expect("a vector grows") as u32;
        let mut offsets = Vec::with_capacity(steps.count.max(1) * PARTS);
        let each = steps.each / PARTS as f32;
        for k in 0..(steps.count * PARTS).max(1) {
            let at = |k: usize| steps.begin + each * k as f32;
            let mut step = Step {
                // The waves of the wind repeat after a long time.
                time: ((self.since as f64 + k as f64 / PARTS as f64) * STEP).rem_euclid(3600.0)
                    as f32,
                begin: at(k),
                end: at(k + 1),
                last: (k % PARTS == PARTS - 1).into(),
                carry: if k == 0 { carry } else { Vec3::ZERO },
                ..common
            };
            for (i, (before, now)) in self.before.iter().zip(&now).enumerate() {
                step.before[i] = before.mix(now, step.begin);
                step.after[i] = before.mix(now, step.end);
            }
            offsets.push(write(&step));
        }
        offsets.truncate(steps.count * PARTS);
        let mut count = steps.count;
        if started {
            // The body stands in its pose now, and the cloth falls until it hangs still.
            let mut stands = Step {
                begin: 1.0,
                end: 1.0,
                start: 0,
                still: STILL,
                ..common
            };
            for (i, now) in now.iter().enumerate() {
                (stands.before[i], stands.after[i]) = (*now, *now);
            }
            // A human looks along its own Z axis.
            let ahead = ride + root.turn * Vec3::Z * (AIR * unit);
            for (steps, ride) in [(AIR_STEPS, ahead), (REST_STEPS, ride)] {
                stands.ride = ride;
                let [part, last] = [0, 1].map(|last| write(&Step { last, ..stands }));
                for _ in 0..steps {
                    offsets.extend((1..PARTS).map(|_| part).chain([last]));
                }
                count += steps;
            }
            let leaves = Step {
                last: 1,
                leave: ride,
                ..stands
            };
            offsets.pop();
            offsets.push(write(&leaves));
        }
        gpu.queue
            .write_buffer(&self.uniforms, 0, &uniforms.into_inner());
        self.reached = steps.end();
        for (before, now) in self.before.iter_mut().zip(&now) {
            *before = before.mix(now, self.reached);
        }
        self.root = root;
        self.steps += count as u64;
        self.since += count as u64;
        Ok((offsets, started))
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipelines: &[&ComputePipeline; PASSES],
        parts: &[u32],
        started: bool,
    ) {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("cloth motion"),
            timestamp_writes: None,
        });
        let count = (self.rig.particles.len() as u32).div_ceil(64);
        let run = |pass: &mut ComputePass, which: Pass, offset: u32| {
            pass.set_pipeline(pipelines[which as usize]);
            pass.set_bind_group(0, &self.groups[which as usize], &[offset]);
            pass.dispatch_workgroups(count, 1, 1);
        };
        run(&mut pass, Pass::Skin, 0);
        if started {
            run(&mut pass, Pass::Begin, 0);
        }
        for (k, &offset) in parts.iter().enumerate() {
            if k % PARTS == 0 && self.rig.garments.len() > 1 {
                run(&mut pass, Pass::Track, offset);
            }
            run(&mut pass, Pass::Fall, offset);
            pass.set_pipeline(pipelines[Pass::Pull as usize]);
            for pull in 0..PULLS {
                let group = if pull % 2 == 0 {
                    &self.groups[Pass::Pull as usize]
                } else {
                    &self.swapped
                };
                pass.set_bind_group(0, group, &[offset]);
                pass.dispatch_workgroups(count, 1, 1);
            }
            run(&mut pass, Pass::Touch, offset);
        }
        run(&mut pass, Pass::Show, 0);
        run(&mut pass, Pass::Turn, 0);
        pass.set_pipeline(pipelines[Pass::Dress as usize]);
        for dressed in &self.dressed {
            for ((mesh, _), group) in dressed.dress.meshes.iter().zip(&dressed.groups) {
                pass.set_bind_group(0, group, &[]);
                let count = mesh.count_vertices() as u32;
                pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
            }
        }
    }

    /// Look at the fault flag of an earlier frame, and ask for the current one.
    fn check_health(&mut self, encoder: &mut CommandEncoder) -> Result<(), String> {
        const WAITING: u8 = 1;
        match self.health.load(Ordering::Acquire) {
            0 => {}
            WAITING => return Ok(()),
            2 => return Err("the cloth solver gave a place that is not finite".into()),
            _ => return Err("the state of the cloth solver is not readable".into()),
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

const _: () = assert!(PULLS.is_multiple_of(2) && MOST_STEPS <= START_STEPS);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_frame_rate_gives_the_steps_of_its_time() {
        for rate in [24.0, 31.0, 60.0, 75.0, 144.0, 240.0, 500.0] {
            let mut clock = Clock::default();
            let frames = (rate * 10.0) as usize;
            let count: usize = (0..frames)
                .map(|_| {
                    let steps = clock.advance(1.0 / rate);
                    assert!((0.0..=1.0).contains(&steps.blend));
                    assert!(steps.begin >= 0.0 && steps.end() <= 1.0 + 1e-5, "{steps:?}");
                    steps.count
                })
                .sum();
            assert!(count.abs_diff(1200) <= 1, "{rate}: {count}");
        }
        // A pause makes no step. A long frame starts again.
        let mut clock = Clock::default();
        assert_eq!(clock.advance(0.0).count, 0);
        assert_eq!(clock.advance(0.2).count, MOST_STEPS);
        assert!(within(0.0) && within(0.2) && !within(0.3) && !within(f32::NAN));
    }

    #[test]
    fn the_shader_has_the_same_numbers() {
        let shader = include_str!("solver.wesl");
        for (name, value) in [
            ("LINKS", super::super::sheet::LINKS),
            ("LIMBS", MOST_LIMBS),
            ("SOFT_JOINTS", MOST_SOFT),
            ("SKIN", super::super::rig::SKIN),
            ("TIE", super::super::rig::TIE),
            ("TURNS", super::super::limbs::TURNS),
            ("CAP", super::super::limbs::CAP),
            ("SHAFT", super::super::limbs::SHAFT),
            ("ROWS", super::super::limbs::ROWS),
        ] {
            let line = format!("const {name}: u32 = {value}u;");
            assert!(shader.contains(&line), "{line}");
        }
        for (name, value) in [
            ("COVERS", super::super::rig::COVERS),
            ("RANGE", super::super::limbs::RANGE),
        ] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(shader.contains(&line), "{line}");
        }
    }
}

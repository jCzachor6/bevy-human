use super::{
    topology::{Rows, Topology},
    weights,
};
use bevy::prelude::*;
use bytemuck::{Pod, cast_slice};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};
use wgpu::{self as w, Buffer, BufferUsages as Usage, util::DeviceExt};

const STORAGE: Usage = Usage::STORAGE.union(Usage::COPY_DST).union(Usage::COPY_SRC);
const UNIFORM: Usage = Usage::UNIFORM.union(Usage::COPY_DST);
const CAP: u32 = 65_536;
// Match BUDGET in broad.wgsl.
const SAFE_RADIUS: f32 = 0.012;
pub(super) const DT: f64 = 1.0 / 300.0;
const ITERATIONS: usize = 5;
const MAX_CLOTH_STEPS: usize = 8;
const MAX_STEPS: usize = 16;

fn buffer<T: Pod>(d: &w::Device, label: &str, data: &[T], usage: Usage) -> Buffer {
    let bytes = cast_slice(data);
    d.create_buffer_init(&w::util::BufferInitDescriptor {
        label: Some(label),
        contents: if bytes.is_empty() { &[0; 16] } else { bytes },
        usage,
    })
}
fn alloc(d: &w::Device, label: &str, size: usize, usage: Usage) -> Buffer {
    d.create_buffer(&w::BufferDescriptor {
        label: Some(label),
        size: size.max(16) as u64,
        usage,
        mapped_at_creation: false,
    })
}

// Shader compilation and per-human allocations can fail independently of the renderer.
fn allocation_scopes(device: &w::Device) -> [w::ErrorScopeGuard; 3] {
    [
        w::ErrorFilter::Internal,
        w::ErrorFilter::OutOfMemory,
        w::ErrorFilter::Validation,
    ]
    .map(|filter| device.push_error_scope(filter))
}

fn check_allocation(scopes: [w::ErrorScopeGuard; 3]) -> Result<(), String> {
    let mut result = Ok(());
    for scope in scopes.into_iter().rev() {
        if let Some(error) = futures_lite::future::block_on(scope.pop()) {
            result = Err(error.to_string());
        }
    }
    result
}

mod compiled;
mod hair;
mod network;
pub(super) mod profile;
pub(super) use compiled::{Builder, Compiled, Kind};
pub(super) use hair::HairSolver;
pub(super) use network::Active;
use network::Level;
pub(super) use network::Network;

/// The generated-module tables that a solver builds for a fine graph.
pub(super) fn hierarchy(fine: &Rows) -> compiled::Hierarchy {
    Level::tables(fine)
}

/// One forward of `compiled` on new buffers, recorded into `encoder`. `case` holds the gradient,
/// last gradient and last update (4 * n values each) and three log scales. Returns the update and
/// the [current, next] scale buffers.
pub(super) fn forward_once(
    d: &w::Device,
    encoder: &mut w::CommandEncoder,
    compiled: &Compiled,
    h: &compiled::Hierarchy,
    case: &[f32],
    n: usize,
) -> Result<(Buffer, Buffer), String> {
    let field = |i: usize| &case[4 * n * i..4 * n * (i + 1)];
    let ls = &case[12 * n..12 * n + 3];
    let scopes = allocation_scopes(d);
    let state = [
        buffer(d, "self-test gradient", field(0), STORAGE),
        alloc(d, "self-test raw gradient", n * 16, STORAGE),
        buffer(d, "self-test last gradient", field(1), STORAGE),
        buffer(d, "self-test last update", field(2), STORAGE),
        alloc(d, "self-test update", n * 16, STORAGE),
        buffer(
            d,
            "self-test log scale",
            &[ls[0], ls[1], ls[2], 0., ls[0], ls[1], ls[2], 0.],
            STORAGE,
        ),
    ];
    check_allocation(scopes)?;
    let (stages, _) = compiled.stages(
        d,
        h,
        &compiled::GraphState {
            start: 0,
            gradient: &state[0],
            raw: &state[1],
            last_grad: &state[2],
            last_update: &state[3],
            update: &state[4],
            controller: &state[5],
        },
    )?;
    let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
        label: Some("tinyNeDO self-test"),
        ..default()
    });
    for stage in &stages {
        stage.run(&mut pass);
    }
    drop(pass);
    let [_, _, _, _, update, scale] = state;
    Ok((update, scale))
}

pub(super) struct Programs {
    kernels: BTreeMap<&'static str, w::ComputePipeline>,
    weights: Buffer,
}

fn compiler<'a>(
    d: &'a w::Device,
    kernels: &'a mut BTreeMap<&'static str, w::ComputePipeline>,
) -> impl FnMut(&'static str, &str, &[&'static str]) -> Result<(), String> + 'a {
    move |label: &'static str, source: &str, entries: &[&'static str]| -> Result<(), String> {
        let scopes = allocation_scopes(d);
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some(label),
            source: w::ShaderSource::Wgsl(source.into()),
        });
        check_allocation(scopes)?;
        for &entry in entries {
            let scopes = allocation_scopes(d);
            let pipeline = d.create_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: default(),
                cache: None,
            });
            check_allocation(scopes)?;
            kernels.insert(entry, pipeline);
        }
        Ok(())
    }
}

impl Programs {
    pub fn new(d: &w::Device) -> Result<Self, String> {
        let limits = d.limits();
        if limits.max_storage_buffers_per_shader_stage < 8
            || limits.max_bind_groups < 4
            || limits.max_compute_invocations_per_workgroup < 256
            || limits.max_compute_workgroup_size_y < 16
            || limits.max_compute_workgroup_size_x < 64
            || limits.max_compute_workgroup_storage_size < 16_384
        {
            return Err("device lacks the compute limits required by tinyNeDO v3".into());
        }
        let half = d.features().contains(w::Features::SHADER_F16);
        let packed = weights::model(half)?;
        let mut kernels = BTreeMap::new();
        let mut compile = compiler(d, &mut kernels);
        compile(
            "pose interpolation",
            include_str!("shaders/motion.wgsl"),
            &["interpolate", "fit_capsules", "check_positions"],
        )?;
        compile(
            "swept garment bounds",
            include_str!("shaders/broad.wgsl"),
            &["leaves", "coarse", "pairs", "indirect"],
        )?;
        compile(
            "tinyNeDO physics",
            include_str!("shaders/physics_grad.wgsl"),
            &[
                "prepare_step",
                "vertex_grad_sdf",
                "cloth_elastic_grad",
                "cloth_vt_contact_grad",
                "cloth_ee_contact_grad",
                "grad_resolve",
                "transfer_contact",
            ],
        )?;
        compile(
            "tetrahedral elasticity",
            include_str!("shaders/tet_grad.wgsl"),
            &["tet_elastic_grad"],
        )?;
        compile(
            "embedded skin",
            include_str!("shaders/embedding.wgsl"),
            &[
                "embed_skin",
                "damp_solid",
                "trial_prediction",
                "trial_iteration",
            ],
        )?;
        let precision = if half {
            "enable f16;\nalias Weight = f16;"
        } else {
            "alias Weight = f32;"
        };
        compile(
            "tinyNeDO fine graph",
            &format!("{precision}\n{}", include_str!("shaders/tiny_nedo.wgsl")),
            &["nedo_reduce", "nedo_encode", "nedo_update", "nedo_finish"],
        )?;
        compile(
            "tinyNeDO coarse and super graphs",
            &format!("{precision}\n{}", include_str!("shaders/tiny_graph.wgsl")),
            &["restrict_clusters", "graph_hop", "prolong_clusters"],
        )?;
        compile(
            "tinyNeDO planar DAT",
            include_str!("shaders/planar_dat.wgsl"),
            &[
                "dat_init",
                "dat_vt_truncate",
                "dat_ee_truncate",
                "dat_apply_pred",
                "dat_apply_and_accept",
                "dat_commit_scale",
                "finish_step",
            ],
        )?;
        compile(
            "shirt shading",
            include_str!("shaders/render.wgsl"),
            &["local_positions", "scatter"],
        )?;
        drop(compile);
        let scopes = allocation_scopes(d);
        let weights = buffer(d, "tinyNeDO v3 checkpoint", packed, STORAGE);
        check_allocation(scopes)?;
        info!(
            "tinyNeDO v3 weights and compute pipelines ready ({})",
            if half { "FP16" } else { "FP32" }
        );
        Ok(Self { kernels, weights })
    }

    fn bind(
        &self,
        d: &w::Device,
        name: &'static str,
        bindings: &[(u32, &Buffer)],
        groups: u32,
    ) -> Dispatch {
        self.grouped(d, name, &[bindings], groups)
    }

    fn grouped(
        &self,
        d: &w::Device,
        name: &'static str,
        bindings: &[&[(u32, &Buffer)]],
        groups: u32,
    ) -> Dispatch {
        let pipeline = self.kernels[name].clone();
        let bind_groups = bindings
            .iter()
            .enumerate()
            .map(|(index, slots)| {
                let entries: Vec<_> = slots
                    .iter()
                    .map(|&(binding, buf)| w::BindGroupEntry {
                        binding,
                        resource: buf.as_entire_binding(),
                    })
                    .collect();
                d.create_bind_group(&w::BindGroupDescriptor {
                    label: Some(name),
                    layout: &pipeline.get_bind_group_layout(index as u32),
                    entries: &entries,
                })
            })
            .collect();
        Dispatch {
            pipeline,
            bind_groups,
            groups,
            indirect: None,
        }
    }
}

#[derive(Clone)]
struct Dispatch {
    pipeline: w::ComputePipeline,
    bind_groups: Vec<w::BindGroup>,
    groups: u32,
    indirect: Option<(Buffer, u64)>,
}
impl Dispatch {
    fn indirect(mut self, args: &Buffer, offset: u64) -> Self {
        self.indirect = Some((args.clone(), offset));
        self
    }
    fn run(&self, pass: &mut w::ComputePass) {
        pass.set_pipeline(&self.pipeline);
        for (i, group) in self.bind_groups.iter().enumerate() {
            pass.set_bind_group(i as u32, group, &[]);
        }
        if let Some((b, offset)) = &self.indirect {
            pass.dispatch_workgroups_indirect(b, *offset)
        } else {
            pass.dispatch_workgroups(self.groups, 1, 1)
        }
    }
}

// Keep the GPU uniform layout in sync with tinyNeDO's SimParams and DatParams.
fn sim_settings(t: &Topology) -> [u32; 64] {
    let mut words = [0; 64];
    words[..4].copy_from_slice(&[
        t.rest.len() as u32,
        t.faces.len() as u32,
        t.hinges.len() as u32,
        t.contact_edges.len() as u32,
    ]);
    // tinyNeDO uses 3*k*penetration². The fitted garment uses 1500*penetration²/radius.
    let radius = super::jelly::RADIUS;
    let contact_k = 1500.0 / (3.0 * radius);
    words[4..16].copy_from_slice(
        &[
            DT as f32, 9.81, 0.2, 10., 30., -2e11, radius, contact_k, 0.6, 0.01, 0., 0.,
        ]
        .map(f32::to_bits),
    );
    // The embedded surface adds a dense ring of triangles under the shirt.
    let capacity = if t.jelly.is_some() && t.shirt > 0 {
        4 * CAP
    } else {
        CAP
    };
    words[21] = capacity;
    if t.jelly.is_some() {
        words[22] = t.shirt as u32;
        words[23] = (t.shirt + super::jelly::NODES) as u32;
    }
    words[14] = (t.rest.len() - t.jelly.as_ref().map_or(0, |j| j.surface.len())) as u32;
    words[31] = contact_k.to_bits(); // SDF contact stiffness
    words[52..56].copy_from_slice(&[capacity, 1, 2, 1]); // EE pairs, EE enabled, capsules, moving pins
    words[60..64].copy_from_slice(&[1., 1., 0., -1e20].map(f32::to_bits));
    words
}

fn dat_settings(n: usize, faces: u32) -> [u32; 36] {
    let mut words = [0; 36];
    words[..8].copy_from_slice(&[
        n as u32,
        faces,
        (DT as f32).to_bits(),
        0.85f32.to_bits(),
        SAFE_RADIUS.to_bits(),
        0,
        (-1e20f32).to_bits(),
        2,
    ]);
    words
}

/// One-way contact input. Keep one GPU snapshot per completed substep, so
/// that hair reads the corresponding shirt even when a frame spans many steps.
pub(super) struct Trace {
    buffer: Buffer,
    times: Vec<f32>,
    reset: bool,
}

pub(super) struct Solver {
    #[cfg(test)]
    reference: tests::ReferenceBuffers,
    initialize: Vec<Dispatch>,
    gradients: Vec<Dispatch>,
    accept: Vec<Dispatch>,
    finish: [Dispatch; 2],
    interpolate: Vec<Dispatch>,
    network: Network,
    local_positions: Dispatch,
    shirt_export: Option<Export>,
    body_export: Option<Export>,
    iterations: usize,
    pub trace: Option<Trace>,
    position: Buffer,
    candidate: Buffer,
    velocity: Buffer,
    targets: Buffer,
    poses: Buffer,
    clock: Buffer,
    inverse: Buffer,
    fault: Buffer,
    readback: Buffer,
    health: Arc<AtomicU8>,
    pub steps: u64,
    pub resets: u64,
    previous: Arc<Vec<[f32; 4]>>,
    remainder: f64,
    profile: Option<profile::Profile>,
}

impl Solver {
    #[cfg(test)]
    pub fn new(d: &w::Device, p: &Programs, t: &Topology, stride: u32) -> Result<Self, String> {
        Self::with_meshes(d, p, t, stride, 32)
    }
    pub fn with_meshes(
        d: &w::Device,
        p: &Programs,
        t: &Topology,
        stride: u32,
        body_stride: u32,
    ) -> Result<Self, String> {
        let scopes = allocation_scopes(d);
        let n = t.rest.len();
        let s = t.shirt;
        let groups = (n as u32).div_ceil(64);
        let simulation = sim_settings(t);
        let skin = simulation[14] as usize;
        let cf = t.contact_faces.len() as u32;
        let ce = t.contact_edges.len() as u32;
        let shape = buffer(
            d,
            "garment counts",
            &[
                n as u32,
                t.moving_edges,
                cf,
                ce,
                simulation[22],
                simulation[23],
                skin as u32,
                0,
            ],
            UNIFORM,
        );
        let positions = alloc(d, "world positions and mass", n * 16, STORAGE);
        let candidate = alloc(d, "candidate and pin flags", n * 16, STORAGE);
        let velocity = alloc(d, "velocity", n * 16, STORAGE);
        let inertial = alloc(d, "inertial targets", n * 16, STORAGE);
        let targets = alloc(d, "substep pose pairs", (n + 4) * 32, STORAGE);
        let poses = alloc(d, "frame pose pairs", (n + 4) * 32, STORAGE);
        let clock = alloc(d, "frame interpolation", 16, UNIFORM);
        let inverse = alloc(d, "mesh from world", 64, UNIFORM);
        let predicted = alloc(d, "trial displacement", n * 16, STORAGE);
        let fractions = alloc(d, "DAT fractions", n * 4, STORAGE);
        let gradient = alloc(d, "energy gradient", n * 16, STORAGE);
        let mut graphs = Vec::new();
        if s > 0 {
            graphs.push((0, &t.graph));
        }
        if let Some(j) = &t.jelly {
            graphs.push((s, &j.graph));
        }
        let network = Network::new(d, p, &graphs, n, &gradient);
        let pins = alloc(d, "fixed-step pin targets", n * 16, STORAGE);
        let capsules = alloc(d, "two fitted capsules", 16 + 32 * 48, STORAGE | UNIFORM);
        let sim = buffer(d, "tinyNeDO simulation parameters", &simulation, UNIFORM);
        let mut dat_words = dat_settings(n, cf);
        dat_words[32..34].copy_from_slice(&simulation[22..24]);
        let dat = buffer(d, "tinyNeDO DAT parameters", &dat_words, UNIFORM);
        let accumulator = alloc(d, "fixed-point gradient scatter", n * 32, STORAGE);
        let fault = alloc(d, "solver failure", 4, STORAGE);
        let readback = alloc(
            d,
            "solver health readback",
            4,
            Usage::COPY_DST | Usage::MAP_READ,
        );
        let max_steps = if t.jelly.is_some() {
            MAX_STEPS
        } else {
            MAX_CLOTH_STEPS
        };
        let interpolate = (0..max_steps as u32)
            .map(|step| {
                let slot = buffer(d, "substep index", &[step, 0, 0, 0], UNIFORM);
                p.bind(
                    d,
                    "interpolate",
                    &[
                        (0, &shape),
                        (2, &targets),
                        (3, &poses),
                        (4, &clock),
                        (5, &slot),
                        (6, &pins),
                    ],
                    ((n + 4) as u32).div_ceil(64),
                )
            })
            .collect();

        let fit_capsules = p.bind(
            d,
            "fit_capsules",
            &[(0, &shape), (2, &targets), (7, &capsules)],
            1,
        );
        let check_positions = p.bind(
            d,
            "check_positions",
            &[(0, &shape), (1, &positions), (8, &fault)],
            groups,
        );
        let faces4: Vec<_> = t.faces.iter().map(|&[a, b, c]| [a, b, c, 0]).collect();
        let faces = buffer(d, "elastic triangles", &faces4, STORAGE);
        let dm = buffer(d, "column-major inverse rest frames", &t.dm, STORAGE);
        let area = buffer(d, "triangle rest area", &t.area, STORAGE);
        let hinges = buffer(d, "bending hinges", &t.hinges, STORAGE);
        let hinge_weights = buffer(
            d,
            "bending weight and fitted rest angle",
            &t.hinge_mat,
            STORAGE,
        );
        let rest_positions: Vec<_> = t.rest.iter().map(|v| v.extend(0.).to_array()).collect();
        let rest = buffer(d, "garment rest positions", &rest_positions, STORAGE);
        let triangles = buffer(d, "contact faces", &t.contact_faces, STORAGE);
        let edges = buffer(d, "contact edges", &t.contact_edges, STORAGE);
        let leaf = cf.div_ceil(8) + ce.div_ceil(8);
        let parents = cf.div_ceil(64) + ce.div_ceil(64);
        let bounds = alloc(
            d,
            "swept bounds",
            (leaf + parents + cf + ce).max(1) as usize * 32,
            STORAGE,
        );
        let counts = alloc(d, "active contact counts", 16, STORAGE);
        let vt = alloc(
            d,
            "vertex triangle pairs",
            simulation[21] as usize * 8,
            STORAGE,
        );
        let ee = alloc(d, "edge edge pairs", simulation[21] as usize * 8, STORAGE);
        let args = alloc(d, "contact dispatch sizes", 24, STORAGE | Usage::INDIRECT);
        let leaves = p.bind(
            d,
            "leaves",
            &[
                (0, &shape),
                (1, &candidate),
                (2, &targets),
                (3, &triangles),
                (4, &edges),
                (5, &bounds),
            ],
            leaf.div_ceil(64),
        );
        let coarse = p.bind(
            d,
            "coarse",
            &[(0, &shape), (5, &bounds), (8, &counts)],
            parents.div_ceil(64),
        );
        let pairs = p.bind(
            d,
            "pairs",
            &[
                (0, &shape),
                (1, &candidate),
                (2, &targets),
                (3, &triangles),
                (4, &edges),
                (5, &bounds),
                (6, &vt),
                (7, &ee),
                (8, &counts),
            ],
            ((n as u32 + t.moving_edges) * 4).div_ceil(64),
        );
        let indirect = p.bind(
            d,
            "indirect",
            &[(6, &vt), (7, &ee), (8, &counts), (9, &args), (10, &fault)],
            1,
        );
        let prepare = p.grouped(
            d,
            "prepare_step",
            &[
                &[(0, &sim)],
                &[
                    (0, &positions),
                    (1, &velocity),
                    (2, &inertial),
                    (3, &candidate),
                    (5, &predicted),
                ],
                &[],
                &[(0, &capsules), (1, &pins)],
            ],
            groups,
        );
        let vertex_grad = p.grouped(
            d,
            "vertex_grad_sdf",
            &[
                &[(0, &sim), (7, &rest)],
                &[
                    (0, &positions),
                    (1, &velocity),
                    (2, &inertial),
                    (3, &candidate),
                    (4, &gradient),
                    (6, &accumulator),
                ],
                &[],
                &[(0, &capsules)],
            ],
            groups,
        );
        let elastic_grad = p.grouped(
            d,
            "cloth_elastic_grad",
            &[
                &[
                    (0, &sim),
                    (1, &faces),
                    (2, &dm),
                    (3, &area),
                    (4, &hinges),
                    (5, &hinge_weights),
                ],
                &[(1, &velocity), (3, &candidate), (6, &accumulator)],
            ],
            (t.faces.len().max(t.hinges.len()) as u32).div_ceil(64),
        );
        let resolve = p.grouped(
            d,
            "grad_resolve",
            &[&[(0, &sim)], &[(4, &gradient), (6, &accumulator)]],
            groups,
        );
        let apply_prediction = p.grouped(
            d,
            "dat_apply_pred",
            &[
                &[(0, &dat), (6, &capsules)],
                &[
                    (0, &positions),
                    (1, &velocity),
                    (2, &candidate),
                    (3, &predicted),
                    (8, &fractions),
                ],
            ],
            groups,
        );
        let apply_update = p.grouped(
            d,
            "dat_apply_and_accept",
            &[
                &[(0, &dat), (6, &capsules)],
                &[
                    (0, &positions),
                    (1, &velocity),
                    (2, &candidate),
                    (3, &network.update),
                    (4, &network.raw),
                    (5, &network.last_grad),
                    (6, &network.last_update),
                    (8, &fractions),
                ],
            ],
            groups,
        );

        let finish_step = p.grouped(
            d,
            "finish_step",
            &[
                &[(0, &dat)],
                &[(0, &positions), (1, &velocity), (2, &candidate)],
            ],
            groups,
        );
        let contact_v = p
            .grouped(
                d,
                "cloth_vt_contact_grad",
                &[
                    &[(0, &sim), (1, &triangles)],
                    &[(0, &positions), (3, &candidate), (6, &accumulator)],
                    &[(2, &vt), (3, &counts)],
                ],
                0,
            )
            .indirect(&args, 0);
        let contact_e = p
            .grouped(
                d,
                "cloth_ee_contact_grad",
                &[
                    &[(0, &sim), (6, &edges)],
                    &[(0, &positions), (3, &candidate), (6, &accumulator)],
                    &[(3, &counts), (4, &ee)],
                ],
                0,
            )
            .indirect(&args, 12);
        let project_v = |delta: &Buffer| {
            p.grouped(
                d,
                "dat_vt_truncate",
                &[
                    &[(0, &dat), (1, &triangles), (2, &vt), (3, &counts)],
                    &[(2, &candidate), (3, delta), (8, &fractions)],
                ],
                0,
            )
            .indirect(&args, 0)
        };
        let project_e = |delta: &Buffer| {
            p.grouped(
                d,
                "dat_ee_truncate",
                &[
                    &[(0, &dat), (3, &counts), (4, &edges), (5, &ee)],
                    &[(2, &candidate), (3, delta), (8, &fractions)],
                ],
                0,
            )
            .indirect(&args, 12)
        };
        let dat_init = p.grouped(d, "dat_init", &[&[(0, &dat)], &[(8, &fractions)]], groups);
        let mut initialize = Vec::new();
        let mut gradients = vec![vertex_grad];
        let mut accept = vec![dat_init.clone()];
        let mut embed = None;
        let mut prediction = None;
        if s > 0 {
            gradients.extend([elastic_grad, contact_v, contact_e]);
        }
        let local = alloc(d, "mesh-local solver points", n * 16, STORAGE);
        let local_positions = p.bind(
            d,
            "local_positions",
            &[(0, &inverse), (1, &candidate), (2, &poses), (3, &local)],
            groups,
        );
        let export = |vertices: &[[u32; 8]], corners: &[[u32; 4]], size: usize| {
            Export::new(d, p, &local, &fault, vertices, corners, size)
        };
        let shirt_export = (s > 0).then(|| {
            let (vertices, corners) = render_tables(t);
            export(&vertices, &corners, t.render_map.len() * stride as usize)
        });
        let mut body_export = None;
        if let Some(j) = &t.jelly {
            let count = j.tets.len() as u32;
            gradients.push(p.bind(
                d,
                "tet_elastic_grad",
                &[
                    (0, &buffer(d, "tet count", &[count, 0, 0, 0], UNIFORM)),
                    (1, &buffer(d, "tet nodes", &j.tets, STORAGE)),
                    (2, &buffer(d, "tet inverse", &j.inverse, STORAGE)),
                    (3, &buffer(d, "tet materials", &j.material, STORAGE)),
                    (4, &candidate),
                    (5, &accumulator),
                ],
                count.div_ceil(64),
            ));
            let region = buffer(
                d,
                "solid ranges",
                &[
                    simulation[22],
                    simulation[23],
                    skin as u32,
                    (-j.damping * DT as f32).exp().to_bits(),
                ],
                UNIFORM,
            );
            let table = buffer(d, "skin embedding", &j.embedding, STORAGE);
            let tiles = (j.surface.len() as u32).div_ceil(64);
            initialize.push(p.bind(
                d,
                "damp_solid",
                &[(0, &region), (2, &targets), (3, &velocity)],
                (super::jelly::NODES as u32).div_ceil(64),
            ));
            if s > 0 {
                let transfer = p.grouped(
                    d,
                    "transfer_contact",
                    &[&[(0, &sim), (8, &table)], &[(6, &accumulator)]],
                    tiles,
                );
                gradients.push(transfer);
                let trial = |name, delta: &Buffer| {
                    p.bind(
                        d,
                        name,
                        &[(0, &region), (1, &table), (2, &targets), (4, delta)],
                        tiles,
                    )
                };
                prediction = Some(trial("trial_prediction", &predicted));
                accept.push(trial("trial_iteration", &network.update));
            }
            embed = Some(p.bind(
                d,
                "embed_skin",
                &[(0, &region), (1, &table), (2, &targets), (3, &candidate)],
                tiles,
            ));
            let mut vertices = j.vertices.clone();
            let mut corners = j.corners.clone();
            for v in &mut vertices {
                v[0] += skin as u32;
                for f in &mut corners[v[1] as usize..v[2] as usize] {
                    for i in &mut f[..3] {
                        *i += skin as u32;
                    }
                }
            }
            body_export = Some(export(
                &vertices,
                &corners,
                j.body_len * body_stride as usize,
            ));
        }
        initialize.extend([fit_capsules, prepare]);
        initialize.extend(prediction);
        if s > 0 {
            initialize.extend([leaves, coarse, pairs, indirect]);
        }
        initialize.push(dat_init);
        if s > 0 {
            initialize.extend([project_v(&predicted), project_e(&predicted)]);
            accept.extend([project_v(&network.update), project_e(&network.update)]);
        }
        initialize.push(apply_prediction);
        initialize.extend(embed.clone());
        accept.push(apply_update);
        accept.extend(embed);
        accept.extend(
            network
                .controllers
                .iter()
                .map(|controller| p.grouped(d, "dat_commit_scale", &[&[], &[(7, controller)]], 1)),
        );
        gradients.push(resolve);
        check_allocation(scopes)?;
        Ok(Self {
            #[cfg(test)]
            reference: tests::ReferenceBuffers {
                sim,
                dat,
                inertial,
                gradient,
            },
            initialize,
            gradients,
            accept,
            finish: [finish_step, check_positions],
            interpolate,
            network,
            local_positions,
            shirt_export,
            body_export,
            iterations: if t.jelly.is_some() { 8 } else { ITERATIONS },
            trace: None,
            position: positions,
            candidate,
            velocity,
            targets,
            poses,
            clock,
            inverse,

            fault,
            readback,
            health: Arc::new(AtomicU8::new(0)),
            steps: 0,
            resets: 0,
            previous: Arc::new(vec![]),
            remainder: 0.0,
            profile: None,
        })
    }

    /// Time the compute passes of `advance` from now on. Off when the device has no timestamps.
    /// `frame` labels the samples of the next `advance`.
    pub fn profile(
        &mut self,
        d: &w::Device,
        q: &w::Queue,
        frame: u64,
    ) -> Option<Arc<std::sync::Mutex<Vec<profile::Sample>>>> {
        if self.profile.is_none() {
            self.profile = profile::Profile::new(d, q, self.interpolate.len() as u32);
        }
        let profile = self.profile.as_mut()?;
        profile.frame = frame;
        Some(profile.samples.clone())
    }

    fn reset(&mut self, q: &w::Queue, t: &Topology, pose: &Arc<Vec<[f32; 4]>>) {
        let mut pos = Vec::with_capacity(t.rest.len());
        let mut candidate = Vec::with_capacity(t.rest.len());
        for (i, p) in pose[..t.rest.len()].iter().enumerate() {
            pos.push([p[0], p[1], p[2], t.mass[i]]);
            candidate.push([p[0], p[1], p[2], t.pinned[i] as u8 as f32]);
        }
        let pairs: Vec<_> = pose.iter().map(|p| [*p, *p]).collect();
        q.write_buffer(&self.position, 0, cast_slice(&pos));
        q.write_buffer(&self.candidate, 0, cast_slice(&candidate));
        let velocity: Vec<_> = candidate.iter().map(|v| [0., 0., 0., v[3]]).collect();
        q.write_buffer(&self.velocity, 0, cast_slice(&velocity));
        q.write_buffer(&self.targets, 0, cast_slice(&pairs));
        self.network.reset(q, pos.len());
        self.previous = pose.clone();
        self.remainder = 0.;
        self.resets += 1;
    }

    /// Select the network kernels before the next `advance`. See `Network::select`.
    pub fn select_network(
        &mut self,
        d: &w::Device,
        generated: Option<&Compiled>,
    ) -> Result<Active, String> {
        self.network.select(d, generated)
    }

    pub fn network(&self) -> Active {
        self.network.active()
    }

    #[cfg(test)]
    pub fn network_mut(&mut self) -> &mut Network {
        &mut self.network
    }

    #[cfg(test)]
    pub fn iterations(&self) -> usize {
        self.iterations
    }

    pub fn record_surface(&mut self, d: &w::Device, enabled: bool) -> Result<(), String> {
        if !enabled {
            self.trace = None;
        } else if self.trace.is_none() {
            let scopes = allocation_scopes(d);
            let buffer = alloc(
                d,
                "hair contact snapshots",
                self.position.size() as usize * self.interpolate.len(),
                STORAGE,
            );
            check_allocation(scopes)?;
            self.trace = Some(Trace {
                buffer,
                times: Vec::with_capacity(self.interpolate.len()),
                reset: true,
            });
        }
        Ok(())
    }

    pub fn advance(
        &mut self,
        q: &w::Queue,
        encoder: &mut w::CommandEncoder,
        t: &Topology,
        pose: &Arc<Vec<[f32; 4]>>,
        elapsed: f64,
        reset: bool,
    ) {
        let steps = ((self.remainder + elapsed) / DT).floor() as usize;
        let must_reset = reset
            || self.previous.is_empty()
            || (t.jelly.is_some()
                && self
                    .previous
                    .iter()
                    .zip(pose.iter())
                    // The rear anchors must not outrun the DAT displacement
                    // limit. A discontinuity would invert the first layer.
                    .skip(t.shirt)
                    .take(super::jelly::NODES)
                    .any(|(a, b)| {
                        let limit = SAFE_RADIUS * (elapsed / DT).max(1.) as f32;
                        Vec3::from_slice(a).distance_squared(Vec3::from_slice(b)) > limit * limit
                    }))
            || steps > self.interpolate.len()
            || !elapsed.is_finite()
            || elapsed < 0.0;
        if must_reset {
            self.reset(q, t, pose);
        }
        let pairs: Vec<_> = self
            .previous
            .iter()
            .zip(pose.iter())
            .map(|(&a, &b)| [a, b])
            .collect();
        q.write_buffer(&self.poses, 0, cast_slice(&pairs));
        self.previous = pose.clone();
        if let Some(trace) = &mut self.trace {
            trace.times.clear();
            trace.reset = must_reset;
            if must_reset || steps == 0 {
                encoder.copy_buffer_to_buffer(
                    &self.position,
                    0,
                    &trace.buffer,
                    0,
                    self.position.size(),
                );
            } else {
                trace.times.extend(
                    (1..=steps).map(|k| ((k as f64 * DT - self.remainder) / elapsed) as f32),
                );
            }
        }
        if must_reset {
            return;
        }
        if steps == 0 {
            self.remainder += elapsed;
            return;
        }
        q.write_buffer(
            &self.clock,
            0,
            cast_slice(&[
                ((DT - self.remainder) / elapsed) as f32,
                (DT / elapsed) as f32,
                0.,
                0.,
            ]),
        );
        self.remainder = (self.remainder + elapsed - DT * steps as f64).max(0.0);
        let label = Some("tinyNeDO fixed substeps");
        if let Some(trace) = &self.trace {
            let bytes = self.position.size();
            for (i, step) in self.interpolate[..steps].iter().enumerate() {
                let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                    label,
                    timestamp_writes: self.profile.as_mut().and_then(profile::Profile::pass),
                });
                self.substep(&mut pass, step, self.iterations);
                drop(pass);
                encoder.copy_buffer_to_buffer(
                    &self.position,
                    0,
                    &trace.buffer,
                    bytes * i as u64,
                    bytes,
                );
            }
        } else {
            let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                label,
                timestamp_writes: self.profile.as_mut().and_then(profile::Profile::pass),
            });
            for step in &self.interpolate[..steps] {
                self.substep(&mut pass, step, self.iterations);
            }
        }
        if let Some(profile) = &mut self.profile {
            profile.finish(encoder, steps as u32);
        }
        self.steps += steps as u64;
    }

    fn substep(&self, pass: &mut w::ComputePass, step: &Dispatch, iterations: usize) {
        step.run(pass);
        for k in &self.initialize {
            k.run(pass);
        }
        for _ in 0..iterations {
            for k in &self.gradients {
                k.run(pass);
            }
            for k in self.network.stages() {
                k.run(pass);
            }
            for k in &self.accept {
                k.run(pass);
            }
        }
        for k in &self.finish {
            k.run(pass);
        }
    }

    pub fn draw(
        &self,
        q: &w::Queue,
        encoder: &mut w::CommandEncoder,
        inverse: Mat4,
        shirt: Option<MeshSlice>,
        body: Option<MeshSlice>,
    ) -> Result<(), String> {
        q.write_buffer(&self.inverse, 0, cast_slice(&inverse.to_cols_array()));
        {
            let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                label: Some("tinyNeDO mesh coordinates"),
                ..default()
            });
            self.local_positions.run(&mut pass);
        }
        for (export, slice) in [(&self.shirt_export, shirt), (&self.body_export, body)] {
            if let (Some(e), Some(slice)) = (export, slice) {
                e.write(q, encoder, slice)?;
            }
        }
        Ok(())
    }

    pub fn check_health(&self, encoder: &mut w::CommandEncoder) -> Result<(), String> {
        check_fault(encoder, &self.health, &self.fault, &self.readback)
    }
}

fn check_fault(
    encoder: &mut w::CommandEncoder,
    health: &Arc<AtomicU8>,
    fault: &Buffer,
    readback: &Buffer,
) -> Result<(), String> {
    match health.load(Ordering::Acquire) {
        0 => {}
        1 => return Ok(()),
        2 => return Err("non-finite solver output".into()),
        3 => return Err("contact pair capacity exceeded".into()),
        _ => return Err("GPU readback failed".into()),
    }
    health.store(1, Ordering::Release);
    encoder.copy_buffer_to_buffer(fault, 0, readback, 0, 4);
    let result = health.clone();
    let buffer = readback.clone();
    encoder.map_buffer_on_submit(readback, w::MapMode::Read, 0..4, move |status| {
        let state = if status.is_err() {
            4
        } else {
            let bits = buffer
                .slice(..4)
                .get_mapped_range()
                .map(|view| u32::from_le_bytes(view[..4].try_into().unwrap()))
                .unwrap_or(4);
            buffer.unmap();
            if bits & 2 != 0 {
                3
            } else if bits & 1 != 0 {
                2
            } else if bits != 0 {
                4
            } else {
                0
            }
        };
        result.store(state, Ordering::Release);
    });
    Ok(())
}

impl Export {
    fn new(
        d: &w::Device,
        p: &Programs,
        local: &Buffer,
        fault: &Buffer,
        vertices: &[[u32; 8]],
        corners: &[[u32; 4]],
        size: usize,
    ) -> Self {
        let scratch = alloc(d, "render scratch", size, STORAGE);
        let layout = alloc(d, "allocator attribute offsets", 16, UNIFORM);
        let scatter = p.bind(
            d,
            "scatter",
            &[
                (3, local),
                (4, &buffer(d, "UV vertex map", vertices, STORAGE)),
                (5, &buffer(d, "shading neighborhoods", corners, STORAGE)),
                (6, &scratch),
                (7, &layout),
                (8, fault),
            ],
            (vertices.len() as u32).div_ceil(64),
        );
        Export {
            scratch,
            layout,
            scatter,
        }
    }
    fn write(
        &self,
        q: &w::Queue,
        encoder: &mut w::CommandEncoder,
        slice: MeshSlice,
    ) -> Result<(), String> {
        if self.scratch.size() != slice.bytes {
            return Err("mesh layout changed after initialization".into());
        }
        q.write_buffer(&self.layout, 0, cast_slice(&slice.layout));
        encoder.copy_buffer_to_buffer(&slice.buffer, slice.start, &self.scratch, 0, slice.bytes);
        {
            let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                label: Some("tinyNeDO shading"),
                ..default()
            });
            self.scatter.run(&mut pass);
        }
        encoder.copy_buffer_to_buffer(&self.scratch, 0, &slice.buffer, slice.start, slice.bytes);
        Ok(())
    }
}

struct Export {
    scratch: Buffer,
    layout: Buffer,
    scatter: Dispatch,
}

pub(super) struct MeshSlice {
    pub buffer: Buffer,
    pub start: u64,
    pub bytes: u64,
    pub layout: [u32; 4],
}

fn render_tables(t: &Topology) -> (Vec<[u32; 8]>, Vec<[u32; 4]>) {
    shading_tables(
        &t.render_map,
        &t.faces,
        &t.face_rows,
        &t.render_faces,
        &t.render_rows,
        |r| t.uv[r],
    )
}

pub(super) fn shading_tables(
    map: &[u32],
    faces: &[[u32; 3]],
    face_rows: &Rows,
    render_faces: &[[u32; 3]],
    render_rows: &Rows,
    uv: impl Fn(usize) -> [f32; 2],
) -> (Vec<[u32; 8]>, Vec<[u32; 4]>) {
    let mut vertices = Vec::new();
    let mut corners = Vec::new();
    for (r, &l) in map.iter().enumerate() {
        let normals = corners.len() as u32;
        let incident =
            |rows: &Rows, i: usize| rows.offsets[i] as usize..rows.offsets[i + 1] as usize;
        for &c in &face_rows.indices[incident(face_rows, l as usize)] {
            let [a, b, c] = faces[c as usize / 3];
            corners.push([a, b, c, 0]);
        }
        let tangents = corners.len() as u32;
        for &c in &render_rows.indices[incident(render_rows, r)] {
            let [a, b, c] = render_faces[c as usize / 3];
            corners.push([a, b, c, 0]);
        }
        vertices.push([
            l,
            normals,
            tangents,
            corners.len() as u32,
            uv(r)[0].to_bits(),
            uv(r)[1].to_bits(),
            r as u32,
            1,
        ]);
    }
    (vertices, corners)
}

#[cfg(test)]
pub(super) mod tests;

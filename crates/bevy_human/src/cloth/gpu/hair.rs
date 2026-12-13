//! An independent tinyNeDO graph. The garment and skin buffers are read-only.
use super::*;
use crate::cloth::hair::{Fit, Input, Kind, Pose};

const FIELD: usize = 160;
const WORDS: usize = 37;
const FRAME_BYTES: usize = 16 * WORDS;

pub(in crate::cloth) struct HairSolver {
    predict: Dispatch,
    gradients: Vec<Dispatch>,
    accept: Dispatch,
    commit: Dispatch,
    finish: Dispatch,
    deform: Dispatch,
    raster: Option<Dispatch>,
    network: Network,
    export: Export,
    position: Buffer,
    reference: Buffer,
    velocity: Buffer,
    uniform: Buffer,
    frames: Buffer,
    samples: Buffer,
    trace: Option<Buffer>,
    depths: Buffer,
    rod: Option<Buffer>,
    fault: Buffer,
    readback: Buffer,
    health: Arc<AtomicU8>,
    previous: Option<Pose>,
    previous_samples: Arc<Vec<[f32; 4]>>,
    remainder: f64,
    pub steps: u64,
    pub resets: u64,
    profile: Option<super::profile::Profile>,
}

impl HairSolver {
    #[cfg(test)]
    pub fn buffers(&self) -> [&Buffer; 2] {
        [&self.position, &self.reference]
    }

    #[cfg(test)]
    pub fn inject_fault(&self, q: &w::Queue) {
        q.write_buffer(&self.fault, 0, cast_slice(&[1u32]));
    }

    // Compile these entry points lazily. A hair-specific pipeline failure
    // must not change the behavior of a working cloth or body solver.
    pub fn programs(d: &w::Device, base: &Programs) -> Result<Programs, String> {
        let mut kernels = base.kernels.clone();
        {
            let mut compile = compiler(d, &mut kernels);
            compile(
                "tinyNeDO elastic rods",
                include_str!("../shaders/rod_grad.wgsl"),
                &["rod_stretch_bend_grad"],
            )?;
            compile(
                "hair motion and one-way contacts",
                concat!(
                    include_str!("../shaders/hair.wgsl"),
                    "\n",
                    include_str!("../shaders/hair_contact.wgsl")
                ),
                &[
                    "hair_predict",
                    "hair_gradient",
                    "hair_accept",
                    "hair_depth",
                    "hair_finish",
                    "hair_deform",
                ],
            )?;
        }
        Ok(Programs {
            kernels,
            weights: base.weights.clone(),
        })
    }

    pub fn new(
        d: &w::Device,
        p: &Programs,
        fit: &Fit,
        trace: Option<&Trace>,
        stride: u32,
    ) -> Result<Self, String> {
        let scopes = allocation_scopes(d);
        let g = &fit.guides;
        let n = g.points.len();
        let groups = (n as u32).div_ceil(64);
        let v = fit.logical.len();
        let profile = Material::from(fit);
        let rest = buffer(
            d,
            "fitted guides",
            &g.points
                .iter()
                .zip(&g.pinned)
                .map(|(&x, &pin)| x.extend(if pin { -1. } else { fit.fall(x) }).to_array())
                .collect::<Vec<_>>(),
            STORAGE,
        );
        let position = alloc(d, "hair positions", 16 * n, STORAGE);
        let velocity = alloc(d, "hair velocities", 16 * n, STORAGE);
        let reference = alloc(d, "posed hair guides", 16 * n, STORAGE);
        let trial = alloc(d, "hair candidate", 16 * n, STORAGE);
        let inertia = alloc(d, "hair inertia", 16 * n, STORAGE);
        let gradient = alloc(d, "hair gradient", 16 * n, STORAGE);
        let accumulator = alloc(d, "hair scatter", 32 * n, STORAGE);
        let fault = alloc(d, "hair fault", 4, STORAGE);
        let readback = alloc(
            d,
            "hair health readback",
            4,
            Usage::COPY_DST | Usage::MAP_READ,
        );
        let network = Network::new(d, p, &[(0, &g.graph)], n, &gradient);
        let uniform = alloc(d, "hair pose", FRAME_BYTES, UNIFORM);
        let frames = alloc(
            d,
            "hair substeps",
            FRAME_BYTES * (MAX_STEPS + 1),
            Usage::COPY_DST | Usage::COPY_SRC,
        );
        let samples = alloc(
            d,
            "skinned torso",
            32 * fit.surface.samples.len().max(1),
            STORAGE,
        );
        let trace = trace.map(|t| t.buffer.clone());
        let depths = alloc(
            d,
            "hair front and back depths",
            8 * profile.field * profile.field,
            STORAGE,
        );
        let raster = (!fit.surface.faces.is_empty()).then(|| {
            let dummy;
            let surface = match &trace {
                Some(t) => t,
                None => {
                    dummy = alloc(d, "inactive surface", 16, STORAGE);
                    &dummy
                }
            };
            p.bind(
                d,
                "hair_depth",
                &[
                    (0, &uniform),
                    (14, &buffer(d, "torso faces", &fit.surface.faces, STORAGE)),
                    (15, &samples),
                    (16, surface),
                    (17, &depths),
                ],
                (fit.surface.faces.len() as u32).div_ceil(64),
            )
        });
        let predict = p.bind(
            d,
            "hair_predict",
            &[
                (0, &uniform),
                (1, &rest),
                (2, &position),
                (3, &velocity),
                (4, &reference),
                (5, &trial),
                (6, &inertia),
            ],
            groups,
        );
        let mut gradients = vec![p.bind(
            d,
            "hair_gradient",
            &[
                (0, &uniform),
                (4, &reference),
                (5, &trial),
                (6, &inertia),
                (7, &gradient),
                (8, &accumulator),
            ],
            groups,
        )];
        let mut rod = None;
        if let Some(j) = &g.volume {
            let count = j.tets.len() as u32;
            gradients.push(p.bind(
                d,
                "tet_elastic_grad",
                &[
                    (
                        0,
                        &buffer(d, "afro tetrahedron count", &[count, 0, 0, 0], UNIFORM),
                    ),
                    (1, &buffer(d, "afro tetrahedra", &j.tets, STORAGE)),
                    (2, &buffer(d, "afro inverse", &j.inverse, STORAGE)),
                    (3, &buffer(d, "afro materials", &j.material, STORAGE)),
                    (4, &trial),
                    (5, &accumulator),
                ],
                count.div_ceil(64),
            ));
        } else {
            let rods = &g.rods;
            let count = rods.segments.len() as u32;
            let bends = rods.bends.len() as u32;
            let params = buffer(
                d,
                "rod parameters",
                &[count, bends, 0, 0, 0, 0, 0, 0],
                UNIFORM,
            );
            gradients.push(p.bind(
                d,
                "rod_stretch_bend_grad",
                &[
                    (0, &params),
                    (1, &buffer(d, "guide segments", &rods.segments, STORAGE)),
                    (2, &buffer(d, "guide stretch", &rods.stretch, STORAGE)),
                    (3, &buffer(d, "guide bends", &rods.bends, STORAGE)),
                    (4, &buffer(d, "guide curvature", &rods.curvature, STORAGE)),
                    (5, &trial),
                    (6, &velocity),
                    (7, &accumulator),
                    (8, &reference),
                ],
                count.max(bends).div_ceil(64),
            ));
            rod = Some(params);
        }
        let mut config = [0u32; 64];
        config[0] = n as u32;
        let sim = buffer(d, "hair gradient count", &config, UNIFORM);
        gradients.push(p.grouped(
            d,
            "grad_resolve",
            &[&[(0, &sim)], &[(4, &gradient), (6, &accumulator)]],
            groups,
        ));
        let bounds = buffer(
            d,
            "inverse rod curvature bounds",
            &profile.inverse_bounds(fit),
            STORAGE,
        );
        let accept = p.bind(
            d,
            "hair_accept",
            &[
                (0, &uniform),
                (2, &position),
                (5, &trial),
                (9, &network.update),
                (10, &network.raw),
                (11, &network.last_grad),
                (12, &network.last_update),
                (21, &bounds),
            ],
            groups,
        );
        let commit = p.grouped(
            d,
            "dat_commit_scale",
            &[&[], &[(7, &network.controllers[0])]],
            1,
        );
        let finish = p.bind(
            d,
            "hair_finish",
            &[
                (0, &uniform),
                (1, &rest),
                (2, &position),
                (3, &velocity),
                (4, &reference),
                (5, &trial),
                (13, &fault),
                (17, &depths),
            ],
            ((n / profile.stride) as u32).div_ceil(64),
        );
        let logical = buffer(
            d,
            "fitted hair mesh",
            &fit.logical
                .iter()
                .zip(&g.weights)
                .map(|(&x, w)| {
                    let free = w[4..].iter().map(|&v| f32::from_bits(v)).sum::<f32>();
                    x.extend(fit.fall(x) * free).to_array()
                })
                .collect::<Vec<_>>(),
            STORAGE,
        );
        let embedding = buffer(d, "guide weights", &g.weights, STORAGE);
        let local = alloc(
            d,
            "hair draw vertices",
            16 * (v + usize::from(g.volume.is_some())),
            STORAGE,
        );
        let deform = p.bind(
            d,
            "hair_deform",
            &[
                (0, &uniform),
                (2, &position),
                (4, &reference),
                (13, &fault),
                (17, &depths),
                (18, &logical),
                (19, &embedding),
                (20, &local),
            ],
            (v as u32).div_ceil(64),
        );
        let export = Export::new(
            d,
            p,
            &local,
            &fault,
            &fit.vertices,
            &fit.corners,
            fit.vertices.len() * stride as usize,
        );
        check_allocation(scopes)?;
        Ok(Self {
            predict,
            gradients,
            accept,
            commit,
            finish,
            deform,
            raster,
            network,
            export,
            position,
            reference,
            velocity,
            uniform,
            frames,
            samples,
            trace,
            depths,
            rod,
            fault,
            readback,
            health: Arc::new(AtomicU8::new(0)),
            previous: None,
            previous_samples: Arc::new(vec![]),
            remainder: 0.,
            steps: 0,
            resets: 0,
            profile: None,
        })
    }

    /// Time the compute passes of `advance` from now on. Off when the device has no timestamps.
    pub fn profile(
        &mut self,
        d: &w::Device,
        q: &w::Queue,
        frame: u64,
    ) -> Option<Arc<std::sync::Mutex<Vec<super::profile::Sample>>>> {
        if self.profile.is_none() {
            self.profile = super::profile::Profile::new(d, q, MAX_STEPS as u32 + 1);
        }
        let profile = self.profile.as_mut()?;
        profile.frame = frame;
        Some(profile.samples.clone())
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

    pub fn same_surface(&self, trace: Option<&Trace>) -> bool {
        self.trace.as_ref() == trace.map(|t| &t.buffer)
    }

    fn reset(&mut self, q: &w::Queue, input: &Input) {
        let g = &input.fit.guides;
        let n = g.points.len();
        let mut pos = Vec::with_capacity(n);
        let mut anchors = Vec::with_capacity(n);
        for (i, &r) in g.points.iter().enumerate() {
            let x = input.pose.head.transform_point3(r).lerp(
                input.pose.torso.transform_point3(r - input.fit.chest),
                input.fit.fall(r),
            );
            pos.push(x.extend(g.mass[i]).to_array());
            anchors.push(x.extend(u32::from(g.pinned[i]) as f32).to_array());
        }
        q.write_buffer(&self.position, 0, cast_slice(&pos));
        q.write_buffer(&self.reference, 0, cast_slice(&anchors));
        q.write_buffer(&self.velocity, 0, cast_slice(&vec![[0.0f32; 4]; n]));
        self.network.reset(q, n);
        self.previous = Some(input.pose);
        self.previous_samples = input.samples.clone();
        self.remainder = 0.;
        self.resets += 1;
    }

    pub fn advance(
        &mut self,
        q: &w::Queue,
        encoder: &mut w::CommandEncoder,
        f: &Input,
        trace: Option<&Trace>,
        reset: bool,
        slice: MeshSlice,
    ) -> Result<(), String> {
        let elapsed = f.elapsed;
        let steps = ((self.remainder + elapsed) / DT).floor() as usize;
        let jump = self.previous.is_none_or(|old| {
            old.capsules[0]
                .truncate()
                .distance(f.pose.capsules[0].truncate())
                > 0.20 * f.fit.scale
                || old.head.z_axis.dot(f.pose.head.z_axis) < 0.35
        });
        let mut times = Vec::with_capacity(MAX_STEPS);
        if reset
            || jump
            || !elapsed.is_finite()
            || elapsed < 0.
            || trace.map_or(steps > MAX_STEPS, |t| t.reset)
        {
            self.reset(q, f);
        } else if let Some(t) = trace {
            times.extend_from_slice(&t.times);
        } else {
            times.extend((1..=steps).map(|k| ((k as f64 * DT - self.remainder) / elapsed) as f32));
            self.remainder = (self.remainder + elapsed - steps as f64 * DT).max(0.);
        }
        let profile = Material::from(&f.fit);
        if let Some(rod) = &self.rod {
            q.write_buffer(rod, 16, cast_slice(&f.wind.extend(profile.drag).to_array()));
        }
        if !f.samples.is_empty() {
            let pairs: Vec<_> = self
                .previous_samples
                .iter()
                .zip(f.samples.iter())
                .map(|(&a, &b)| [a, b])
                .collect();
            q.write_buffer(&self.samples, 0, cast_slice(&pairs));
        }
        let last = trace.map_or(0, |t| t.times.len().saturating_sub(1));
        let mut data = Vec::with_capacity(times.len() + 1);
        for (index, &alpha) in times.iter().enumerate() {
            data.push(profile.uniform(f, self.previous.unwrap(), alpha, index));
        }
        // Render roots in the exact display pose, even for a fractional last step.
        data.push(profile.uniform(f, f.pose, 1., last));
        q.write_buffer(&self.frames, 0, cast_slice(&data));
        for index in 0..data.len() {
            let draw = index == times.len();
            encoder.copy_buffer_to_buffer(
                &self.frames,
                (index * FRAME_BYTES) as u64,
                &self.uniform,
                0,
                FRAME_BYTES as u64,
            );
            if self.raster.is_some() {
                encoder.clear_buffer(&self.depths, 0, None);
            }
            let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                label: Some("tinyNeDO hair"),
                timestamp_writes: self
                    .profile
                    .as_mut()
                    .and_then(super::profile::Profile::pass),
            });
            if let Some(raster) = &self.raster {
                raster.run(&mut pass)
            }
            if draw {
                self.deform.run(&mut pass);
                continue;
            }
            self.predict.run(&mut pass);
            for _ in 0..profile.iterations {
                for kernel in &self.gradients {
                    kernel.run(&mut pass);
                }
                for kernel in self.network.stages() {
                    kernel.run(&mut pass);
                }
                self.accept.run(&mut pass);
                self.commit.run(&mut pass);
            }
            self.finish.run(&mut pass);
        }
        if let Some(profile) = &mut self.profile {
            profile.finish(encoder, times.len() as u32);
        }
        self.steps += times.len() as u64;
        self.previous = Some(f.pose);
        self.previous_samples = f.samples.clone();
        self.export.write(q, encoder, slice)?;
        check_fault(encoder, &self.health, &self.fault, &self.readback)
    }
}

struct Material {
    stride: usize,
    field: usize,
    iterations: usize,
    motion: [f32; 4],
    gravity: f32,
    drag: f32,
}

impl Material {
    fn from(fit: &Fit) -> Self {
        let (stride, omega, damping, offset, clearance, gravity, drag, iterations) = match fit.kind
        {
            Kind::Long => (25, 11., 10., 0.24, 0.017, 9.81, 0.012, 6),
            Kind::Ponytail => (15, 15., 12., 0.16, 0.020, 9.81, 0.013, 6),
            Kind::Braid => (19, 17., 14., 0.18, 0.026, 9.81, 0.017, 7),
            Kind::Short => (4, 92., 52., 0.008, 0.001, 2.1, 0.007, 5),
            Kind::Afro => (1, 42., 32., 0.018, 0.001, 3.8, 0., 7),
        };
        let motion = [
            (-damping * fit.settings.damping * DT as f32).exp(),
            omega * omega * fit.settings.stiffness,
            offset * fit.scale,
            clearance * fit.scale,
        ];
        Self {
            stride,
            field: if fit.kind.flowing() { FIELD } else { 0 },
            iterations,
            motion,
            gravity,
            drag,
        }
    }

    // Bound the quadratic energy of a simultaneous proposal by the absolute
    // row sums of its stretch and bend terms plus the inertial diagonal.
    // The upper bound for an axial spring is k even under compression.
    fn inverse_bounds(&self, fit: &Fit) -> Vec<f32> {
        let g = &fit.guides;
        let mut values: Vec<_> = g
            .mass
            .iter()
            .map(|m| m * ((DT as f32).recip().powi(2) + self.motion[1]))
            .collect();
        let rods = &g.rods;
        for (&[a, b], stretch) in rods.segments.iter().zip(&rods.stretch) {
            for i in [a, b] {
                values[i as usize] += 2. * stretch[1];
            }
        }
        for (&[a, b, c, _], &[k, l, r, _]) in rods.bends.iter().zip(&rods.curvature) {
            let sum = l.recip() + r.recip();
            for (id, term) in [(a, l.recip()), (b, sum), (c, r.recip())] {
                values[id as usize] += k * term * 2. * sum;
            }
        }
        values.into_iter().map(f32::recip).collect()
    }

    fn uniform(&self, f: &Input, old: Pose, a: f32, index: usize) -> [[f32; 4]; WORDS] {
        let interpolate = |from: Mat4, to: Mat4| {
            if a >= 1. {
                return to;
            }
            let (_, r, p) = from.to_scale_rotation_translation();
            let (_, s, q) = to.to_scale_rotation_translation();
            Mat4::from_rotation_translation(r.slerp(s, a), p.lerp(q, a))
        };
        let head = interpolate(old.head, f.pose.head);
        let torso = interpolate(old.torso, f.pose.torso);
        let mut words = [[0.; 4]; WORDS];
        for (slot, mat) in words[..16].as_chunks_mut::<4>().0.iter_mut().zip([
            head,
            torso,
            torso.inverse(),
            f.inverse,
        ]) {
            slot.copy_from_slice(&mat.to_cols_array_2d());
        }
        for (i, c) in old.capsules.iter().enumerate() {
            words[16 + i] = c.lerp(f.pose.capsules[i], a).to_array();
        }
        words[32] = self.motion;
        words[33] = f.wind.extend(self.gravity).to_array();
        words[34] = [
            self.stride as u32,
            self.field as u32,
            (index * f.fit.surface.stride) as u32,
            u32::from(matches!(f.fit.kind, Kind::Braid | Kind::Ponytail)),
        ]
        .map(f32::from_bits);
        words[35] = [a, f.fit.scale, DT as f32, 0.018 * f.fit.scale];
        words[36] = f.fit.chest.extend(1.).to_array();
        words
    }
}

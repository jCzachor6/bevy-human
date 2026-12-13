//! The trained v3 V-cycle. The two partitions use upstream's ordered breadth-first traversal.
use super::{
    compiled::{Compiled, GraphState, Hierarchy, Kind},
    *,
};
use std::collections::{BTreeSet, VecDeque};

pub(in crate::cloth) struct Level {
    ids: Vec<u32>,
    members: Vec<[u32; 17]>,
    graph: Rows,
}

impl Level {
    pub(in crate::cloth) fn build(fine: &Rows) -> Self {
        let count = fine.offsets.len() - 1;
        let neighbors =
            |i: usize| &fine.indices[fine.offsets[i] as usize..fine.offsets[i + 1] as usize];
        let mut ids = vec![u32::MAX; count];
        let mut members = Vec::new();
        let mut queue = VecDeque::new();
        for seed in 0..count {
            if ids[seed] != u32::MAX {
                continue;
            }
            let cluster = members.len() as u32;
            let mut list = [0; 17];
            list[1] = seed as u32;
            ids[seed] = cluster;
            queue.clear();
            queue.push_back(seed);
            let mut size = 1;
            'cluster: while let Some(node) = queue.pop_front() {
                for &v in neighbors(node) {
                    if size == 16 {
                        break 'cluster;
                    }
                    if ids[v as usize] == u32::MAX {
                        ids[v as usize] = cluster;
                        queue.push_back(v as usize);
                        size += 1;
                        list[size] = v;
                    }
                }
            }
            list[0] = size as u32;
            members.push(list);
        }
        let mut rows: Vec<_> = (0..members.len() as u32)
            .map(|i| BTreeSet::from([i]))
            .collect();
        for (i, &id) in ids.iter().enumerate() {
            for &v in neighbors(i) {
                rows[id as usize].insert(ids[v as usize]);
            }
        }
        Self {
            ids,
            members,
            graph: Rows::from_rows(
                rows.into_iter()
                    .map(|row| row.into_iter().collect())
                    .collect(),
            ),
        }
    }
    /// The tables that `Network::new` passes to the generated modules for a fine graph.
    pub(in crate::cloth) fn tables(fine: &Rows) -> Hierarchy {
        let coarse = Level::build(fine);
        let sup = Level::build(&coarse.graph);
        Level::hierarchy(fine, &coarse, &sup)
    }

    /// The tables of the generated modules for this fine graph and its two levels.
    pub(in crate::cloth) fn hierarchy(fine: &Rows, coarse: &Level, sup: &Level) -> Hierarchy {
        let inverse = |level: &Level| -> Vec<f32> {
            level.members.iter().map(|m| 1.0 / m[0] as f32).collect()
        };
        Hierarchy {
            fine: fine.clone(),
            cluster_id: coarse.ids.clone(),
            cluster_inv: inverse(coarse),
            coarse: coarse.graph.clone(),
            super_id: sup.ids.clone(),
            super_inv: inverse(sup),
            supers: sup.graph.clone(),
        }
    }

    /// The two levels use the same operations with independent learned tensors.
    /// Return the intermediate state for the next, coarser level.
    fn stages(
        &self,
        d: &w::Device,
        p: &Programs,
        tensors: [u32; 2],
        input: &Buffer,
        residual: &Buffer,
    ) -> (Buffer, [Dispatch; 4]) {
        let n = self.members.len();
        let ids = buffer(d, "cluster IDs", &self.ids, STORAGE);
        let members = buffer(d, "cluster members", &self.members, STORAGE);
        let rows = buffer(d, "cluster row offsets", &self.graph.offsets, STORAGE);
        let neighbors = buffer(d, "neighbor clusters", &self.graph.indices, STORAGE);
        let pooled = alloc(d, "restricted features", n * 128, STORAGE);
        let hidden = alloc(d, "cluster hidden features", n * 128, STORAGE);
        let correction = alloc(d, "cluster correction", n * 128, STORAGE);
        let restriction = p.bind(
            d,
            "restrict_clusters",
            &[(4, &members), (5, input), (6, &pooled)],
            n as u32,
        );
        let hop = |index: usize, src: &Buffer, dst: &Buffer| {
            let parameters = buffer(
                d,
                "graph tensor and activation",
                &[tensors[index], (index == 0) as u32, 0, 0],
                UNIFORM,
            );
            p.bind(
                d,
                "graph_hop",
                &[
                    (0, &parameters),
                    (1, &p.weights),
                    (2, &rows),
                    (3, &neighbors),
                    (5, src),
                    (6, dst),
                ],
                n as u32,
            )
        };
        let first = hop(0, &pooled, &hidden);
        let second = hop(1, &hidden, &correction);
        let prolong = p.bind(
            d,
            "prolong_clusters",
            &[(5, &correction), (6, residual), (7, &ids)],
            self.ids.len() as u32,
        );
        (hidden, [restriction, first, second, prolong])
    }
}

/// The network kernels that run for a solver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::cloth) enum Active {
    Existing,
    Generated(Kind),
}

pub(in crate::cloth) struct Network {
    existing: Vec<Dispatch>,
    generated: Option<(Kind, Vec<Dispatch>)>,
    /// Bytes of the buffers that the generated kernels add to this network.
    generated_bytes: u64,
    active: Active,
    plans: Vec<(usize, Hierarchy)>,
    gradient: Buffer,
    pub update: Buffer,
    pub raw: Buffer,
    pub last_grad: Buffer,
    pub last_update: Buffer,
    pub controllers: Vec<Buffer>,
}

impl Network {
    pub fn new(
        d: &w::Device,
        p: &Programs,
        graphs: &[(usize, &Rows)],
        total: usize,
        gradient: &Buffer,
    ) -> Self {
        let raw = alloc(d, "masked gradient history input", total * 16, STORAGE);
        let last_grad = alloc(d, "accepted gradient history", total * 16, STORAGE);
        let last_update = alloc(d, "accepted displacement history", total * 16, STORAGE);

        let update = alloc(d, "tinyNeDO displacement", total * 16, STORAGE);
        let mut stages = Vec::new();
        let mut controllers = Vec::new();
        let mut plans = Vec::new();
        // Keep separate gradient normalization and learned step scales for
        // cloth and solids. Both passes read the same contact gradient.
        for &(start, graph) in graphs {
            let controller = alloc(d, "current and next log scale", 32, STORAGE);
            let n = graph.offsets.len() - 1;
            let coarse = Level::build(graph);
            let sup = Level::build(&coarse.graph);
            plans.push((start, Level::hierarchy(graph, &coarse, &sup)));
            let blocks = (n as u32).div_ceil(64);
            let tiles = (n as u32).div_ceil(16);
            let shape = buffer(
                d,
                "tinyNeDO graph dimensions",
                &[n as u32, blocks, start as u32, 0],
                UNIFORM,
            );
            let fine_offsets = buffer(d, "fine row offsets", &graph.offsets, STORAGE);
            let fine_neighbors = buffer(d, "fine neighbors", &graph.indices, STORAGE);
            let stats = alloc(d, "fine reduction partials", blocks as usize * 16, STORAGE);
            let hidden = alloc(d, "fine hidden state", n * 128, STORAGE);
            let value = alloc(d, "fine value channels", n * 128, STORAGE);
            let direction = alloc(d, "fine update direction", n * 16, STORAGE);
            let pool = alloc(d, "normalized fine channels", n * 128, STORAGE);
            // Offsets are scalar indices into tiny_nedo_v3_w32.manifest.json.
            let (coarse_hidden, [restrict, coarse1, coarse2, prolong]) =
                coarse.stages(d, p, [9160, 10216], &value, &hidden);
            let (_, [super_restrict, super1, super2, super_prolong]) =
                sup.stages(d, p, [11272, 12328], &coarse_hidden, &coarse_hidden);
            stages.extend([
                p.bind(
                    d,
                    "nedo_reduce",
                    &[(0, &shape), (4, gradient), (5, &raw), (10, &stats)],
                    blocks,
                ),
                p.bind(
                    d,
                    "nedo_encode",
                    &[
                        (0, &shape),
                        (1, &p.weights),
                        (5, &raw),
                        (6, &last_grad),
                        (7, &last_update),
                        (8, &controller),
                        (10, &stats),
                        (11, &hidden),
                        (12, &value),
                    ],
                    tiles,
                ),
                restrict,
                coarse1,
                super_restrict,
                super1,
                super2,
                super_prolong,
                coarse2,
                prolong,
                p.bind(
                    d,
                    "nedo_update",
                    &[
                        (0, &shape),
                        (1, &p.weights),
                        (2, &fine_offsets),
                        (3, &fine_neighbors),
                        (11, &hidden),
                        (12, &value),
                        (13, &direction),
                        (14, &pool),
                    ],
                    tiles,
                ),
                p.bind(
                    d,
                    "nedo_finish",
                    &[
                        (0, &shape),
                        (1, &p.weights),
                        (5, &raw),
                        (8, &controller),
                        (9, &update),
                        (13, &direction),
                        (14, &pool),
                    ],
                    1,
                ),
            ]);
            controllers.push(controller);
        }
        Self {
            existing: stages,
            generated: None,
            generated_bytes: 0,
            active: Active::Existing,
            plans,
            gradient: gradient.clone(),
            update,
            raw,
            last_grad,
            last_update,
            controllers,
        }
    }

    /// The kernels of one forward pass for every graph, in order.
    pub(super) fn stages(&self) -> &[Dispatch] {
        match (&self.active, &self.generated) {
            (Active::Generated(kind), Some((built, stages))) if kind == built => stages,
            _ => &self.existing,
        }
    }

    pub fn active(&self) -> Active {
        self.active
    }

    /// GPU milliseconds per forward of the existing and of the generated kernels on this network's
    /// own buffers. Each sample is one timed pass of `forwards` dependent forwards. All passes go
    /// into one submission, alternating the kernels, so that the GPU does not idle between
    /// samples. The first pair is a warm-up. Returns the samples and the number of invalid
    /// (zero-length) samples. The selection is restored afterwards. Changes the scratch state.
    #[cfg(test)]
    pub fn benchmark(
        &mut self,
        d: &w::Device,
        q: &w::Queue,
        generated: &Compiled,
        forwards: u32,
        repeats: usize,
    ) -> Result<([Vec<f64>; 2], usize), String> {
        let restore = self.active;
        let passes = 2 * (repeats + 1);
        let set = d.create_query_set(&w::QuerySetDescriptor {
            label: None,
            ty: w::QueryType::Timestamp,
            count: 2 * passes as u32,
        });
        let resolve = alloc(
            d,
            "timestamps",
            16 * passes,
            Usage::QUERY_RESOLVE | Usage::COPY_SRC,
        );
        let mut encoder = d.create_command_encoder(&default());
        let mut order = Vec::new();
        for repeat in 0..=repeats {
            for index in [repeat % 2, 1 - repeat % 2] {
                self.select(d, (index == 1).then_some(generated))?;
                let slot = order.len() as u32;
                order.push((repeat, index));
                let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                    label: Some("tinyNeDO forward benchmark"),
                    timestamp_writes: Some(w::ComputePassTimestampWrites {
                        query_set: &set,
                        beginning_of_pass_write_index: Some(2 * slot),
                        end_of_pass_write_index: Some(2 * slot + 1),
                    }),
                });
                for _ in 0..forwards {
                    for stage in self.stages() {
                        stage.run(&mut pass);
                    }
                }
            }
        }
        encoder.resolve_query_set(&set, 0..2 * passes as u32, &resolve, 0);
        q.submit([encoder.finish()]);
        let words = super::tests::read(d, q, &resolve, 0, 4 * passes);
        let ticks: Vec<u64> = words
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[low, high]| low.to_bits() as u64 | (high.to_bits() as u64) << 32)
            .collect();
        let mut out = [Vec::new(), Vec::new()];
        let mut invalid = 0;
        for (slot, (repeat, index)) in order.into_iter().enumerate() {
            let (begin, end) = (ticks[2 * slot], ticks[2 * slot + 1]);
            if repeat == 0 {
                continue;
            }
            if end <= begin {
                invalid += 1;
                continue;
            }
            let ms = (end - begin) as f64 * q.get_timestamp_period() as f64 * 1e-6;
            out[index].push(ms / forwards as f64);
        }
        self.select(
            d,
            matches!(restore, Active::Generated(kind) if kind == generated.kind)
                .then_some(generated),
        )?;
        Ok((out, invalid))
    }

    /// Bytes of the buffers that the selected generated kernels added, 0 before the first selection.
    #[cfg(test)]
    pub fn generated_bytes(&self) -> u64 {
        self.generated_bytes
    }

    /// Start, vertices, clusters, supers, and the three CSR sizes of each graph.
    #[cfg(test)]
    pub fn graphs(&self) -> Vec<[usize; 7]> {
        self.plans
            .iter()
            .map(|(start, h)| {
                [
                    *start,
                    h.cluster_id.len(),
                    h.cluster_inv.len(),
                    h.super_inv.len(),
                    h.fine.indices.len(),
                    h.coarse.indices.len(),
                    h.supers.indices.len(),
                ]
            })
            .collect()
    }

    /// Choose the network kernels for the next forward. Call between solver steps only. Both
    /// choices read and write the same history and scale buffers, so the state carries over.
    /// On error the solver keeps the incumbent kernels.
    pub fn select(
        &mut self,
        d: &w::Device,
        generated: Option<&Compiled>,
    ) -> Result<Active, String> {
        let Some(compiled) = generated else {
            self.active = Active::Existing;
            return Ok(self.active);
        };
        if self.generated.as_ref().map(|(kind, _)| *kind) != Some(compiled.kind) {
            self.generated = None;
            self.active = Active::Existing;
            let mut stages = Vec::new();
            let mut bytes = 0;
            for (index, (start, hierarchy)) in self.plans.iter().enumerate() {
                let state = GraphState {
                    start: *start,
                    gradient: &self.gradient,
                    raw: &self.raw,
                    last_grad: &self.last_grad,
                    last_update: &self.last_update,
                    update: &self.update,
                    controller: &self.controllers[index],
                };
                let (graph, size) = compiled.stages(d, hierarchy, &state)?;
                stages.extend(graph);
                bytes += size;
            }
            self.generated = Some((compiled.kind, stages));
            self.generated_bytes = bytes;
        }
        self.active = Active::Generated(compiled.kind);
        Ok(self.active)
    }
    pub fn reset(&self, q: &w::Queue, total: usize) {
        let zeros = vec![[0.0f32; 4]; total];
        q.write_buffer(&self.last_grad, 0, cast_slice(&zeros));
        q.write_buffer(&self.last_update, 0, cast_slice(&zeros));
        let log = 1.0e-4f32.ln();
        for ctrl in &self.controllers {
            q.write_buffer(ctrl, 0, cast_slice(&[log, log, log, 0., log, log, log, 0.]));
        }
    }
}

#[test]
fn v_cycle_keeps_cluster_boundaries_and_disconnected_vertices() {
    use crate::cloth::topology::graph;
    // The first 18 vertices form a chain. Vertex 18 is isolated.
    let edges: Vec<_> = (0..17).map(|i| [i, i + 1]).collect();
    let coarse = Level::build(&graph(19, &edges));
    assert_eq!(&coarse.ids[..16], &[0; 16]);
    assert_eq!(&coarse.ids[16..], &[1, 1, 2]);
    assert_eq!(coarse.members[0][0], 16);
    assert_eq!(&coarse.members[1][..3], &[2, 16, 17]);
    assert_eq!(&coarse.members[2][..2], &[1, 18]);
    assert_eq!(coarse.graph.offsets, [0, 2, 4, 5]);
    assert_eq!(coarse.graph.indices, [0, 1, 0, 1, 2]);
    let top = Level::build(&coarse.graph);
    assert_eq!(top.ids, [0, 0, 1]);
    assert_eq!(top.graph.indices, [0, 1]);
}

//! The trained v3 V-cycle. The two partitions use upstream's ordered breadth-first traversal.
use super::*;
use std::collections::{BTreeSet, VecDeque};

struct Level {
    ids: Vec<u32>,
    members: Vec<[u32; 17]>,
    graph: Rows,
}

impl Level {
    fn build(fine: &Rows) -> Self {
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

pub(super) struct Network {
    pub stages: Vec<Dispatch>,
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
        // Keep separate gradient normalization and learned step scales for
        // cloth and solids. Both passes read the same contact gradient.
        for &(start, graph) in graphs {
            let controller = alloc(d, "current and next log scale", 32, STORAGE);
            let n = graph.offsets.len() - 1;
            let coarse = Level::build(graph);
            let sup = Level::build(&coarse.graph);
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
            stages,
            update,
            raw,
            last_grad,
            last_update,
            controllers,
        }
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

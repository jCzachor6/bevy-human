//! Numeric gates N2-N7 of `docs/tinynedo-integration/VALIDATION_PLAN.md` for the generated backends.
//!
//! The data comes from `tests/data/tinynedo-conformance.tnpk`: the A22 N=625 fixture and the six
//! upstream conformance packs with their FP32 goldens. `export_conformance_fixture` writes that file
//! from the research checkout.
use super::*;
use crate::cloth::gpu::compiled::{GraphState, Hierarchy};
use human_core::ContentDigest;
use std::{collections::BTreeMap, path::PathBuf};

pub(super) const SCENES: [&str; 6] = [
    "cloth_hang",
    "cloth_two_layer",
    "cloth_capsule",
    "cloth_sphere",
    "cloth_pin_drag",
    "jelly_tet",
];

#[derive(Clone, Debug)]
pub(super) enum Record {
    F32(Vec<f32>),
    U32(Vec<u32>),
    U8(Vec<u8>),
}

impl Record {
    pub fn f32(&self) -> &[f32] {
        match self {
            Record::F32(v) => v,
            _ => panic!("expected f32 record"),
        }
    }
    pub fn u32(&self) -> &[u32] {
        match self {
            Record::U32(v) => v,
            _ => panic!("expected u32 record"),
        }
    }
}

/// The TNPK container of upstream `conformance/lib/tnpk.mjs`, version 1.
pub(super) fn decode(data: &[u8]) -> BTreeMap<String, Record> {
    assert_eq!(&data[..4], b"TNPK");
    let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(word(4), 1);
    let pad = |n: usize| (n + 3) & !3;
    let mut out = BTreeMap::new();
    let mut at = 12;
    for _ in 0..word(8) {
        let len = word(at);
        at += 4;
        let name = String::from_utf8(data[at..at + len].to_vec()).unwrap();
        at += pad(len);
        let (kind, n) = (word(at), word(at + 4));
        at += 8;
        let bytes = n * if kind == 2 { 1 } else { 4 };
        let raw = &data[at..at + bytes];
        let record = match kind {
            0 => Record::F32(
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect(),
            ),
            1 => Record::U32(
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_le_bytes(*b))
                    .collect(),
            ),
            2 => Record::U8(raw.to_vec()),
            _ => panic!("unknown TNPK type {kind}"),
        };
        at += pad(bytes);
        out.insert(name, record);
    }
    out
}

fn encode(records: &BTreeMap<String, Record>) -> Vec<u8> {
    let mut out = b"TNPK".to_vec();
    out.extend(1u32.to_le_bytes());
    out.extend((records.len() as u32).to_le_bytes());
    let pad = |out: &mut Vec<u8>| out.resize(out.len().next_multiple_of(4), 0);
    for (name, record) in records {
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        pad(&mut out);
        let (kind, n, bytes): (u32, usize, Vec<u8>) = match record {
            Record::F32(v) => (0, v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect()),
            Record::U32(v) => (1, v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect()),
            Record::U8(v) => (2, v.len(), v.clone()),
        };
        out.extend(kind.to_le_bytes());
        out.extend((n as u32).to_le_bytes());
        out.extend(bytes);
        pad(&mut out);
    }
    out
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/tinynedo-conformance.tnpk")
}

pub(super) fn fixture() -> BTreeMap<String, Record> {
    let path = fixture_path();
    decode(&std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

/// Write the fixture from a research checkout: `TINYNEDO_RESEARCH_ROOT=<tinynedo-all-in>`.
#[test]
#[ignore = "writes tests/data from the research checkout"]
fn export_conformance_fixture() {
    let root =
        PathBuf::from(std::env::var_os("TINYNEDO_RESEARCH_ROOT").expect("TINYNEDO_RESEARCH_ROOT"));
    let compiler = root.join("artifacts/wave8/compiler");
    let conformance = root.join("artifacts/graph/upstream_tinyNeDO/conformance");
    let read = |p: PathBuf| std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let floats = |b: &[u8]| -> Vec<f32> {
        b.as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect()
    };
    let text = |s: String| Record::U8(s.into_bytes());
    let mut out = BTreeMap::new();
    let inputs = read(compiler.join("fixtures/inputs_N625.bin"));
    let update = read(compiler.join("rust_wgpu_example/rust_out_upd_N625.bin"));
    // NumPy 1.0 header: magic, version, u16 header length, then '<f4' data.
    let npy = read(compiler.join("out/literal_gen_nextls_N625.npy"));
    let header = 10 + u16::from_le_bytes([npy[8], npy[9]]) as usize;
    assert!(String::from_utf8_lossy(&npy[10..header]).contains("'<f4'"));
    out.insert("a22.inputs".into(), Record::F32(floats(&inputs)));
    out.insert("a22.update".into(), Record::F32(floats(&update)));
    out.insert(
        "a22.log_scale_next".into(),
        Record::F32(floats(&npy[header..])),
    );
    out.insert(
        "a22.inputs_sha256".into(),
        text(ContentDigest::of(&inputs).to_string()),
    );
    out.insert(
        "a22.update_sha256".into(),
        text(ContentDigest::of(&update).to_string()),
    );
    let keep = [
        "m.csr_row_ptr",
        "m.csr_neighbors",
        "m.cluster_id",
        "m.cluster_inv_size",
        "m.coarse_row_ptr",
        "m.coarse_neighbors",
        "m.super_id",
        "m.super_inv_size",
        "m.super_row_ptr",
        "m.super_neighbors",
        "k.grad_in",
        "k.last_grad",
        "k.last_update",
        "k.log_scale_in",
        "k2.grad_in",
        "k2.last_grad",
        "k2.last_update",
        "k2.log_scale_in",
    ];
    for scene in SCENES {
        let pack_bytes = read(conformance.join(format!("out/packs/{scene}.tnpk")));
        let gold_bytes = read(conformance.join(format!("goldens/f32/{scene}.tnpk")));
        let pack = decode(&pack_bytes);
        let gold = decode(&gold_bytes);
        for key in keep {
            out.insert(format!("{scene}.{key}"), pack[key].clone());
        }
        for key in [
            "fwd.update",
            "fwd.log_scale",
            "fwd2.update",
            "fwd2.log_scale",
            "meta.pack_fnv1a64",
        ] {
            out.insert(format!("{scene}.{key}"), gold[key].clone());
        }
        out.insert(
            format!("{scene}.pack_sha256"),
            text(ContentDigest::of(&pack_bytes).to_string()),
        );
        out.insert(
            format!("{scene}.golden_sha256"),
            text(ContentDigest::of(&gold_bytes).to_string()),
        );
    }
    let path = fixture_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, encode(&out)).unwrap();
}

/// A device with at least `limit` storage buffers per shader stage, if the adapter has them.
pub(super) fn device_with(limit: u32) -> Option<(w::Device, w::Queue)> {
    futures_lite::future::block_on(async {
        let adapter = w::Instance::new(w::InstanceDescriptor::new_without_display_handle())
            .request_adapter(&w::RequestAdapterOptions::default())
            .await
            .expect("a compute adapter");
        if adapter.limits().max_storage_buffers_per_shader_stage < limit {
            return None;
        }
        let required_limits = w::Limits {
            max_storage_buffers_per_shader_stage: limit,
            ..default()
        };
        Some(
            adapter
                .request_device(&w::DeviceDescriptor {
                    required_limits,
                    ..default()
                })
                .await
                .unwrap(),
        )
    })
}

/// One network input: per-vertex vec4 gradient (w >= 0.5 pinned), history and [current, next] scale.
#[derive(Clone)]
pub(super) struct Inputs {
    pub grad: Vec<f32>,
    pub last_grad: Vec<f32>,
    pub last_update: Vec<f32>,
    pub log_scale: [f32; 8],
}

impl Inputs {
    fn from_pack(f: &BTreeMap<String, Record>, scene: &str, set: &str) -> Self {
        let get = |k: &str| f[&format!("{scene}.{set}.{k}")].f32().to_vec();
        let ls = get("log_scale_in");
        Self {
            grad: get("grad_in"),
            last_grad: get("last_grad"),
            last_update: get("last_update"),
            log_scale: [ls[0], ls[1], ls[2], 0., ls[0], ls[1], ls[2], 0.],
        }
    }
}

#[derive(Debug)]
pub(super) struct Output {
    pub update: Vec<f32>,
    pub log_scale: [f32; 3],
}

/// Score like upstream `compare.mjs`: relLinf over xyz, max abs log-scale error, exact `w`.
pub(super) fn score(got: &Output, update: &[f32], log_scale: &[f32]) -> (f32, f32, bool, bool) {
    let mut diff = 0f32;
    let mut peak = 0f32;
    let mut w_exact = true;
    let mut finite = got.log_scale.iter().all(|v| v.is_finite());
    for (i, (&a, &b)) in got.update.iter().zip(update).enumerate() {
        finite &= a.is_finite();
        if i % 4 == 3 {
            w_exact &= a == b;
        } else {
            diff = diff.max((a - b).abs());
            peak = peak.max(b.abs());
        }
    }
    let rel = if peak > 0. { diff / peak } else { diff };
    let ls = got
        .log_scale
        .iter()
        .zip(log_scale)
        .map(|(a, b)| (a - b).abs())
        .fold(0f32, f32::max);
    (rel, ls, w_exact, finite && got.update.len() == update.len())
}

fn upload(
    d: &w::Device,
    q: &w::Queue,
    net: &Network,
    case: &Inputs,
    start: usize,
    controller: usize,
) {
    q.write_buffer(
        &net.last_grad,
        start as u64 * 16,
        cast_slice(&case.last_grad),
    );
    q.write_buffer(
        &net.last_update,
        start as u64 * 16,
        cast_slice(&case.last_update),
    );
    q.write_buffer(&net.controllers[controller], 0, cast_slice(&case.log_scale));
    let _ = d;
}

fn submit(d: &w::Device, q: &w::Queue, stages: &[Dispatch]) {
    let mut encoder = d.create_command_encoder(&default());
    {
        let mut pass = encoder.begin_compute_pass(&default());
        for stage in stages {
            stage.run(&mut pass);
        }
    }
    q.submit([encoder.finish()]);
}

/// One forward through the production `Network` host: bevy-human builds the hierarchy.
pub(super) fn network_forward(
    d: &w::Device,
    q: &w::Queue,
    p: &Programs,
    generated: Option<&Compiled>,
    graph: &Rows,
    case: &Inputs,
) -> Output {
    let n = graph.offsets.len() - 1;
    let grad = buffer(d, "test gradient", &case.grad, STORAGE);
    let mut net = Network::new(d, p, &[(0, graph)], n, &grad);
    net.select(d, generated).unwrap();
    upload(d, q, &net, case, 0, 0);
    submit(d, q, net.stages());
    let scale = read(d, q, &net.controllers[0], 16, 3);
    Output {
        update: read(d, q, &net.update, 0, 4 * n),
        log_scale: [scale[0], scale[1], scale[2]],
    }
}

/// One forward through `Compiled::stages` with an injected hierarchy.
pub(super) fn hierarchy_forward(
    d: &w::Device,
    q: &w::Queue,
    compiled: &Compiled,
    h: &Hierarchy,
    case: &Inputs,
) -> Output {
    let n = h.cluster_id.len();
    let state = [
        buffer(d, "gradient", &case.grad, STORAGE),
        alloc(d, "raw", n * 16, STORAGE),
        buffer(d, "last gradient", &case.last_grad, STORAGE),
        buffer(d, "last update", &case.last_update, STORAGE),
        alloc(d, "update", n * 16, STORAGE),
        buffer(d, "log scale", &case.log_scale, STORAGE),
    ];
    let (stages, _) = compiled
        .stages(
            d,
            h,
            &GraphState {
                start: 0,
                gradient: &state[0],
                raw: &state[1],
                last_grad: &state[2],
                last_update: &state[3],
                update: &state[4],
                controller: &state[5],
            },
        )
        .unwrap();
    submit(d, q, &stages);
    let scale = read(d, q, &state[5], 16, 3);
    Output {
        update: read(d, q, &state[4], 0, 4 * n),
        log_scale: [scale[0], scale[1], scale[2]],
    }
}

fn rows(offsets: &[u32], indices: &[u32]) -> Rows {
    Rows {
        offsets: offsets.to_vec(),
        indices: indices.to_vec(),
    }
}

fn pack_hierarchy(f: &BTreeMap<String, Record>, scene: &str) -> Hierarchy {
    let u = |k: &str| f[&format!("{scene}.m.{k}")].u32().to_vec();
    let x = |k: &str| f[&format!("{scene}.m.{k}")].f32().to_vec();
    Hierarchy {
        fine: rows(&u("csr_row_ptr"), &u("csr_neighbors")),
        cluster_id: u("cluster_id"),
        cluster_inv: x("cluster_inv_size"),
        coarse: rows(&u("coarse_row_ptr"), &u("coarse_neighbors")),
        super_id: u("super_id"),
        super_inv: x("super_inv_size"),
        supers: rows(&u("super_row_ptr"), &u("super_neighbors")),
    }
}

fn bevy_hierarchy(fine: &Rows) -> Hierarchy {
    Level::tables(fine)
}

/// Port of research `cloth_train_hierarchy(25, 25)` (patch-4 clusters and supers). Test data only.
fn patch_hierarchy() -> Hierarchy {
    let (nx, ny, patch) = (25u32, 25u32, 4u32);
    let n = (nx * ny) as usize;
    let (cx, cy) = (nx.div_ceil(patch), ny.div_ceil(patch));
    let snx = cx.div_ceil(patch);
    let mut cid = vec![0u32; n];
    for i in 0..nx {
        for j in 0..ny {
            cid[(i * ny + j) as usize] = (i / patch) * cy + (j / patch);
        }
    }
    let c1 = (cx * cy) as usize;
    let mut sid = vec![0u32; c1];
    for cj in 0..cy {
        for ci in 0..cx {
            sid[(cj * cx + ci) as usize] = (cj / patch) * snx + (ci / patch);
        }
    }
    let mut adjacency: Vec<std::collections::BTreeSet<u32>> =
        (0..n as u32).map(|i| [i].into()).collect();
    for i in 0..nx - 1 {
        for j in 0..ny - 1 {
            let (a, b, c, e) = (
                i * ny + j,
                (i + 1) * ny + j,
                i * ny + j + 1,
                (i + 1) * ny + j + 1,
            );
            let faces = if (i + j) % 2 == 0 {
                [[a, b, e], [a, e, c]]
            } else {
                [[a, b, c], [b, e, c]]
            };
            for f in faces {
                for (x, y) in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
                    adjacency[x as usize].insert(y);
                    adjacency[y as usize].insert(x);
                }
            }
        }
    }
    let csr = |sets: Vec<std::collections::BTreeSet<u32>>| {
        Rows::from_rows(sets.into_iter().map(|s| s.into_iter().collect()).collect())
    };
    let fine = csr(adjacency);
    let union = |graph: &Rows, assign: &[u32], count: usize| {
        let mut sets: Vec<std::collections::BTreeSet<u32>> =
            (0..count as u32).map(|i| [i].into()).collect();
        for u in 0..assign.len() {
            for &v in &graph.indices[graph.offsets[u] as usize..graph.offsets[u + 1] as usize] {
                let (a, b) = (assign[u], assign[v as usize]);
                sets[a as usize].insert(b);
                sets[b as usize].insert(a);
            }
        }
        csr(sets)
    };
    let coarse = union(&fine, &cid, c1);
    let c2 = *sid.iter().max().unwrap() as usize + 1;
    let supers = union(&coarse, &sid, c2);
    let inverse = |assign: &[u32], count: usize| {
        let mut sizes = vec![0u32; count];
        for &a in assign {
            sizes[a as usize] += 1;
        }
        sizes.iter().map(|&k| 1.0 / k.max(1) as f32).collect()
    };
    Hierarchy {
        fine,
        cluster_inv: inverse(&cid, c1),
        cluster_id: cid,
        coarse,
        super_inv: inverse(&sid, c2),
        super_id: sid,
        supers,
    }
}

fn fused_device() -> (w::Device, w::Queue) {
    device_with(10).expect("an adapter with 10 storage buffers per shader stage")
}

#[test]
#[ignore = "requires a native compute device and tests/data/tinynedo-conformance.tnpk"]
fn n2_a22_fixture_through_the_production_host() {
    let f = fixture();
    let h = patch_hierarchy();
    // The research Rust host printed these checksums for the same hierarchy.
    let sum = |v: &[u32]| v.iter().map(|&x| x as u64).sum::<u64>();
    assert_eq!((h.cluster_inv.len(), h.super_inv.len()), (49, 4));
    assert_eq!(
        (
            h.fine.indices.len(),
            h.coarse.indices.len(),
            h.supers.indices.len()
        ),
        (4177, 289, 14)
    );
    assert_eq!(
        (sum(&h.fine.offsets), sum(&h.fine.indices)),
        (1_307_401, 1_303_224)
    );
    assert_eq!((sum(&h.cluster_id), sum(&h.super_id)), (13_200, 63));
    let inputs = f["a22.inputs"].f32();
    let n = 625;
    let case = Inputs {
        grad: inputs[..4 * n].to_vec(),
        last_grad: inputs[4 * n..8 * n].to_vec(),
        last_update: inputs[8 * n..12 * n].to_vec(),
        log_scale: inputs[12 * n..].try_into().unwrap(),
    };
    let expected = f["a22.update"].f32();
    let next = f["a22.log_scale_next"].f32();
    let (d, q) = fused_device();
    for kind in Kind::ALL {
        let c = Compiled::new(&d, kind).unwrap();
        let got = hierarchy_forward(&d, &q, &c, &h, &case);
        let (rel, ls, w_exact, finite) = score(&got, expected, next);
        let bitwise = got
            .update
            .iter()
            .zip(expected)
            .all(|(a, b)| a.to_bits() == b.to_bits());
        let sha = ContentDigest::of(cast_slice::<f32, u8>(&got.update)).to_string();
        eprintln!(
            "N2 {} relLinf {rel:e} log_scale {ls:e} w_exact {w_exact} bitwise {bitwise} sha {sha}",
            kind.name()
        );
        assert!(
            finite && w_exact && rel <= 3e-5 && ls <= 1e-4,
            "{}",
            kind.name()
        );
    }
}

/// The six upstream packs: gate N3. Prints one line per scene, hierarchy and backend.
#[test]
#[ignore = "requires a native compute device and tests/data/tinynedo-conformance.tnpk"]
fn n3_six_upstream_packs() {
    let f = fixture();
    let (d, q) = fused_device();
    let p = Programs::new(&d).unwrap();
    let compiled: Vec<_> = Kind::ALL
        .iter()
        .map(|&k| Compiled::new(&d, k).unwrap())
        .collect();
    let mut failures = Vec::new();
    for scene in SCENES {
        let pack = pack_hierarchy(&f, scene);
        let ours = bevy_hierarchy(&pack.fine);
        let same = ours.cluster_id == pack.cluster_id
            && ours.coarse.offsets == pack.coarse.offsets
            && ours.coarse.indices == pack.coarse.indices
            && ours.super_id == pack.super_id
            && ours.supers.offsets == pack.supers.offsets
            && ours.supers.indices == pack.supers.indices
            && ours.cluster_inv == pack.cluster_inv
            && ours.super_inv == pack.super_inv;
        eprintln!(
            "N3 {scene} N={} C1={} C2={} bevy hierarchy identical to pack: {same}",
            pack.cluster_id.len(),
            pack.cluster_inv.len(),
            pack.super_inv.len()
        );
        for (set, key, limit) in [("k", "fwd", 3e-5), ("k2", "fwd2", 1.5e-4)] {
            let case = Inputs::from_pack(&f, scene, set);
            let gold = f[&format!("{scene}.{key}.update")].f32();
            let gold_ls = f[&format!("{scene}.{key}.log_scale")].f32();
            let mut runs = vec![(
                "existing/bevy".to_string(),
                network_forward(&d, &q, &p, None, &pack.fine, &case),
            )];
            for c in &compiled {
                runs.push((
                    format!("{}/pack", c.kind.name()),
                    hierarchy_forward(&d, &q, c, &pack, &case),
                ));
                runs.push((
                    format!("{}/bevy", c.kind.name()),
                    network_forward(&d, &q, &p, Some(c), &pack.fine, &case),
                ));
            }
            for (name, got) in runs {
                let (rel, ls, w_exact, finite) = score(&got, gold, gold_ls);
                let pass = finite && w_exact && rel <= limit && ls <= 1e-4;
                eprintln!(
                    "N3 {scene} {key} {name} relLinf {rel:e} log_scale {ls:e} w_exact {w_exact} finite {finite} {}",
                    if pass { "PASS" } else { "FAIL" }
                );
                if !pass {
                    failures.push(format!("{scene} {key} {name}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// Gate N7: a device created at 8 storage buffers per stage runs fallback8 and rejects the fused layout.
#[test]
#[ignore = "requires a native compute device and tests/data/tinynedo-conformance.tnpk"]
fn n7_limit_eight_device_runs_fallback8_only() {
    let (d, q) = device_with(8).unwrap();
    assert_eq!(d.limits().max_storage_buffers_per_shader_stage, 8);
    for kind in [Kind::Specialized, Kind::Dense] {
        let error = Compiled::new(&d, kind).err().unwrap();
        assert!(error.contains("needs 10 storage buffers"), "{error}");
    }
    // wgpu validation rejects the fused entry independently of the check above.
    let scopes = allocation_scopes(&d);
    let groups = [&[0u32, 1, 4][..], &[0, 2, 3, 4], &[0, 1, 2, 5]];
    let layouts: Vec<_> = groups
        .iter()
        .enumerate()
        .map(|(g, bindings)| {
            let entries: Vec<_> = bindings
                .iter()
                .map(|&binding| w::BindGroupLayoutEntry {
                    binding,
                    visibility: w::ShaderStages::COMPUTE,
                    ty: w::BindingType::Buffer {
                        ty: if (g, binding) == (0, 0) {
                            w::BufferBindingType::Uniform
                        } else {
                            w::BufferBindingType::Storage { read_only: false }
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
                label: None,
                entries: &entries,
            })
        })
        .collect();
    let _layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &layouts.iter().map(Some).collect::<Vec<_>>(),
        immediate_size: 0,
    });
    let error = check_allocation(scopes).expect_err("the fused layout must fail at limit 8");
    eprintln!(
        "N7 fused layout at limit 8: {}",
        error.lines().next().unwrap_or_default()
    );
    let c = Compiled::new(&d, Kind::Fallback8).unwrap();
    let p = Programs::new(&d).unwrap();
    let f = fixture();
    for scene in SCENES {
        let pack = pack_hierarchy(&f, scene);
        for (set, key, limit) in [("k", "fwd", 3e-5), ("k2", "fwd2", 1.5e-4)] {
            let case = Inputs::from_pack(&f, scene, set);
            let got = network_forward(&d, &q, &p, Some(&c), &pack.fine, &case);
            let (rel, ls, w_exact, finite) = score(
                &got,
                f[&format!("{scene}.{key}.update")].f32(),
                f[&format!("{scene}.{key}.log_scale")].f32(),
            );
            eprintln!(
                "N7 {scene} {key} fallback8@8 relLinf {rel:e} log_scale {ls:e} w_exact {w_exact}"
            );
            assert!(
                finite && w_exact && rel <= limit && ls <= 1e-4,
                "{scene} {key}"
            );
        }
    }
}

/// Deterministic values in [-1, 1).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

/// A triangulated strip of `n` vertices in rows of `width`, plus optional isolated vertices.
fn strip(n: usize, width: usize, isolated: usize) -> Rows {
    let mut edges = Vec::new();
    for i in 0..n {
        let (row, col) = (i / width, i % width);
        if col + 1 < width && i + 1 < n {
            edges.push([i as u32, i as u32 + 1]);
        }
        if i + width < n {
            edges.push([i as u32, (i + width) as u32]);
            if col + 1 < width && i + width + 1 < n {
                edges.push([i as u32, (i + width + 1) as u32]);
            }
        }
        let _ = row;
    }
    crate::cloth::topology::graph(n + isolated, &edges)
}

fn random_inputs(n: usize, seed: u64, magnitude: f32, pinned: f32, log_scale: f32) -> Inputs {
    let mut r = Lcg(seed);
    let mut grad = Vec::with_capacity(4 * n);
    let mut last_grad = Vec::with_capacity(4 * n);
    let mut last_update = Vec::with_capacity(4 * n);
    for _ in 0..n {
        let pin = if (r.next() * 0.5 + 0.5) < pinned {
            1.0
        } else {
            0.0
        };
        grad.extend([
            r.next() * magnitude,
            r.next() * magnitude,
            r.next() * magnitude,
            pin,
        ]);
        last_grad.extend([
            r.next() * magnitude,
            r.next() * magnitude,
            r.next() * magnitude,
            0.,
        ]);
        last_update.extend([r.next() * 1e-4, r.next() * 1e-4, r.next() * 1e-4, 0.]);
    }
    let l = log_scale;
    Inputs {
        grad,
        last_grad,
        last_update,
        log_scale: [l, l, l, 0., l, l, l, 0.],
    }
}

/// Saturated output scales use the forward limit, others the small-input limit of upstream.
fn limit_for(reference: &Output) -> f32 {
    if reference.log_scale.iter().all(|&v| v <= -11.5 || v >= 0.5) {
        3e-5
    } else {
        1.5e-4
    }
}

/// Gate N5: generated kernels against the incumbent FP32 kernels on identical inputs.
#[test]
#[ignore = "requires a native compute device"]
fn n5_edge_cases_match_the_incumbent_fp32_network() {
    let (d, q) = fused_device();
    assert!(!d.features().contains(w::Features::SHADER_F16));
    let p = Programs::new(&d).unwrap();
    let compiled: Vec<_> = Kind::ALL
        .iter()
        .map(|&k| Compiled::new(&d, k).unwrap())
        .collect();
    let cases: Vec<(&str, Rows, Inputs)> = vec![
        (
            "one vertex",
            strip(1, 1, 0),
            random_inputs(1, 1, 1.0, 0.0, -9.0),
        ),
        (
            "isolated vertex",
            strip(17, 17, 1),
            random_inputs(18, 2, 1.0, 0.0, -9.0),
        ),
        (
            "all pinned",
            strip(40, 8, 0),
            random_inputs(40, 3, 1.0, 1.1, -9.0),
        ),
        (
            "N=63",
            strip(63, 9, 0),
            random_inputs(63, 4, 1.0, 0.1, -9.0),
        ),
        (
            "N=64",
            strip(64, 8, 0),
            random_inputs(64, 5, 1.0, 0.1, -9.0),
        ),
        (
            "N=65",
            strip(65, 13, 0),
            random_inputs(65, 6, 1.0, 0.1, -9.0),
        ),
        (
            "N=640",
            strip(640, 32, 0),
            random_inputs(640, 7, 1.0, 0.1, -9.0),
        ),
        (
            "N=1000 with isolated",
            strip(997, 31, 3),
            random_inputs(1000, 8, 1.0, 0.2, -9.0),
        ),
        (
            "near-zero gradient",
            strip(100, 10, 0),
            random_inputs(100, 9, 1e-30, 0.1, -9.0),
        ),
        (
            "zero gradient",
            strip(100, 10, 0),
            random_inputs(100, 10, 0.0, 0.1, -9.0),
        ),
        (
            "scale at lower clamp",
            strip(100, 10, 0),
            random_inputs(100, 11, 1.0, 0.1, -11.5),
        ),
        (
            "scale at upper clamp",
            strip(100, 10, 0),
            random_inputs(100, 12, 1.0, 0.1, 0.5),
        ),
        (
            "large gradient",
            strip(100, 10, 0),
            random_inputs(100, 13, 1e6, 0.1, -3.0),
        ),
    ];
    let mut failures = Vec::new();
    for (name, graph, case) in &cases {
        let reference = network_forward(&d, &q, &p, None, graph, case);
        let limit = limit_for(&reference);
        if *name == "all pinned" {
            assert!(reference.update.iter().all(|&v| v == 0.0));
        }
        for c in &compiled {
            let got = network_forward(&d, &q, &p, Some(c), graph, case);
            let (rel, ls, w_exact, finite) = score(&got, &reference.update, &reference.log_scale);
            let pass = finite && w_exact && rel <= limit && ls <= 1e-4;
            eprintln!(
                "N5 {name} {} relLinf {rel:e} (limit {limit:e}) log_scale {ls:e} w_exact {w_exact} {}",
                c.kind.name(),
                if pass { "PASS" } else { "FAIL" }
            );
            if !pass {
                failures.push(format!("{name} {}", c.kind.name()));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// Gate N5: ten dependent forwards. Accepted history and the committed scale feed the next input.
#[test]
#[ignore = "requires a native compute device"]
fn n5_accepted_history_evolves_like_the_incumbent() {
    let (d, q) = fused_device();
    let p = Programs::new(&d).unwrap();
    let compiled: Vec<_> = Kind::ALL
        .iter()
        .map(|&k| Compiled::new(&d, k).unwrap())
        .collect();
    let graph = strip(278, 17, 0);
    let n = 278;
    let run = |generated: Option<&Compiled>| -> Vec<Output> {
        let first = random_inputs(n, 21, 1.0, 0.15, 1e-4f32.ln());
        let grad = buffer(&d, "gradient", &first.grad, STORAGE);
        let mut net = Network::new(&d, &p, &[(0, &graph)], n, &grad);
        net.select(&d, generated).unwrap();
        // A reset writes zero history and ln(1e-4) to both slots.
        net.reset(&q, n);
        let commit = p.grouped(
            &d,
            "dat_commit_scale",
            &[&[], &[(7, &net.controllers[0])]],
            1,
        );
        let mut outputs = Vec::new();
        for step in 0..10u64 {
            let mut g = random_inputs(n, 100 + step, 0.6f32.powi(step as i32), 0.0, 0.0).grad;
            for (i, v) in g.iter_mut().enumerate() {
                if i % 4 == 3 {
                    *v = first.grad[i];
                }
            }
            q.write_buffer(&grad, 0, cast_slice(&g));
            let mut encoder = d.create_command_encoder(&default());
            {
                let mut pass = encoder.begin_compute_pass(&default());
                for stage in net.stages() {
                    stage.run(&mut pass);
                }
            }
            // Accept the full proposal, as dat_apply_and_accept does without a contact.
            encoder.copy_buffer_to_buffer(&net.raw, 0, &net.last_grad, 0, (n * 16) as u64);
            encoder.copy_buffer_to_buffer(&net.update, 0, &net.last_update, 0, (n * 16) as u64);
            commit.run(&mut encoder.begin_compute_pass(&default()));
            q.submit([encoder.finish()]);
            let scale = read(&d, &q, &net.controllers[0], 0, 3);
            outputs.push(Output {
                update: read(&d, &q, &net.update, 0, 4 * n),
                log_scale: [scale[0], scale[1], scale[2]],
            });
        }
        outputs
    };
    let reference = run(None);
    let mut failures = Vec::new();
    for c in &compiled {
        for (step, (got, want)) in run(Some(c)).iter().zip(&reference).enumerate() {
            let limit = limit_for(want);
            let (rel, ls, w_exact, finite) = score(got, &want.update, &want.log_scale);
            let pass = finite && w_exact && rel <= limit && ls <= 1e-4;
            eprintln!(
                "N5 history step {step} {} relLinf {rel:e} log_scale {ls:e} committed {:?} {}",
                c.kind.name(),
                got.log_scale,
                if pass { "PASS" } else { "FAIL" }
            );
            if !pass {
                failures.push(format!("step {step} {}", c.kind.name()));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// Gate N5: two graphs in one solver, and the alignment rule for a graph that starts later.
#[test]
#[ignore = "requires a native compute device"]
fn n5_two_graphs_share_the_solver_buffers() {
    let (d, q) = fused_device();
    let p = Programs::new(&d).unwrap();
    let c = Compiled::new(&d, Kind::Specialized).unwrap();
    let alignment = d.limits().min_storage_buffer_offset_alignment as usize / 16;
    let (a, b) = (strip(alignment * 3, 16, 0), strip(150, 10, 0));
    let total = alignment * 3 + 150;
    let case = random_inputs(total, 31, 1.0, 0.1, -9.0);
    let run = |generated: Option<&Compiled>| {
        let grad = buffer(&d, "gradient", &case.grad, STORAGE);
        let mut net = Network::new(&d, &p, &[(0, &a), (alignment * 3, &b)], total, &grad);
        net.select(&d, generated).unwrap();
        q.write_buffer(&net.last_grad, 0, cast_slice(&case.last_grad));
        q.write_buffer(&net.last_update, 0, cast_slice(&case.last_update));
        for controller in &net.controllers {
            q.write_buffer(controller, 0, cast_slice(&case.log_scale));
        }
        submit(&d, &q, net.stages());
        let scales: Vec<_> = net
            .controllers
            .iter()
            .map(|c| read(&d, &q, c, 16, 3))
            .collect();
        (read(&d, &q, &net.update, 0, 4 * total), scales)
    };
    let (want, want_scales) = run(None);
    let (got, got_scales) = run(Some(&c));
    for (g, (want, got)) in [
        (0, (&want_scales[0], &got_scales[0])),
        (1, (&want_scales[1], &got_scales[1])),
    ] {
        let (rel, ls, w_exact, finite) = score(
            &Output {
                update: got.iter().chain([&0.0]).copied().take(3).collect(),
                log_scale: [got[0], got[1], got[2]],
            },
            &want[..3],
            want,
        );
        let _ = (rel, w_exact, finite);
        eprintln!("N5 two graphs controller {g} log_scale error {ls:e}");
        assert!(ls <= 1e-4);
    }
    let reference = Output {
        update: want.clone(),
        log_scale: [want_scales[0][0], want_scales[0][1], want_scales[0][2]],
    };
    let (rel, _, w_exact, finite) = score(
        &Output {
            update: got,
            log_scale: reference.log_scale,
        },
        &want,
        &reference.log_scale,
    );
    eprintln!("N5 two graphs relLinf {rel:e} w_exact {w_exact}");
    assert!(finite && w_exact && rel <= 1.5e-4);
    // A graph that starts at an unaligned offset stays on the incumbent kernels.
    if alignment > 1 {
        let grad = buffer(&d, "gradient", &case.grad, STORAGE);
        let mut net = Network::new(&d, &p, &[(0, &strip(10, 5, 0)), (10, &b)], 160, &grad);
        let error = net.select(&d, Some(&c)).err().unwrap();
        eprintln!("N5 unaligned graph: {error}");
        assert_eq!(net.active(), crate::cloth::gpu::Active::Existing);
    }
}

/// Pipeline creation cost per step. The first kind in a process pays the cold Naga and driver cost.
#[test]
#[ignore = "requires a native compute device"]
fn pipeline_creation_times() {
    let (d, _q) = fused_device();
    let started = std::time::Instant::now();
    let p = Programs::new(&d).unwrap();
    eprintln!(
        "TIMING existing programs (all incumbent modules) {:.3} s",
        started.elapsed().as_secs_f64()
    );
    drop(p);
    for round in 0..2 {
        for kind in Kind::ALL {
            let mut builder = super::super::compiled::Builder::new(kind);
            let mut steps = Vec::new();
            loop {
                let t = std::time::Instant::now();
                let done = builder.step(&d).unwrap();
                steps.push(t.elapsed().as_secs_f64() * 1000.0);
                if let Some(c) = done {
                    let total: f64 = steps.iter().sum();
                    let max = steps.iter().copied().fold(0.0, f64::max);
                    eprintln!(
                        "TIMING round {round} {} steps {} total {total:.1} ms max step {max:.1} ms ({:?})",
                        c.kind.name(),
                        steps.len(),
                        steps.iter().map(|v| format!("{v:.1}")).collect::<Vec<_>>()
                    );
                    break;
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a native compute device"]
fn adapter_report() {
    futures_lite::future::block_on(async {
        let adapter = w::Instance::new(w::InstanceDescriptor::new_without_display_handle())
            .request_adapter(&w::RequestAdapterOptions::default())
            .await
            .unwrap();
        let f = adapter.features();
        let l = adapter.limits();
        eprintln!(
            "ADAPTER {:?} timestamp={} inside_encoders={} inside_passes={} f16={} storage_per_stage={} storage_align={} max_compute_wg={}",
            adapter.get_info(),
            f.contains(w::Features::TIMESTAMP_QUERY),
            f.contains(w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            f.contains(w::Features::TIMESTAMP_QUERY_INSIDE_PASSES),
            f.contains(w::Features::SHADER_F16),
            l.max_storage_buffers_per_shader_stage,
            l.min_storage_buffer_offset_alignment,
            l.max_compute_invocations_per_workgroup
        );
    });
}

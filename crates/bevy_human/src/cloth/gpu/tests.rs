use super::super::topology::Capsule;
use super::*;

pub(super) fn device() -> (w::Device, w::Queue) {
    make_device(false).unwrap()
}

fn make_device(half: bool) -> Option<(w::Device, w::Queue)> {
    futures_lite::future::block_on(async {
        let adapter = w::Instance::new(w::InstanceDescriptor::new_without_display_handle())
            .request_adapter(&w::RequestAdapterOptions::default())
            .await
            .expect("a compute adapter");
        let features = if half {
            w::Features::SHADER_F16
        } else {
            w::Features::empty()
        };
        if !adapter.features().contains(features) {
            return None;
        }
        eprintln!(
            "tinyNeDO test adapter: {}, FP{}",
            adapter.get_info().name,
            if half { 16 } else { 32 }
        );
        Some(
            adapter
                .request_device(&w::DeviceDescriptor {
                    required_features: features,
                    ..default()
                })
                .await
                .unwrap(),
        )
    })
}

pub(in crate::cloth) fn inject_non_finite_fault(solver: &Solver, q: &w::Queue) {
    q.write_buffer(&solver.fault, 0, cast_slice(&[1u32]));
}

pub(in crate::cloth) fn positions(solver: &Solver) -> &Buffer {
    &solver.position
}

pub(in crate::cloth) fn read(
    d: &w::Device,
    q: &w::Queue,
    src: &Buffer,
    offset: u64,
    words: usize,
) -> Vec<f32> {
    let out = alloc(
        d,
        "test readback",
        words * 4,
        Usage::COPY_DST | Usage::MAP_READ,
    );
    let mut enc = d.create_command_encoder(&default());
    enc.copy_buffer_to_buffer(src, offset, &out, 0, (words * 4) as u64);
    let (tx, rx) = std::sync::mpsc::channel();
    enc.map_buffer_on_submit(&out, w::MapMode::Read, 0..(words * 4) as u64, move |r| {
        tx.send(r).unwrap()
    });
    q.submit([enc.finish()]);
    d.poll(w::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let result = cast_slice(&out.get_mapped_range(..(words * 4) as u64).unwrap()).to_vec();
    out.unmap();
    result
}

#[test]
#[ignore = "requires a native compute device"]
fn trained_v3_forward_matches_upstream_goldens() {
    // All values, including the fine graph ordering, come from upstream's cloth_hang case.
    let bytes = include_bytes!("../upstream/cloth-hang-input.bin");
    let words: Vec<_> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    let n = words[0] as usize;
    let cols = words[1] as usize;
    let offset = 2 + n + 1;
    let graph = Rows {
        offsets: words[2..offset].to_vec(),
        indices: words[offset..offset + cols].to_vec(),
    };
    let inputs = &words[offset + cols..];
    let input_size = 12 * n + 3;
    let output_size = 4 * n + 3;
    assert_eq!(inputs.len(), 2 * input_size);
    for half in [false, true] {
        let Some((d, q)) = make_device(half) else {
            continue;
        };
        let p = Programs::new(&d).unwrap();
        let golden: &[u8] = if half {
            include_bytes!("../upstream/cloth-hang-f16.bin")
        } else {
            include_bytes!("../upstream/cloth-hang-f32.bin")
        };
        let values: Vec<_> = golden
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(f32::from_le_bytes)
            .collect();
        assert_eq!(values.len(), 2 * output_size);
        // The small input exercises all three log-scale outputs below saturation.
        for ((words, values), (name, tolerance)) in inputs
            .chunks_exact(input_size)
            .zip(values.chunks_exact(output_size))
            .zip([("forward", 3e-5), ("forward.small", 1.5e-4)])
        {
            let mut fields = words.chunks(4 * n);
            let input = fields.next().unwrap();
            let last_grad = fields.next().unwrap();
            let last_update = fields.next().unwrap();
            let ls = fields.next().unwrap();
            let grad = buffer(&d, "reference gradient", input, STORAGE);
            let net = Network::new(&d, &p, &[(0, &graph)], n, &grad);
            q.write_buffer(&net.last_grad, 0, cast_slice(last_grad));
            q.write_buffer(&net.last_update, 0, cast_slice(last_update));
            q.write_buffer(&net.controllers[0], 0, cast_slice(ls));
            let mut encoder = d.create_command_encoder(&default());
            {
                let mut pass = encoder.begin_compute_pass(&default());
                for stage in &net.stages {
                    stage.run(&mut pass);
                }
            }
            q.submit([encoder.finish()]);
            let got = read(&d, &q, &net.update, 0, 4 * n);
            let scale = read(&d, &q, &net.controllers[0], 16, 3);
            let mut difference = 0f32;
            let mut maximum = 0f32;
            for (i, (&actual, &expected)) in got.iter().zip(values).enumerate() {
                assert!(actual.is_finite());
                if i % 4 == 3 {
                    assert_eq!(actual, expected);
                } else {
                    difference = difference.max((actual - expected).abs());
                    maximum = maximum.max(expected.abs());
                }
            }
            let relative = difference / maximum;
            let scale_error = scale
                .iter()
                .zip(&values[4 * n..])
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            eprintln!(
                "tinyNeDO FP{} {name} relative error {relative:e}, log scale error {scale_error:e}",
                if half { 16 } else { 32 }
            );
            assert!(scale.iter().all(|v| v.is_finite()) && scale_error <= 1e-4);
            assert!(relative <= tolerance, "relative error {relative}");
        }
    }
}

mod cloth_hang;

// Access the same physics passes as the garment, with the upstream test parameters.
pub(super) struct ReferenceBuffers {
    pub sim: Buffer,
    pub dat: Buffer,
    pub inertial: Buffer,
    pub gradient: Buffer,
}

fn sheets(kinematic: bool) -> Topology {
    let rest = vec![
        Vec3::new(-0.02, 0.001, 0.),
        Vec3::new(0.02, 0.001, 0.),
        Vec3::new(0., 0.001, 0.025),
        Vec3::new(-0.08, 0., -0.05),
        Vec3::new(0.08, 0., -0.05),
        Vec3::new(0., 0., 0.09),
    ];
    let simulated = if kinematic { 3 } else { 6 };
    let faces = if kinematic {
        vec![[0, 1, 2]]
    } else {
        vec![[0, 1, 2], [3, 4, 5]]
    };
    let capsules = [0, 1].map(|joint| Capsule {
        joint,
        a: Vec3::splat(10.),
        b: Vec3::splat(10.),
        radius: 0.1,
    });
    Topology::build(
        simulated,
        rest,
        (0..6).collect(),
        vec![false, false, false, true, true, true],
        faces.clone(),
        vec![[0, 1, 2, 0], [3, 4, 5, 0]],
        faces,
        (0..simulated as u32).collect(),
        vec![[0., 0.]; simulated],
        capsules,
    )
    .unwrap()
}

#[derive(Clone, Copy, Debug)]
enum Surface {
    Simulated,
    Kinematic,
    Capsule(usize),
}

fn run_sheet(
    d: &w::Device,
    q: &w::Queue,
    p: &Programs,
    surface: Surface,
    gap: f32,
    movement: f32,
) -> Vec<f32> {
    let t = sheets(!matches!(surface, Surface::Simulated));
    let mut pose: Vec<_> = t.rest.iter().map(|pos| pos.extend(0.).to_array()).collect();
    pose.extend([[10., 10., 10., 0.1]; 4]);
    let moving = match surface {
        Surface::Simulated | Surface::Kinematic => {
            for vertex in &mut pose[3..6] {
                vertex[1] += gap;
            }
            3..6
        }
        Surface::Capsule(index) => {
            for vertex in &mut pose[3..6] {
                vertex[1] -= 0.5;
            }
            let start = t.rest.len() + 2 * index;
            pose[start] = [-0.05, gap - 0.04, 0., 0.04];
            pose[start + 1] = [0.05, gap - 0.04, 0., 0.04];
            start..start + 2
        }
    };
    let mut solver = Solver::new(d, p, &t, 48).unwrap();
    solver.reset(q, &t, &Arc::new(pose.clone()));
    let mut enc = d.create_command_encoder(&default());
    for x in &mut pose[moving] {
        x[1] += movement;
    }
    solver.advance(q, &mut enc, &t, &Arc::new(pose), DT, false);
    q.submit([enc.finish()]);
    read(d, q, &solver.position, 0, t.rest.len() * 4)
}

#[test]
#[ignore = "requires a native compute device"]
fn contact_changes_motion_and_dat_limits_crossing() {
    let (d, q) = device();
    let p = Programs::new(&d).unwrap();
    for surface in [Surface::Simulated, Surface::Kinematic] {
        let clear = run_sheet(&d, &q, &p, surface, -0.05, 0.);
        let near = run_sheet(&d, &q, &p, surface, 0., 0.);
        let moved = run_sheet(&d, &q, &p, surface, -0.0004, 0.0009);
        let effects = (0..3)
            .map(|i| near[4 * i + 1] - clear[4 * i + 1])
            .collect::<Vec<_>>();
        eprintln!("{surface:?} contact displacements {effects:?}");
        assert!(effects.iter().all(|&y| y > 1e-5));
        assert!((0..3).any(|i| (moved[4 * i + 1] - near[4 * i + 1]).abs() > 1e-6));
        for i in 3..6 {
            assert!((moved[4 * i + 1] - 0.0005).abs() < 1e-7);
        }
        for i in 0..3 {
            assert!(moved[4 * i + 1] > 0.0005, "penetrated the moving plane");
        }
    }
}

#[test]
#[ignore = "requires a native compute device"]
fn both_moving_capsules_push_the_tunic() {
    let (device, queue) = device();
    let programs = Programs::new(&device).unwrap();
    for index in 0..2 {
        let surface = Surface::Capsule(index);
        let still = run_sheet(&device, &queue, &programs, surface, -0.003, 0.);
        let moved = run_sheet(&device, &queue, &programs, surface, -0.003, 0.003);
        for i in [0, 1] {
            assert!(
                moved[4 * i + 1] > still[4 * i + 1] + 1e-5,
                "moving capsule {index} missed vertex {i}"
            );
            assert!(moved[4 * i + 1] > 0., "vertex entered capsule {index}");
        }
    }
}

#[test]
#[ignore = "requires a native compute device"]
fn dat_truncates_a_vertex_sweeping_through_a_triangle() {
    let (d, q) = device();
    let programs = Programs::new(&d).unwrap();
    let cand = buffer(
        &d,
        "sheet",
        &[
            [0.0f32, 0.001, 0., 0.],
            [-0.1, 0., -0.1, 0.],
            [0.1, 0., -0.1, 0.],
            [0., 0., 0.1, 0.],
        ],
        STORAGE,
    );
    let disp = buffer(
        &d,
        "sweep",
        &[[0.0f32, -0.005, 0., 0.], [0.; 4], [0.; 4], [0.; 4]],
        STORAGE,
    );
    let face = buffer(&d, "triangle", &[[1u32, 2, 3, 0]], STORAGE);
    let pair = buffer(&d, "VT pair", &[[0u32, 0]], STORAGE);
    let count = buffer(&d, "counts", &[1u32, 0, 0, 0], STORAGE);
    let frac = buffer(&d, "fractions", &[1f32; 4], STORAGE);
    let params = buffer(&d, "truncation", &dat_settings(4, 1), UNIFORM);
    let dat = programs.grouped(
        &d,
        "dat_vt_truncate",
        &[
            &[(0, &params), (1, &face), (2, &pair), (3, &count)],
            &[(2, &cand), (3, &disp), (8, &frac)],
        ],
        1,
    );
    let mut enc = d.create_command_encoder(&default());
    {
        let mut pass = enc.begin_compute_pass(&default());
        dat.run(&mut pass);
    }
    q.submit([enc.finish()]);
    let accepted = read(&d, &q, &frac, 0, 4);
    assert!(
        accepted[0] > 0.0 && 0.001 - 0.005 * accepted[0] > 0.0,
        "crossing was not truncated: {accepted:?}"
    );
    assert_eq!(&accepted[1..], &[1.; 3]);
}

#[test]
#[ignore = "requires a native compute device"]
fn jelly_gradient_matches_uniaxial_neo_hookean_stress() {
    // Unit tet, F=diag(1.1,1,1), mu=3, lambda=6. P=diag(.9,.36,.36).
    let (d, q) = device();
    let p = Programs::new(&d).unwrap();
    let acc = alloc(&d, "scatter", 4 * 32, STORAGE);
    let params = buffer(&d, "one tet", &[1u32, 0, 0, 0], UNIFORM);
    let tet = buffer(&d, "solid", &[0u32, 1, 2, 3], STORAGE);
    let inv = buffer(
        &d,
        "inverse",
        &[[1f32, 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
        STORAGE,
    );
    let mat = buffer(&d, "material", &[1f32 / 6., 3., 6., 0.], STORAGE);
    let x = buffer(
        &d,
        "stretched",
        &[
            [0f32; 4],
            [1.1, 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
        ],
        STORAGE,
    );
    let step = p.bind(
        &d,
        "tet_elastic_grad",
        &[
            (0, &params),
            (1, &tet),
            (2, &inv),
            (3, &mat),
            (4, &x),
            (5, &acc),
        ],
        1,
    );
    let mut enc = d.create_command_encoder(&default());
    step.run(&mut enc.begin_compute_pass(&default()));
    q.submit([enc.finish()]);
    let words = read(&d, &q, &acc, 0, 32);
    let expected = [
        [-0.15, -0.06, -0.06],
        [0.15, 0., 0.],
        [0., 0.06, 0.],
        [0., 0., 0.06],
    ];
    for (v, g) in words.as_chunks::<8>().0.iter().zip(expected) {
        for k in 0..3 {
            let value = v[k + 4].to_bits() as i32 as f64 + v[k].to_bits() as f64 / 4294967296.;
            assert!((value - g[k]).abs() < 1e-6);
        }
    }
}

#[test]
#[ignore = "requires a native compute device and hm08, wardrobe and UAL1 packs"]
fn jelly_and_tunic_exchange_contact_forces() {
    use crate::cloth::{HumanSoftBody, jelly};
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packs = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("assets/packs"));
    let registry = crate::HumanPackageRegistry::from_package_root(packs).unwrap();
    let recipe = crate::HumanRecipe::from_json(
        &std::fs::read_to_string(root.join("assets/humans/jelly-tunic.human.json")).unwrap(),
    )
    .unwrap();
    let (d, q) = device();
    let p = Programs::new(&d).unwrap();
    for size in [0.25, 0.5, 0.9] {
        let mut r = recipe.clone().into_recipe();
        r.body.breast_size = size;
        let built = registry
            .build(
                r.validate().unwrap(),
                &default(),
                &crate::surfaces::RenderCache::default(),
            )
            .unwrap();
        let h = &built.variant.products.generated;
        let rig = h.rig.as_ref().unwrap();
        let j = jelly::Jelly::fit(h, rig, built.profile, HumanSoftBody::default()).unwrap();
        assert_eq!(j.tets.len(), 1000);
        let tunic = &h
            .attachments
            .iter()
            .find(|a| a.asset.as_str() == crate::cloth::TUNIC)
            .unwrap()
            .geometry;
        let belt: Vec<u32> = built
            .variant
            .outfit
            .attachments
            .values()
            .find(|d| d.id.as_str() == crate::cloth::TUNIC)
            .and_then(|d| d.mesh.groups.get("belt"))
            .expect("tunic belt group")
            .clone();
        let mut t = Topology::tunic(tunic, &belt, &h.body.positions, rig, Some(&j)).unwrap();
        j.attach(&mut t, Some(tunic));
        let end = t.simulated + jelly::NODES;
        let skin = t.rest.len() - t.jelly.as_ref().unwrap().surface.len();
        assert!(
            t.mass[t.simulated..end]
                .iter()
                .all(|&m| m > 0. && m.is_finite())
        );
        let mut pose: Vec<_> = t.rest.iter().map(|p| p.extend(0.).to_array()).collect();
        pose.extend([[0.; 4]; 4]);
        // Compress the free front panel. Compare the same input with and
        // without the contact skin, leaving all other energy terms intact.
        for (i, p) in pose[..t.simulated].iter_mut().enumerate() {
            if !t.pinned[i] && p[2] > 0.09 {
                p[2] -= 0.01;
            }
        }
        let pose = Arc::new(pose);
        let sample = |t: &Topology| {
            let mut solver = Solver::new(&d, &p, t, 48).unwrap();
            solver.reset(&q, t, &pose);
            let mut enc = d.create_command_encoder(&default());
            // Isolate the first gradient before either network changes the pose.
            let pairs: Vec<_> = pose.iter().map(|p| [*p, *p]).collect();
            q.write_buffer(&solver.poses, 0, cast_slice(&pairs));
            {
                let mut pass = enc.begin_compute_pass(&default());
                solver.interpolate[0].run(&mut pass);
                for stage in solver.initialize.iter().chain(&solver.gradients) {
                    stage.run(&mut pass);
                }
            }
            q.submit([enc.finish()]);
            let gradient = read(&d, &q, &solver.reference.gradient, 0, t.rest.len() * 4);
            let mut enc = d.create_command_encoder(&default());
            solver.advance(&q, &mut enc, t, &pose, DT, false);
            q.submit([enc.finish()]);
            (
                read(&d, &q, &solver.position, 0, t.rest.len() * 4),
                gradient,
            )
        };
        let (coupled, grad) = sample(&t);
        t.contact_faces.retain(|f| f[0] < skin as u32);
        t.rebuild_contacts();
        let (clear, base) = sample(&t);
        let force = |i: usize| Vec3::from_slice(&base[4 * i..]) - Vec3::from_slice(&grad[4 * i..]);
        // Equal and opposite interface loads, including the reaction at pins.
        let panel = (0..t.simulated).map(force).sum::<Vec3>();
        let surface = (skin..t.rest.len()).map(force).sum::<Vec3>();
        assert!(surface.length() > 1e-5 && (panel + surface).length() < 1e-3 * surface.length());
        let mut reaction = vec![Vec3::ZERO; jelly::NODES];
        for (i, b) in t.jelly.as_ref().unwrap().embedding.iter().enumerate() {
            for k in 0..4 {
                reaction[b[k] as usize - t.simulated] += force(skin + i) * f32::from_bits(b[k + 4]);
            }
        }
        assert!(reaction.iter().any(|g| g.length() > 1e-5));
        for (i, g) in reaction.iter().enumerate() {
            assert!(force(t.simulated + i).distance(*g) < 1e-5);
        }
        let delta = |range: std::ops::Range<usize>| {
            range
                .map(|i| {
                    let x = Vec3::from_slice(&coupled[4 * i..]);
                    let y = Vec3::from_slice(&clear[4 * i..]);
                    assert!(x.is_finite() && y.is_finite());
                    x.distance(y)
                })
                .fold(0., f32::max)
        };
        let simulated_motion = delta(0..t.simulated);
        let solid_motion = delta(t.simulated..end);
        eprintln!("size {size}, coupled change simulated={simulated_motion} solid={solid_motion}");
        assert!(simulated_motion > 1e-6 && solid_motion > 1e-6);
    }
}

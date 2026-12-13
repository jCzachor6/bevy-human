//! tinyNeDO's cloth_hang reference scene. Test the physics and the complete first
//! frame separately from the forward pass with synthetic gradient histories.
use super::*;

const SIDE: usize = 25;
const N: usize = SIDE * SIDE;

fn hanging_grid() -> Topology {
    let mut rest = Vec::with_capacity(N);
    let mut faces = Vec::new();
    for row in 0..SIDE {
        for col in 0..SIDE {
            let u = col as f64 / (SIDE - 1) as f64;
            let v = row as f64 / (SIDE - 1) as f64;
            rest.push(Vec3::new(
                ((u - 0.5) * 0.8) as f32,
                (1.2 - v * 0.8) as f32,
                0.,
            ));
            if row + 1 < SIDE && col + 1 < SIDE {
                let a = (row * SIDE + col) as u32;
                let c = a + SIDE as u32;
                faces.extend([[a, c, a + 1], [a + 1, c, c + 1]]);
            }
        }
    }
    let contacts = faces.iter().map(|&[a, b, c]| [a, b, c, 0]).collect();
    let mut t = Topology::build(
        N,
        rest,
        (0..N).collect(),
        (0..N).map(|i| i < SIDE).collect(),
        faces.clone(),
        contacts,
        faces,
        (0..N as u32).collect(),
        vec![[0.; 2]; N],
        [0, 1].map(|joint| Capsule {
            joint,
            a: Vec3::ZERO,
            b: Vec3::ZERO,
            radius: 0.,
        }),
    )
    .unwrap();
    // The conformance sheet has a surface density of 0.28 kg/m².
    for mass in &mut t.mass {
        *mass *= 0.28 / 0.2;
    }
    t
}

fn reference_parameters(s: &Solver, q: &w::Queue, t: &Topology) {
    // Match engine.js packStepUniforms for the wind-loaded sheet.
    let mut sim = sim_settings(t);
    sim[4..16].copy_from_slice(
        &[
            1.0 / 120.0,
            9.81,
            0.3,
            30.,
            60.,
            -4.5e11,
            0.012,
            18000.,
            0.35,
            0.01,
            f32::from_bits(N as u32),
            0.,
        ]
        .map(f32::to_bits),
    );
    sim[31] = 50_000f32.to_bits();
    sim[53..56].fill(0); // No edge contact, capsules or moving pin targets.
    sim[56..64].copy_from_slice(&[1.5, 0., -3., 0.24, 1., 1., 0.12, 0.].map(f32::to_bits));
    let mut dat = dat_settings(N, t.faces.len() as u32);
    dat[2] = sim[4];
    dat[4] = (0.036f32 * 0.45).to_bits();
    dat[6..8].fill(0);
    q.write_buffer(&s.reference.sim, 0, cast_slice(&sim));
    q.write_buffer(&s.reference.dat, 0, cast_slice(&dat));
}

#[test]
#[ignore = "requires a native compute device"]
fn gradient_and_complete_frame_match_upstream() {
    let fixture: Vec<_> = include_bytes!("../../upstream/cloth-hang-physics.bin")
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect();
    assert_eq!(fixture.len(), 14 * N);
    let (perturbed, rest) = fixture.split_at(4 * N);
    let (expected_gradient, frames) = rest.split_at(4 * N);
    let t = hanging_grid();
    let mut points: Vec<_> = t.rest.iter().map(|p| p.extend(0.).to_array()).collect();
    points.extend([[0.; 4]; 4]);
    let pose = Arc::new(points);
    for (half, expected) in [false, true]
        .into_iter()
        .zip(frames.as_chunks::<{ 3 * N }>().0)
    {
        let Some((d, q)) = make_device(half) else {
            continue;
        };
        let programs = Programs::new(&d).unwrap();
        let mut s = Solver::new(&d, &programs, &t, 48).unwrap();
        reference_parameters(&s, &q, &t);
        s.reset(&q, &t, &pose);
        // As in kernelGrad, remove inertia by setting all three positions equal.
        for buffer in [&s.position, &s.candidate, &s.reference.inertial] {
            q.write_buffer(buffer, 0, cast_slice(perturbed));
        }
        let mut enc = d.create_command_encoder(&default());
        {
            let mut pass = enc.begin_compute_pass(&default());
            for stage in &s.gradients {
                stage.run(&mut pass);
            }
        }
        q.submit([enc.finish()]);
        let grad = read(&d, &q, &s.reference.gradient, 0, 4 * N);
        let mut peak = 0f32;
        let mut error = 0f32;
        for (i, (&value, &target)) in grad.iter().zip(expected_gradient).enumerate() {
            assert!(value.is_finite());
            if i % 4 == 3 {
                assert_eq!(value, target);
            } else {
                peak = peak.max(target.abs());
                error = error.max((value - target).abs());
            }
        }
        let relative = error / peak;
        eprintln!("cloth_hang relative gradient error {relative:e}");
        assert!(relative <= 1e-5);

        s.reset(&q, &t, &pose);
        let pairs: Vec<_> = pose.iter().map(|p| [*p, *p]).collect();
        q.write_buffer(&s.poses, 0, cast_slice(&pairs));
        let mut enc = d.create_command_encoder(&default());
        {
            let mut pass = enc.begin_compute_pass(&default());
            for i in 0..2 {
                s.substep(&mut pass, &s.interpolate[i], 8);
            }
        }
        q.submit([enc.finish()]);
        let actual = read(&d, &q, &s.position, 0, 4 * N);
        let mut worst = 0f32;
        for (p, reference) in actual
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.as_chunks::<3>().0)
        {
            let delta = Vec3::from_slice(p).distance(Vec3::from_slice(reference));
            assert!(delta.is_finite());
            worst = worst.max(delta * 1000.);
        }
        eprintln!("cloth_hang first frame maximum error {worst:.6} mm");
        assert!(worst <= 0.5);
    }
}

/// Gate N6: the complete first frame with each generated backend. Fallback8 also runs on the
/// limit-8 test device, the others need ten storage buffers per stage.
#[test]
#[ignore = "requires a native compute device"]
fn generated_backends_match_the_upstream_first_frame() {
    let fixture: Vec<_> = include_bytes!("../../upstream/cloth-hang-physics.bin")
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect();
    let expected = &fixture[8 * N..11 * N];
    let t = hanging_grid();
    let mut points: Vec<_> = t.rest.iter().map(|p| p.extend(0.).to_array()).collect();
    points.extend([[0.; 4]; 4]);
    let pose = Arc::new(points);
    let fused = super::generated::device_with(10).unwrap();
    let eight = make_device(false).unwrap();
    for (kind, (d, q)) in [
        (Kind::Specialized, &fused),
        (Kind::Dense, &fused),
        (Kind::Fallback8, &fused),
        (Kind::Fallback8, &eight),
    ] {
        let programs = Programs::new(d).unwrap();
        let compiled = Compiled::new(d, kind).unwrap();
        let mut s = Solver::new(d, &programs, &t, 48).unwrap();
        assert_eq!(
            s.select_network(d, Some(&compiled)).unwrap(),
            Active::Generated(kind)
        );
        reference_parameters(&s, q, &t);
        s.reset(q, &t, &pose);
        let pairs: Vec<_> = pose.iter().map(|p| [*p, *p]).collect();
        q.write_buffer(&s.poses, 0, cast_slice(&pairs));
        let mut enc = d.create_command_encoder(&default());
        {
            let mut pass = enc.begin_compute_pass(&default());
            for i in 0..2 {
                s.substep(&mut pass, &s.interpolate[i], 8);
            }
        }
        q.submit([enc.finish()]);
        let actual = read(d, q, &s.position, 0, 4 * N);
        let mut worst = 0f32;
        for (p, reference) in actual
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.as_chunks::<3>().0)
        {
            let delta = Vec3::from_slice(p).distance(Vec3::from_slice(reference));
            assert!(delta.is_finite());
            worst = worst.max(delta * 1000.);
        }
        eprintln!(
            "N6 cloth_hang first frame {} at storage limit {}: maximum error {worst:.6} mm",
            kind.name(),
            d.limits().max_storage_buffers_per_shader_stage
        );
        assert!(worst <= 0.5);
    }
}

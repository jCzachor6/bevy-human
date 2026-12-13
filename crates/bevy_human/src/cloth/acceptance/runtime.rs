//! Runtime gates R3 and R4 and the end-to-end timing of the network kernels inside bevy-human.
//! See `docs/tinynedo-integration/VALIDATION_PLAN.md`. Both tests write JSON to the directory
//! `TINYNEDO_RUN_OUT` and do nothing without it.
//!
//! ```sh
//! export HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs"
//! export TINYNEDO_RUN_OUT="$PWD/target/tinynedo-runs"
//! TINYNEDO_RUN_FRAMES=1000 cargo test --locked --release -p bevy_human --features tinynedo --lib \
//!   runtime_validation -- --ignored --test-threads=1 --nocapture
//! BEVY_HUMAN_TINYNEDO_PROFILE=1 cargo test --locked --release -p bevy_human --features tinynedo --lib \
//!   runtime_benchmark -- --ignored --test-threads=1 --nocapture
//! ```
use super::*;
use crate::cloth::{
    gpu::{Compiled, Kind, profile},
    jelly,
};
use bevy::render::settings::{WgpuFeatures, WgpuSettings};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
struct Variant {
    name: &'static str,
    backend: HumanTinyNedoBackend,
    half: bool,
    limit8: bool,
}

const VARIANTS: [Variant; 6] = [
    Variant {
        name: "existing_fp16",
        backend: HumanTinyNedoBackend::Existing,
        half: true,
        limit8: false,
    },
    Variant {
        name: "existing_fp32",
        backend: HumanTinyNedoBackend::Existing,
        half: false,
        limit8: false,
    },
    Variant {
        name: "specialized",
        backend: HumanTinyNedoBackend::Specialized,
        half: true,
        limit8: false,
    },
    // Production selection on a render device created at 8 storage buffers per stage.
    Variant {
        name: "fallback8_limit8",
        backend: HumanTinyNedoBackend::Specialized,
        half: true,
        limit8: true,
    },
    Variant {
        name: "dense",
        backend: HumanTinyNedoBackend::StrictDense,
        half: true,
        limit8: false,
    },
    // The same-device baseline for fallback8.
    Variant {
        name: "existing_limit8",
        backend: HumanTinyNedoBackend::Existing,
        half: true,
        limit8: true,
    },
];

#[derive(Clone, Copy, Debug)]
struct Scene {
    name: &'static str,
    recipe: &'static str,
    clip: &'static str,
    cloth_marker: bool,
}

const SCENES: [Scene; 10] = [
    Scene {
        name: "walk",
        recipe: "dressed-walk",
        clip: "Walk_Loop",
        cloth_marker: true,
    },
    Scene {
        name: "walk_sprint",
        recipe: "dressed-walk",
        clip: "Sprint_Loop",
        cloth_marker: true,
    },
    Scene {
        name: "jelly",
        recipe: "jelly-mannequin",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "jelly_suit",
        recipe: "jelly-casual-suit",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "jelly_suit_sprint",
        recipe: "jelly-casual-suit",
        clip: "Sprint_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "hair_long",
        recipe: "hair-long",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "hair_short",
        recipe: "hair-short",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "hair_ponytail",
        recipe: "hair-ponytail",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "hair_braid",
        recipe: "hair-braid",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
    Scene {
        name: "hair_afro",
        recipe: "hair-afro",
        clip: "Walk_Loop",
        cloth_marker: false,
    },
];

fn list<T: Copy>(variable: &str, all: &[T], name: impl Fn(&T) -> &'static str) -> Vec<T> {
    match std::env::var(variable) {
        Ok(text) => text
            .split(',')
            .map(|n| {
                *all.iter()
                    .find(|v| name(v) == n.trim())
                    .unwrap_or_else(|| panic!("{variable}: {n}"))
            })
            .collect(),
        Err(_) => all.to_vec(),
    }
}

fn number(variable: &str, default: usize) -> usize {
    std::env::var(variable)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// The output directory. The long runtime tests run only when it is set, so that
/// `--include-ignored` runs of the whole suite skip them.
fn out_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("TINYNEDO_RUN_OUT").map(PathBuf::from);
    match &dir {
        Some(dir) => std::fs::create_dir_all(dir).unwrap(),
        None => {
            eprintln!("skipped: set TINYNEDO_RUN_OUT to an output directory to run this harness")
        }
    }
    dir
}

fn settings(v: &Variant) -> WgpuSettings {
    let mut settings = WgpuSettings::default();
    if !v.half {
        settings.disabled_features = Some(WgpuFeatures::SHADER_F16);
    }
    if v.limit8 {
        // The adapter limits with one change, so that only the storage buffer limit binds.
        let mut limits = futures_lite::future::block_on(async {
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    ..default()
                })
                .await
                .unwrap()
                .limits()
        });
        limits.max_storage_buffers_per_shader_stage = 8;
        settings.constrained_limits = Some(limits);
    }
    settings
}

fn spawn(app: &mut App, scene: &Scene, humans: usize) -> Vec<Entity> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../assets/humans/{}.human.json", scene.recipe));
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string(path).unwrap())
        .unwrap()
        .into_recipe();
    (0..humans)
        .map(|i| {
            let mut root = app.world_mut().spawn((
                HumanRequest::from_recipe(recipe.clone()),
                Transform::from_xyz(1.7 * i as f32, 0., 0.),
            ));
            if scene.cloth_marker {
                root.insert(HumanCloth);
            }
            root.id()
        })
        .collect()
}

fn has_hair(app: &App, root: Entity) -> bool {
    app.world().get::<HumanHair>(root).is_some()
}

/// Wait for every solver of every root, switch the clip, then wait for the kernel selection.
fn prepare(app: &mut App, scene: &Scene, roots: &[Entity]) {
    let start = Instant::now();
    loop {
        app.update();
        let ready = roots.iter().all(|&root| {
            if let Some(HumanBuildState::Failed(e)) = app.world().get(root) {
                panic!("build failed: {e}");
            }
            let body = matches!(
                app.world().get(root),
                Some(HumanClothStatus::Simulating { .. })
            );
            let hair = !has_hair(app, root)
                || matches!(
                    app.world().get(root),
                    Some(HumanHairStatus::Simulating { .. })
                );
            if let Some(HumanClothStatus::Skinned(r)) = app.world().get(root) {
                panic!("body fell back: {r}");
            }
            body && hair
        });
        if ready && networks_settled(app) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "timed out preparing {}",
            scene.name
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    for (i, &root) in roots.iter().enumerate() {
        let clip = app
            .world()
            .resource::<HumanPackageRegistry>()
            .adapted_clip(
                app.world().get::<HumanInspection>(root).unwrap(),
                &format!("ual.core/animations/in_place/{}", scene.clip)
                    .parse()
                    .unwrap(),
            )
            .unwrap();
        let mut anim = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        anim.playback.looping = true;
        anim.set_clip(clip);
        anim.seek(0.13 * i as f32);
    }
    app.update();
}

fn counts(app: &App, root: Entity) -> (u64, u64, u64) {
    let (steps, resets) = match app.world().get(root) {
        Some(HumanClothStatus::Simulating { steps, resets }) => (*steps, *resets),
        other => panic!("body status {other:?}"),
    };
    let hair = match app.world().get(root) {
        Some(HumanHairStatus::Simulating { resets, .. }) => *resets,
        _ => 0,
    };
    (steps, resets, hair)
}

#[derive(Default, Clone)]
struct Envelope {
    finite: bool,
    max_speed: f32,
    max_strain: f32,
    max_skin_distance: f32,
    jelly_min_volume: f32,
    jelly_max_volume: f32,
    log_scale: (f32, f32),
    hair_max_speed: f32,
    hair_max_reference_distance: f32,
}

impl Envelope {
    fn new() -> Self {
        Self {
            finite: true,
            jelly_min_volume: f32::INFINITY,
            jelly_max_volume: 0.,
            log_scale: (f32::INFINITY, f32::NEG_INFINITY),
            ..default()
        }
    }
    fn json(&self) -> Value {
        json!({
            "finite": self.finite,
            "max_speed_m_s": self.max_speed,
            "max_shirt_edge_strain": self.max_strain,
            "max_distance_from_skinned_pose_m": self.max_skin_distance,
            "jelly_min_tet_volume_ratio": self.jelly_min_volume.is_finite().then_some(self.jelly_min_volume),
            "jelly_max_tet_volume_ratio": (self.jelly_max_volume > 0.).then_some(self.jelly_max_volume),
            "log_scale_min": self.log_scale.0,
            "log_scale_max": self.log_scale.1,
            "hair_max_speed_m_s": self.hair_max_speed,
            "hair_max_distance_from_posed_guides_m": self.hair_max_reference_distance,
        })
    }
}

/// Read the solver state of one root after a frame. Returns body and hair positions.
fn observe(
    app: &App,
    root: Entity,
    previous: Option<&(Vec<Vec3>, Vec<Vec3>)>,
    env: &mut Envelope,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let frame = app
        .world()
        .resource::<Frames>()
        .inputs
        .iter()
        .find(|f| f.key.0 == root)
        .unwrap();
    let t = &frame.topology;
    let rw = app.sub_app(RenderApp).world();
    let (d, q) = (
        rw.resource::<RenderDevice>().wgpu_device(),
        rw.resource::<RenderQueue>(),
    );
    let state = rw.resource::<RenderState>();
    let solver = &state.instances[&frame.key].solver;
    let words = gpu::tests::read(d, q, gpu::tests::positions(solver), 0, t.rest.len() * 4);
    let body: Vec<Vec3> = words
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| Vec3::from_slice(p))
        .collect();
    env.finite &= body.iter().all(|p| p.is_finite());
    for controller in gpu::tests::controllers(solver) {
        let ls = gpu::tests::read(d, q, controller, 0, 3);
        for v in ls {
            env.finite &= v.is_finite();
            env.log_scale.0 = env.log_scale.0.min(v);
            env.log_scale.1 = env.log_scale.1.max(v);
        }
    }
    let free = |i: usize| i < t.shirt && !t.pinned[i];
    let solid = |i: usize| t.jelly.is_some() && (t.shirt..t.shirt + jelly::NODES).contains(&i);
    for (i, p) in body.iter().enumerate() {
        if !(free(i) || solid(i)) {
            continue;
        }
        if let Some((old, _)) = previous {
            env.max_speed = env.max_speed.max(p.distance(old[i]) * 60.);
        }
        env.max_skin_distance = env
            .max_skin_distance
            .max(p.distance(Vec3::from_slice(&frame.pose[i])));
    }
    for &[a, b, c] in &t.faces {
        if ![a, b, c].iter().any(|&v| free(v as usize)) {
            continue;
        }
        for (x, y) in [(a, b), (b, c), (c, a)] {
            // A pinned-to-pinned edge follows the skinned pose, not the solver.
            if !free(x as usize) && !free(y as usize) {
                continue;
            }
            let rest = t.rest[x as usize].distance(t.rest[y as usize]);
            let now = body[x as usize].distance(body[y as usize]);
            env.max_strain = env.max_strain.max((now / rest - 1.).abs());
        }
    }
    if let Some(j) = &t.jelly {
        for (tet, material) in j.tets.iter().zip(&j.material) {
            let [a, b, c, e] = tet.map(|i| body[i as usize]);
            let ratio = Mat3::from_cols(b - a, c - a, e - a).determinant() / 6. / material[0];
            env.jelly_min_volume = env.jelly_min_volume.min(ratio);
            env.jelly_max_volume = env.jelly_max_volume.max(ratio);
        }
    }
    let mut hair = Vec::new();
    if let Some(h) = state.hair.solver(root) {
        let [position, reference] = h.buffers();
        let read = |b: &wgpu::Buffer| -> Vec<Vec3> {
            gpu::tests::read(d, q, b, 0, b.size() as usize / 4)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| Vec3::from_slice(p))
                .collect()
        };
        hair = read(position);
        let posed = read(reference);
        for (i, p) in hair.iter().enumerate() {
            env.finite &= p.is_finite();
            if let Some((_, old)) = previous {
                env.hair_max_speed = env.hair_max_speed.max(p.distance(old[i]) * 60.);
            }
            env.hair_max_reference_distance =
                env.hair_max_reference_distance.max(p.distance(posed[i]));
        }
    }
    (body, hair)
}

struct Run {
    envelope: Envelope,
    steps: u64,
    resets: u64,
    hair_resets: u64,
    kernels: String,
    trace: Vec<(usize, Vec<Vec3>)>,
    seconds: f64,
}

fn run_validation(scene: &Scene, variant: &Variant, frames: usize) -> Run {
    let (mut app, _) = render_app_with(settings(variant));
    app.insert_resource(variant.backend);
    let roots = spawn(&mut app, scene, 1);
    let root = roots[0];
    prepare(&mut app, scene, &roots);
    let kernels = network_summary(&app);
    let expected = match (variant.backend, variant.limit8) {
        (HumanTinyNedoBackend::Existing, _) => "existing",
        (HumanTinyNedoBackend::StrictDense, _) => "dense",
        (_, true) => "fallback8",
        _ => "specialized",
    };
    assert!(
        kernels
            .split(", ")
            .all(|k| k.ends_with(expected) || k.contains("rejected")),
        "{} {}: expected {expected} kernels, got {kernels}",
        scene.name,
        variant.name
    );
    let (steps0, resets0, hair0) = counts(&app, root);
    let stride = if frames > 2000 { 10 } else { 1 };
    let mut envelope = Envelope::new();
    let mut previous = None;
    let mut trace = Vec::new();
    let started = Instant::now();
    for frame in 1..=frames {
        app.update();
        if let Some(HumanClothStatus::Skinned(reason)) = app.world().get(root) {
            panic!(
                "{} {}: solver fault at frame {frame}: {reason}",
                scene.name, variant.name
            );
        }
        let state = observe(&app, root, previous.as_ref(), &mut envelope);
        if frame % stride == 0 || frame == 1 {
            let mut all = state.0.clone();
            all.extend(&state.1);
            trace.push((frame, all));
        }
        previous = Some(state);
    }
    let (steps, resets, hair_resets) = counts(&app, root);
    Run {
        envelope,
        steps: steps - steps0,
        resets: resets - resets0,
        hair_resets: hair_resets - hair0,
        kernels,
        trace,
        seconds: started.elapsed().as_secs_f64(),
    }
}

/// R3 and R4. Every variant runs the same recipe, clip, frame time, substeps and iterations.
#[test]
#[ignore = "requires a native GPU and the pinned hm08, wardrobe, hair and UAL1 packs"]
fn runtime_validation() {
    let Some(out) = out_dir() else { return };
    assert!(
        std::env::var(backend::BACKEND_VARIABLE).is_err(),
        "unset {}",
        backend::BACKEND_VARIABLE
    );
    let frames = number("TINYNEDO_RUN_FRAMES", 100);
    let scenes = list("TINYNEDO_RUN_SCENES", &SCENES, |s| s.name);
    let variants = list("TINYNEDO_RUN_VARIANTS", &VARIANTS[..4], |v| v.name);
    let mut report = Vec::new();
    let mut failures = Vec::new();
    for scene in &scenes {
        let runs: Vec<_> = variants
            .iter()
            .map(|v| (v, run_validation(scene, v, frames)))
            .collect();
        let reference = runs
            .iter()
            .find(|(v, _)| v.name == "existing_fp32")
            .map(|(_, r)| r);
        for (variant, run) in &runs {
            let mut divergence = Vec::new();
            let mut checks = Vec::new();
            if let Some(reference) = reference {
                for ((frame, a), (_, b)) in run.trace.iter().zip(&reference.trace) {
                    let max = a
                        .iter()
                        .zip(b)
                        .map(|(x, y)| x.distance(*y))
                        .fold(0f32, f32::max);
                    divergence.push((*frame, max));
                }
                let (e, r) = (&run.envelope, &reference.envelope);
                let band = |name: &str, value: f32, limit: f32| {
                    (name.to_string(), value, limit, value <= limit)
                };
                checks = vec![
                    band("max_speed_m_s", e.max_speed, 1.25 * r.max_speed + 0.06),
                    band(
                        "max_shirt_edge_strain",
                        e.max_strain,
                        1.25 * r.max_strain + 0.01,
                    ),
                    band(
                        "max_distance_from_skinned_pose_m",
                        e.max_skin_distance,
                        1.25 * r.max_skin_distance + 0.001,
                    ),
                    band(
                        "hair_max_speed_m_s",
                        e.hair_max_speed,
                        1.25 * r.hair_max_speed + 0.06,
                    ),
                    band(
                        "hair_max_distance_from_posed_guides_m",
                        e.hair_max_reference_distance,
                        1.25 * r.hair_max_reference_distance + 0.001,
                    ),
                    band(
                        "log_scale_range",
                        e.log_scale.1 - e.log_scale.0,
                        1.25 * (r.log_scale.1 - r.log_scale.0) + 0.01,
                    ),
                ];
                if r.jelly_min_volume.is_finite() {
                    checks.push(band(
                        "jelly_volume_deviation",
                        (1. - e.jelly_min_volume).max(e.jelly_max_volume - 1.),
                        1.25 * (1. - r.jelly_min_volume).max(r.jelly_max_volume - 1.) + 0.01,
                    ));
                }
                checks.push((
                    "resets".into(),
                    run.resets as f32,
                    reference.resets as f32,
                    run.resets == reference.resets,
                ));
                checks.push((
                    "hair_resets".into(),
                    run.hair_resets as f32,
                    reference.hair_resets as f32,
                    run.hair_resets == reference.hair_resets,
                ));
            }
            let finite = run.envelope.finite;
            let pass = finite && checks.iter().all(|c| c.3);
            if !pass {
                failures.push(format!("{} {}", scene.name, variant.name));
            }
            let at = |n: usize| {
                divergence
                    .iter()
                    .find(|(f, _)| *f >= n)
                    .map(|(_, d)| *d * 1000.)
            };
            eprintln!(
                "R4 {} {} frames {frames} steps {} resets {} kernels [{}] finite {finite} max divergence {:.3} mm {} ({:.1} s)",
                scene.name,
                variant.name,
                run.steps,
                run.resets,
                run.kernels,
                divergence.iter().map(|d| d.1).fold(0f32, f32::max) * 1000.,
                if pass { "PASS" } else { "FAIL" },
                run.seconds
            );
            for (name, value, limit, ok) in &checks {
                if !ok {
                    eprintln!("R4   {name} {value} > {limit}");
                }
            }
            report.push(json!({
                "scene": scene.name,
                "clip": scene.clip,
                "recipe": scene.recipe,
                "variant": variant.name,
                "frames": frames,
                "fixed_steps": run.steps,
                "resets": run.resets,
                "hair_resets": run.hair_resets,
                "kernels": run.kernels,
                "envelope": run.envelope.json(),
                "divergence_from_existing_fp32_mm": {
                    "max": divergence.iter().map(|d| d.1).fold(0f32, f32::max) * 1000.,
                    "frame_1": at(1), "frame_10": at(10), "frame_100": at(100),
                    "frame_1000": at(1000), "frame_10000": at(10000),
                },
                "checks": checks.iter().map(|(n, v, l, ok)| json!({"metric": n, "value": v, "limit": l, "pass": ok})).collect::<Vec<_>>(),
                "pass": pass,
                "wall_seconds": run.seconds,
            }));
        }
    }
    let path = out.join(format!("tinynedo-runtime-validation-{frames}.json"));
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&json!({"runs": report})).unwrap(),
    )
    .unwrap();
    eprintln!("wrote {}", path.display());
    assert!(failures.is_empty(), "{failures:?}");
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    sorted[((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len()) - 1]
}

fn summary(mut values: Vec<f64>) -> Value {
    values.sort_by(f64::total_cmp);
    json!({
        "n": values.len(),
        "median": percentile(&values, 0.5),
        "p95": percentile(&values, 0.95),
        "iqr": percentile(&values, 0.75) - percentile(&values, 0.25),
        "min": values.first(),
        "max": values.last(),
    })
}

/// Frame and GPU timing in real Bevy apps, variants interleaved. Then an isolated forward
/// comparison on the networks of the first human, on that app's render device.
#[test]
#[ignore = "requires a native GPU and the packs; GPU times need BEVY_HUMAN_TINYNEDO_PROFILE=1"]
fn runtime_benchmark() {
    let Some(out) = out_dir() else { return };
    let profiled = profile::enabled();
    assert!(
        std::env::var(backend::BACKEND_VARIABLE).is_err(),
        "unset {}",
        backend::BACKEND_VARIABLE
    );
    let rounds = number("TINYNEDO_BENCH_ROUNDS", 3);
    let warm = number("TINYNEDO_BENCH_WARMUP", 120);
    let frames = number("TINYNEDO_BENCH_FRAMES", 600);
    let variants = list(
        "TINYNEDO_RUN_VARIANTS",
        &[
            VARIANTS[0],
            VARIANTS[1],
            VARIANTS[2],
            VARIANTS[3],
            VARIANTS[5],
        ],
        |v| v.name,
    );
    let cases: Vec<(Scene, usize)> = match std::env::var("TINYNEDO_BENCH_CASES") {
        Ok(text) => text
            .split(',')
            .map(|c| {
                let (name, humans) = c.split_once('x').unwrap();
                (
                    *SCENES.iter().find(|s| s.name == name).unwrap(),
                    humans.parse().unwrap(),
                )
            })
            .collect(),
        Err(_) => vec![
            (SCENES[0], 1),
            (SCENES[0], 2),
            (SCENES[0], 4),
            (SCENES[0], 8),
            (SCENES[2], 1),
            (SCENES[3], 1),
            (SCENES[3], 4),
            (SCENES[5], 1),
        ],
    };
    let mut raw = Vec::new();
    for round in 0..rounds {
        for (scene, humans) in &cases {
            let mut order = variants.clone();
            let shift = round % order.len();
            order.rotate_left(shift);
            for variant in &order {
                let (mut app, _) = render_app_with(settings(variant));
                app.insert_resource(variant.backend);
                let roots = spawn(&mut app, scene, *humans);
                prepare(&mut app, scene, &roots);
                let kernels = network_summary(&app);
                for _ in 0..warm {
                    app.update();
                }
                let wait = |app: &App| {
                    app.sub_app(RenderApp)
                        .world()
                        .resource::<RenderDevice>()
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                };
                // Throughput over the window, from an idle GPU to an idle GPU. The headless app has no
                // swap chain to limit how far the CPU runs ahead, so per-frame CPU time alone
                // understates the frame cost when the GPU is the bottleneck.
                wait(&app);
                let window = Instant::now();
                let first = app.world().resource::<Frames>().number + 1;
                let mut cpu = Vec::with_capacity(frames);
                for _ in 0..frames {
                    let t = Instant::now();
                    app.update();
                    cpu.push(t.elapsed().as_secs_f64() * 1000.);
                }
                wait(&app);
                let throughput_ms = window.elapsed().as_secs_f64() * 1000. / frames as f64;
                let last = app.world().resource::<Frames>().number;
                // Let the delayed timestamp readbacks of the last frames arrive.
                for _ in 0..8 {
                    app.update();
                    let rw = app.sub_app(RenderApp).world();
                    rw.resource::<RenderDevice>()
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                }
                let rw = app.sub_app_mut(RenderApp).world_mut();
                let (d, q) = (
                    rw.resource::<RenderDevice>().wgpu_device().clone(),
                    wgpu::Queue::clone(rw.resource::<RenderQueue>()),
                );
                let mut state = rw.resource_mut::<RenderState>();
                let mut per_frame: HashMap<u64, (f64, usize)> = HashMap::new();
                let mut solvers = 0;
                let mut steps = 0u64;
                let mut gather = |samples: Option<Arc<std::sync::Mutex<Vec<profile::Sample>>>>| {
                    let Some(samples) = samples else { return };
                    solvers += 1;
                    for s in samples
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|s| (first..=last).contains(&s.frame))
                    {
                        let entry = per_frame.entry(s.frame).or_default();
                        entry.0 += s.gpu_ms;
                        entry.1 += 1;
                        steps += s.steps as u64;
                    }
                };
                let mut generated_bytes = 0;
                let mut body_forwards_per_step = 0;
                for instance in state.instances.values_mut() {
                    if profiled {
                        gather(instance.solver.profile(&d, &q, 0));
                    }
                    body_forwards_per_step +=
                        instance.solver.iterations() * instance.solver.network_mut().graphs().len();
                    generated_bytes += instance.solver.network_mut().generated_bytes();
                }
                for &root in &roots {
                    if let Some(h) = state.hair.solver_mut(root) {
                        if profiled {
                            gather(h.profile(&d, &q, 0));
                        }
                        generated_bytes += h.network_mut().generated_bytes();
                    }
                }
                let gpu: Vec<f64> = per_frame
                    .values()
                    .filter(|(_, n)| *n == solvers)
                    .map(|(ms, _)| *ms)
                    .collect();
                // Isolated forwards on the first human's own networks and buffers.
                let mut isolated = serde_json::Map::new();
                if round == 0 {
                    let kinds: &[Kind] = if variant.limit8 {
                        &[Kind::Fallback8]
                    } else {
                        &[Kind::Specialized, Kind::Fallback8]
                    };
                    for &kind in kinds {
                        let compiled = Compiled::new(&d, kind).unwrap();
                        let key = *state.instances.keys().find(|k| k.0 == roots[0]).unwrap();
                        let net = state.instances.get_mut(&key).unwrap().solver.network_mut();
                        let graphs = net.graphs();
                        if let Ok(([existing, generated], invalid)) =
                            net.benchmark(&d, &q, &compiled, 64, 15)
                        {
                            isolated.insert(
                                format!("body_{}", kind.name()),
                                json!({"graphs": graphs, "forwards_per_sample": 64, "invalid_samples": invalid, "existing_ms_per_forward": summary(existing), "generated_ms_per_forward": summary(generated)}),
                            );
                        }
                        if let Some(h) = state.hair.solver_mut(roots[0]) {
                            let net = h.network_mut();
                            let graphs = net.graphs();
                            if let Ok(([existing, generated], invalid)) =
                                net.benchmark(&d, &q, &compiled, 64, 15)
                            {
                                isolated.insert(
                                    format!("hair_{}", kind.name()),
                                    json!({"graphs": graphs, "forwards_per_sample": 64, "invalid_samples": invalid, "existing_ms_per_forward": summary(existing), "generated_ms_per_forward": summary(generated)}),
                                );
                            }
                        }
                    }
                }
                let gpu_summary = summary(gpu.clone());
                let cpu_summary = summary(cpu.clone());
                eprintln!(
                    "BENCH round {round} {}x{humans} {} [{kernels}] GPU physics ms/frame median {:.4} p95 {:.4} (n {}), CPU frame ms median {:.3} p95 {:.3}, synchronized wall ms/frame {throughput_ms:.3}",
                    scene.name,
                    variant.name,
                    gpu_summary["median"].as_f64().unwrap_or(f64::NAN),
                    gpu_summary["p95"].as_f64().unwrap_or(f64::NAN),
                    gpu.len(),
                    cpu_summary["median"].as_f64().unwrap(),
                    cpu_summary["p95"].as_f64().unwrap(),
                );
                if !isolated.is_empty() {
                    eprintln!(
                        "BENCH isolated {}x{humans} {} {}",
                        scene.name,
                        variant.name,
                        Value::Object(isolated.clone())
                    );
                }
                raw.push(json!({
                    "round": round,
                    "scene": scene.name,
                    "humans": humans,
                    "variant": variant.name,
                    "kernels": kernels,
                    "device_storage_buffers_per_stage": d.limits().max_storage_buffers_per_shader_stage,
                    "device_shader_f16": d.features().contains(wgpu::Features::SHADER_F16),
                    "profiled": profiled,
                    "warmup_frames": warm,
                    "frames": frames,
                    "solvers_timed": solvers,
                    "fixed_steps_in_window": steps,
                    "body_network_forwards_per_fixed_step": body_forwards_per_step,
                    "generated_buffer_bytes_all_humans": generated_bytes,
                    "gpu_physics_ms_per_frame": gpu_summary,
                    "cpu_frame_ms": cpu_summary,
                    "synchronized_wall_ms_per_frame": throughput_ms,
                    "gpu_samples": gpu,
                    "cpu_samples": cpu,
                    "isolated_forward": Value::Object(isolated),
                }));
            }
        }
    }
    let path = out.join(if profiled {
        "tinynedo-runtime-benchmark.json"
    } else {
        "tinynedo-runtime-benchmark-unprofiled.json"
    });
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&json!({"runs": raw})).unwrap(),
    )
    .unwrap();
    eprintln!("wrote {}", path.display());
}

/// A backend change at run time applies between two frames without a reset, in both directions.
/// A forced backend that the device cannot run, or a failed self-test, leaves the existing kernels.
#[test]
#[ignore = "requires a native GPU and the pinned hm08, wardrobe and UAL1 packs"]
fn backend_switches_and_failures_keep_the_simulation_running() {
    assert!(
        std::env::var(backend::BACKEND_VARIABLE).is_err(),
        "unset {}",
        backend::BACKEND_VARIABLE
    );
    let scene = SCENES[3]; // Jelly with shirt: two graphs in one solver.
    let (mut app, _) = render_app_with(settings(&VARIANTS[0]));
    app.insert_resource(HumanTinyNedoBackend::Existing);
    let roots = spawn(&mut app, &scene, 2);
    prepare(&mut app, &scene, &roots);
    // The clip change in `prepare` resets the solvers on the next frame.
    for _ in 0..5 {
        app.update();
    }
    let mut env = Envelope::new();
    let mut previous = None;
    let (_, resets, _) = counts(&app, roots[0]);
    for (step, backend, expected) in [
        (0, HumanTinyNedoBackend::Specialized, "specialized"),
        (1, HumanTinyNedoBackend::Existing, "existing"),
        (2, HumanTinyNedoBackend::Fallback8, "fallback8"),
        (3, HumanTinyNedoBackend::Specialized, "specialized"),
    ] {
        app.insert_resource(backend);
        let start = Instant::now();
        // Compilation and the self-test take a few frames; the solvers keep running meanwhile.
        loop {
            app.update();
            previous = Some(observe(&app, roots[0], previous.as_ref(), &mut env));
            if networks_settled(&app)
                && network_summary(&app)
                    .split(", ")
                    .all(|k| k.ends_with(expected))
            {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "switch {step} to {expected}"
            );
        }
        for _ in 0..30 {
            app.update();
            previous = Some(observe(&app, roots[0], previous.as_ref(), &mut env));
        }
        let (steps, now, _) = counts(&app, roots[0]);
        eprintln!(
            "switch {step}: {} after {steps} steps, resets {now}",
            network_summary(&app)
        );
        assert_eq!(now, resets, "a backend change must not reset the solver");
        assert!(env.finite);
    }
    // A forced dense module on a device with 8 storage buffers per stage stays on the existing kernels.
    let (mut app, _) = render_app_with(settings(&VARIANTS[3]));
    app.insert_resource(HumanTinyNedoBackend::StrictDense);
    let roots = spawn(&mut app, &SCENES[0], 1);
    prepare(&mut app, &SCENES[0], &roots);
    assert_eq!(network_summary(&app), "body existing");
    // A failed self-test records the reason and keeps the existing kernels.
    let (mut app, _) = render_app_with(settings(&VARIANTS[0]));
    app.insert_resource(HumanTinyNedoBackend::Fallback8);
    app.sub_app_mut(RenderApp)
        .world_mut()
        .resource_mut::<RenderState>()
        .generated
        .reject_self_test = true;
    let roots = spawn(&mut app, &SCENES[0], 1);
    prepare(&mut app, &SCENES[0], &roots);
    for _ in 0..30 {
        app.update();
    }
    let failures = app
        .sub_app(RenderApp)
        .world()
        .resource::<RenderState>()
        .generated
        .failures();
    eprintln!("forced self-test failure: {failures:?}");
    assert_eq!(failures.len(), 1);
    assert!(failures[0].1.contains("self-test case 0"), "{failures:?}");
    assert_eq!(network_summary(&app), "body existing");
    assert!(matches!(
        app.world().get(roots[0]),
        Some(HumanClothStatus::Simulating { .. })
    ));
}

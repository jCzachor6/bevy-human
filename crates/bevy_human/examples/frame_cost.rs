//! Measure the main-world cost of the plugin for each frame, without a window or GPU.
//!
//! `frame_cost <recipe.json> <package-root> [--humans <n>] [--frames <n>]`
//!
//! The values include the plugin systems, transform propagation, and asset events.
//! They do not include mesh upload or rendering.
use bevy::{asset::AssetPlugin, prelude::*};
use bevy_human::{
    HumanBuildState, HumanDiagnostics, HumanPackageRegistry, HumanPlugin, HumanRecipe, HumanRequest,
};
use std::{
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

#[derive(Resource, Default)]
struct MeshWrites(usize);

fn count_mesh_writes(mut events: MessageReader<AssetEvent<Mesh>>, mut writes: ResMut<MeshWrites>) {
    writes.0 += events
        .read()
        .filter(|event| matches!(event, AssetEvent::Modified { .. }))
        .count();
}

fn manifests(root: &PathBuf) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for package in std::fs::read_dir(root)?.flatten() {
        let Ok(revisions) = std::fs::read_dir(package.path()) else {
            continue;
        };
        for revision in revisions.flatten() {
            let manifest = revision.path().join("manifest.human.pack.json");
            if manifest.is_file() {
                found.push(manifest);
            }
        }
    }
    found.sort();
    Ok(found)
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let (Some(recipe), Some(root)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: frame_cost <recipe.json> <package-root> [--humans <n>] [--frames <n>]");
        return ExitCode::from(2);
    };
    let (mut humans, mut frames) = (1usize, 300usize);
    while let Some(name) = arguments.next() {
        let value = arguments.next().and_then(|value| value.parse().ok());
        match (name.as_str(), value) {
            ("--humans", Some(value)) if value > 0 => humans = value,
            ("--frames", Some(value)) if value > 0 => frames = value,
            _ => {
                eprintln!("invalid argument {name}");
                return ExitCode::from(2);
            }
        }
    }
    let text = std::fs::read_to_string(&recipe).expect("recipe file");
    let registry = HumanPackageRegistry::from_manifests(manifests(&PathBuf::from(root)).unwrap())
        .expect("packages");
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(registry)
    .init_resource::<MeshWrites>()
    .add_systems(Last, count_mesh_writes);

    let started = Instant::now();
    let roots: Vec<Entity> = (0..humans)
        .map(|index| {
            app.world_mut()
                .spawn((
                    HumanRequest::from_recipe(HumanRecipe::from_json(&text).unwrap().into_recipe()),
                    Transform::from_xyz(index as f32, 0.0, 0.0),
                ))
                .id()
        })
        .collect();
    let mut install = Vec::new();
    loop {
        let frame = Instant::now();
        app.update();
        install.push(frame.elapsed().as_secs_f64() * 1000.0);
        let done = roots.iter().all(|root| {
            app.world()
                .get::<HumanDiagnostics>(*root)
                .is_some_and(|diagnostics| diagnostics.in_flight == 0)
                && matches!(
                    app.world().get::<HumanBuildState>(*root),
                    Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
                )
        });
        if done {
            break;
        }
        if started.elapsed() > Duration::from_secs(120) {
            eprintln!("the build did not complete");
            return ExitCode::FAILURE;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    if let Some(root) = roots
        .iter()
        .find(|root| !matches!(app.world().get(**root), Some(HumanBuildState::Ready)))
    {
        eprintln!(
            "build failed: {:?}",
            app.world().get::<HumanBuildState>(*root)
        );
        return ExitCode::FAILURE;
    }
    let ready_ms = started.elapsed().as_secs_f64() * 1000.0;
    let largest_install = install.iter().copied().fold(0.0, f64::max);
    for _ in 0..10 {
        app.update();
    }
    app.world_mut().resource_mut::<MeshWrites>().0 = 0;
    let mut samples = Vec::with_capacity(frames);
    for _ in 0..frames {
        // A real frame interval, so that playback advances as in an application.
        std::thread::sleep(Duration::from_millis(4));
        let frame = Instant::now();
        app.update();
        samples.push(frame.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    let rank =
        |fraction: f64| samples[((fraction * frames as f64).ceil() as usize).clamp(1, frames) - 1];
    let writes = app.world().resource::<MeshWrites>().0;
    println!("recipe: {recipe}");
    println!("humans: {humans} frames: {frames}");
    println!("optimized_build: {}", !cfg!(debug_assertions));
    println!("ready_ms: {ready_ms:.1}");
    println!("largest_frame_during_build_ms: {largest_install:.3}");
    println!(
        "frame_ms: median={:.3} p95={:.3} max={:.3}",
        rank(0.5),
        rank(0.95),
        samples[frames - 1]
    );
    println!(
        "mesh_writes_per_frame: {:.2}",
        writes as f64 / frames as f64
    );
    ExitCode::SUCCESS
}

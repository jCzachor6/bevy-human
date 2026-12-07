//! Headless generated-human install. No window, camera, light, ground, or UI.
use bevy::{asset::AssetPlugin, prelude::*};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanOwned, HumanPackageRegistry, HumanPart,
    HumanPlugin, HumanRequest,
};
use human_core::HumanRecipe;
use std::{
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let recipe_path = PathBuf::from(
        args.next()
            .ok_or("usage: generate_body <recipe> --package-root <dir>")?,
    );
    let mut package_root = None;
    while let Some(flag) = args.next() {
        if flag == "--package-root" {
            package_root = Some(PathBuf::from(args.next().ok_or("missing package root")?));
        } else {
            return Err(format!("unknown argument {flag}").into());
        }
    }
    let package_root = package_root.ok_or("pass --package-root")?;
    let text = std::fs::read_to_string(&recipe_path)?;
    let recipe = HumanRecipe::from_json(&text)?.into_recipe();
    let registry = HumanPackageRegistry::from_manifests(manifests(&package_root)?)?;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanPlugin))
        .insert_resource(registry)
        .add_systems(Startup, move |mut commands: Commands| {
            commands.spawn((
                HumanRequest::from_recipe(recipe.clone()),
                Transform::from_xyz(1.0, 2.0, 3.0),
            ));
        });
    let started = Instant::now();
    let entity = loop {
        app.update();
        let found = app
            .world_mut()
            .query_filtered::<Entity, With<HumanRequest>>()
            .iter(app.world())
            .next();
        if let Some(entity) = found {
            break entity;
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err("the human root was not spawned".into());
        }
    };
    let started = Instant::now();
    loop {
        app.update();
        let world = app.world();
        let state = world.get::<HumanBuildState>(entity).cloned();
        let in_flight = world
            .get::<HumanDiagnostics>(entity)
            .map(|diagnostics| diagnostics.in_flight)
            .unwrap_or(0);
        match state {
            Some(HumanBuildState::Ready) if in_flight == 0 => break,
            Some(HumanBuildState::Failed(error)) if in_flight == 0 => {
                return Err(error.to_string().into());
            }
            _ if started.elapsed() > Duration::from_secs(90) => {
                return Err("headless generation timed out".into());
            }
            _ => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    let world = app.world();
    let active = world
        .get::<HumanActive>(entity)
        .ok_or("ready human has no active generation")?
        .clone();
    let transform = *world
        .get::<Transform>(entity)
        .ok_or("host transform is missing")?;
    let mesh_ids: Vec<_> = {
        let mut query = app
            .world_mut()
            .query::<(&HumanOwned, &HumanPart, &Mesh3d)>();
        query
            .iter(app.world())
            .filter_map(|(owned, part, mesh)| {
                (*part == HumanPart::Body && owned.root == entity).then_some(mesh.0.clone())
            })
            .collect()
    };
    let bodies = mesh_ids.len();
    let mut positions_finite = true;
    let meshes = app.world().resource::<Assets<Mesh>>();
    for id in &mesh_ids {
        let mesh = meshes.get(id).ok_or("body mesh asset is missing")?;
        positions_finite &= finite_attribute(mesh, Mesh::ATTRIBUTE_POSITION)?;
        positions_finite &= finite_attribute(mesh, Mesh::ATTRIBUTE_NORMAL)?;
    }
    let bounds = active.rest_bounds;
    println!("logical_vertices: {}", active.logical_vertices);
    println!("render_vertices: {}", active.render_vertices);
    println!("triangles: {}", active.triangles);
    println!(
        "bounds_min: {} {} {}",
        bounds.min.x, bounds.min.y, bounds.min.z
    );
    println!(
        "bounds_max: {} {} {}",
        bounds.max.x, bounds.max.y, bounds.max.z
    );
    println!(
        "bounds_finite: {}",
        bounds.min.is_finite() && bounds.max.is_finite()
    );
    println!("bounds_nonempty: {}", bounds.min.cmplt(bounds.max).any());
    println!("visible_min_y: {}", active.visible_min_y);
    println!("positions_finite: {positions_finite}");
    println!("position_digest: {}", active.position_digest);
    println!("body_meshes: {bodies}");
    println!(
        "host_transform: {} {} {}",
        transform.translation.x, transform.translation.y, transform.translation.z
    );
    println!("installed: true");
    println!("recipe: {}", recipe_path.display());
    Ok(())
}

fn finite_attribute(
    mesh: &Mesh,
    attribute: bevy::mesh::MeshVertexAttribute,
) -> Result<bool, String> {
    use bevy::mesh::VertexAttributeValues;
    let Some(values) = mesh.attribute(attribute) else {
        return Err(format!("mesh is missing {}", attribute.name));
    };
    let VertexAttributeValues::Float32x3(values) = values else {
        return Err(format!("{} is not Float32x3", attribute.name));
    };
    Ok(values
        .iter()
        .all(|value| value.iter().all(|channel| channel.is_finite())))
}

fn manifests(root: &std::path::Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        let Ok(revisions) = std::fs::read_dir(entry.path()) else {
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
    if found.is_empty() {
        return Err(format!("no package manifests under {}", root.display()));
    }
    Ok(found)
}

//! Reload check for build outputs, in a process that is separate from the exporter.
//!
//! The GLB is loaded with Bevy's glTF loader and its clips are played with Bevy's animation
//! player. Joint and vertex positions are compared with a live build of the same recipe.
//! An optional baked file is decoded and compared with the same live build.
//!
//! Usage: `load_export <file.glb> <recipe.json> <package-root> [--baked <file>]
//! [--root-motion in_place|preserve|extract]`
//! Or use `load_export --prebuilt <file.baked> <recipe.json> <package-root>`
//! to install a runtime bake through the game registry.
use bevy::{
    animation::AnimationPlugin,
    asset::{AssetPlugin, LoadState},
    gltf::{Gltf, GltfPlugin},
    image::ImagePlugin,
    mesh::{MeshPlugin, VertexAttributeValues, skinning::SkinnedMesh},
    prelude::*,
    world_serialization::{WorldAssetRoot, WorldSerializationPlugin},
};
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    codec::baked::decode_baked,
    export::{body_material, notices},
    generate::{assemble, capabilities, outfit_assets, pose_data, rig_assets, source_clip},
    package::{load_clip_and_rig, merge_catalogs, packages_for_recipe},
};
use human_core::{
    HumanRecipe,
    animation::adapt_clip,
    build::ResolvedHuman,
    export::{BakedClip, ExportHuman, bake_clip, export_human},
    outline::Outline,
    recipe::RootMotion,
    rig::{FittedRig, RigAssets, gpu4_weights},
};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::Instant,
};

/// Largest accepted difference between a reloaded and a live position, in meters.
const POSITION_LIMIT: f32 = 1e-4;

struct Live {
    human: ExportHuman,
    fitted: FittedRig,
    outline: Option<Outline>,
    rig_assets: Arc<RigAssets>,
    packages: Vec<ValidatedPackage>,
    recipe_clip: Option<(String, RootMotion)>,
}

fn live_build(recipe: &str, root: &Path) -> Result<Live, Box<dyn std::error::Error>> {
    let limits = PackageLimits::default();
    let checked = HumanRecipe::from_json(&std::fs::read_to_string(recipe)?)?;
    let packages = packages_for_recipe(root, &checked, &limits)?;
    let catalog = merge_catalogs(&packages)?;
    let model_id = checked.recipe().model.clone();
    let owner = packages
        .iter()
        .find(|package| package.catalog.models.contains_key(&model_id))
        .ok_or("the recipe model is not in a selected package")?;
    let imported = owner.load_model(&model_id)?;
    let targets = owner.load_targets(&model_id)?;
    let assets = body_assets(&imported, &targets)?;
    let outfit = outfit_assets(&packages, &checked, &imported.base)?;
    let rig = rig_assets(&packages, &checked, &imported.base)?.ok_or("the recipe has no rig")?;
    let (pose, expression, clip) = pose_data(&packages, &checked, &imported.base)?;
    let mut resolved = ResolvedHuman::with_body(
        checked,
        Arc::new(catalog),
        Arc::new(imported.base.clone()),
        assets,
        &capabilities(),
    )?;
    let rig_assets = Arc::new(rig);
    resolved.outfit = Some(Arc::new(outfit));
    resolved.rig = Some(rig_assets.clone());
    resolved.pose = pose.map(Arc::new);
    resolved.expression = expression.map(Arc::new);
    resolved.clip = clip.map(Arc::new);
    let generated = Arc::unwrap_or_clone(assemble(&resolved, None)?.core.generated);
    let human = export_human(
        &resolved,
        &generated,
        body_material(&resolved),
        notices(&packages)?,
    )?;
    let recipe_clip = resolved
        .recipe
        .recipe()
        .pose
        .animation
        .as_ref()
        .map(|animation| (animation.asset.as_str().to_owned(), animation.root_motion));
    Ok(Live {
        human,
        outline: Outline::of(&generated),
        fitted: generated.rig.ok_or("no fitted rig")?,
        rig_assets,
        packages,
        recipe_clip,
    })
}

impl Live {
    /// Adapt the source clip that a GLB animation name identifies.
    fn clip(
        &self,
        name: &str,
        forced: Option<RootMotion>,
    ) -> Result<BakedClip, Box<dyn std::error::Error>> {
        let (variant, source, default) = match name.strip_suffix("_RM") {
            Some(source) => ("root_motion", source, RootMotion::Preserve),
            None => ("in_place", name, RootMotion::InPlace),
        };
        // The name of a clip in the file leaves out its package.
        let path = format!("/animations/{variant}/{source}");
        let id = self
            .packages
            .iter()
            .flat_map(|package| package.catalog.animations.keys())
            .find(|id| id.as_str().ends_with(&path))
            .ok_or_else(|| format!("no package has the clip {path}"))?;
        let policy = forced.unwrap_or_else(|| match &self.recipe_clip {
            Some((asset, policy)) if asset == id.as_str() => *policy,
            _ => default,
        });
        let (rig, clip) = load_clip_and_rig(&self.packages, id)?;
        let clip = source_clip(&rig, clip)?;
        let mut adapted = adapt_clip(&self.rig_assets.profile, &clip, &self.fitted)?;
        if let Some(outline) = &self.outline {
            adapted.clear_arms(outline);
        }
        Ok(bake_clip(&adapted, policy))
    }
}

fn wait(app: &mut App, what: &str, mut done: impl FnMut(&mut World) -> Result<bool, String>) {
    let started = Instant::now();
    loop {
        app.update();
        match done(app.world_mut()) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => panic!("{what}: {error}"),
        }
        assert!(started.elapsed().as_secs() < 180, "{what}: timed out");
    }
}

/// Positions of every skinned mesh with the current joint transforms, keyed by its node name.
fn skinned_meshes(world: &mut World) -> Vec<(String, Vec<Vec3>)> {
    let mut query = world.query::<(&Mesh3d, &SkinnedMesh, &ChildOf)>();
    let mut result = Vec::new();
    for (mesh, skin, parent) in query.iter(world) {
        let name = world
            .get::<Name>(parent.parent())
            .map_or_else(String::new, |name| name.to_string());
        let mesh = world.resource::<Assets<Mesh>>().get(&mesh.0).expect("mesh");
        let binds = world
            .resource::<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>()
            .get(&skin.inverse_bindposes)
            .expect("inverse bind poses");
        let matrices: Vec<Mat4> = skin
            .joints
            .iter()
            .zip(binds.iter())
            .map(|(joint, bind)| {
                world
                    .get::<GlobalTransform>(*joint)
                    .expect("joint")
                    .to_matrix()
                    * *bind
            })
            .collect();
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("{name} has no positions");
        };
        let Some(VertexAttributeValues::Uint16x4(joints)) =
            mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
        else {
            panic!("{name} has no joint indices");
        };
        let Some(VertexAttributeValues::Float32x4(weights)) =
            mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
        else {
            panic!("{name} has no joint weights");
        };
        let posed = positions
            .iter()
            .zip(joints)
            .zip(weights)
            .map(|((position, joints), weights)| {
                let rest = Vec3::from_array(*position);
                joints
                    .iter()
                    .zip(weights)
                    .map(|(joint, weight)| {
                        matrices[*joint as usize].transform_point3(rest) * *weight
                    })
                    .sum()
            })
            .collect();
        result.push((name, posed));
    }
    result
}

fn load_prebuilt(
    file: &Path,
    recipe: &Path,
    root: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use bevy_human::prelude::*;

    let limits = PackageLimits::default();
    let bytes = human_assets::path::read_bounded(recipe, limits.json_bytes)?;
    let checked = HumanRecipe::from_json(std::str::from_utf8(&bytes)?)?;
    let path = std::path::absolute(file)?;
    let registry =
        HumanPackageRegistry::for_recipe(&PackageSource::disk(root)?, &checked, &limits)?
            .with_prebuilt(
                &checked,
                PackageSource::disk(path.parent().ok_or("missing bake directory")?)?,
                path.file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("invalid bake name")?,
                &limits,
            )?;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(registry);
    let actor = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(checked.into_recipe()))
        .id();
    wait(&mut app, "prebuilt load", |world| {
        match world.get::<HumanBuildState>(actor) {
            Some(HumanBuildState::Ready) => Ok(true),
            Some(HumanBuildState::Failed(e)) => Err(e.to_string()),
            _ => Ok(false),
        }
    });
    let source = app
        .world()
        .get::<HumanBuildSource>(actor)
        .ok_or("missing source")?;
    println!("{} {source:?}", file.display());
    if *source == HumanBuildSource::Rebuilt
        && let Some(report) = app.world().get::<HumanDiagnostics>(actor)
        && let Some(reason) = report.warnings.iter().find(|w| w.starts_with("prebuilt "))
    {
        eprintln!("{reason}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1).peekable();
    let prebuilt = arguments.next_if(|flag| flag == "--prebuilt").is_some();
    let (Some(glb), Some(recipe), Some(root)) =
        (arguments.next(), arguments.next(), arguments.next())
    else {
        eprintln!(
            "usage: load_export <file.glb> <recipe.json> <package-root> [--baked <file>] [--root-motion <policy>]\n       load_export --prebuilt <file.baked> <recipe.json> <package-root>"
        );
        return ExitCode::from(2);
    };
    if prebuilt {
        if arguments.next().is_some() {
            return ExitCode::from(2);
        }
        return match load_prebuilt(Path::new(&glb), Path::new(&recipe), Path::new(&root)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let mut baked = None;
    let mut forced = None;
    while let Some(flag) = arguments.next() {
        let value = arguments.next().expect("option value");
        match flag.as_str() {
            "--baked" => baked = Some(value),
            "--root-motion" => {
                forced = Some(match value.as_str() {
                    "in_place" => RootMotion::InPlace,
                    "preserve" => RootMotion::Preserve,
                    "extract" => RootMotion::Extract,
                    other => panic!("unknown root motion policy {other}"),
                })
            }
            other => panic!("unknown option {other}"),
        }
    }
    let live = live_build(&recipe, Path::new(&root)).expect("live build");
    let rig = live.human.rig.as_ref().expect("rigged live build");
    let mut failed = false;

    if let Some(path) = baked {
        let reopened = decode_baked(
            &std::fs::read(&path).expect("baked file"),
            &PackageLimits::default(),
        )
        .expect("valid baked file");
        let same = reopened == live.human;
        println!("baked: {} equal_to_live_build={same}", path);
        failed |= !same;
    }

    let glb = PathBuf::from(glb).canonicalize().expect("GLB path");
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin {
            file_path: glb.parent().unwrap().to_string_lossy().into_owned(),
            ..default()
        },
        WorldSerializationPlugin,
        MeshPlugin,
        ImagePlugin::default(),
        AnimationPlugin,
        GltfPlugin::default(),
    ));
    // The glTF loader is registered when the plugins finish. `App::run` is not used here.
    app.finish();
    app.cleanup();
    let handle: Handle<Gltf> = app
        .world()
        .resource::<AssetServer>()
        .load(glb.file_name().unwrap().to_string_lossy().into_owned());
    let id = handle.id();
    wait(&mut app, "GLB load", |world| {
        let server = world.resource::<AssetServer>();
        match server.load_state(id) {
            LoadState::Loaded => Ok(server.is_loaded_with_dependencies(id)),
            LoadState::Failed(error) => Err(error.to_string()),
            _ => Ok(false),
        }
    });
    let (scene, mut animations) = {
        let asset = app.world().resource::<Assets<Gltf>>().get(id).unwrap();
        let animations: Vec<(String, Handle<AnimationClip>)> = asset
            .named_animations
            .iter()
            .map(|(name, clip)| (name.to_string(), clip.clone()))
            .collect();
        (
            asset.default_scene.clone().expect("default scene"),
            animations,
        )
    };
    animations.sort_by(|a, b| a.0.cmp(&b.0));
    // The recipe clip must be in a skinned file. An empty file must not pass.
    if let Some((asset, _)) = &live.recipe_clip {
        let expected = match asset.rsplit_once('/') {
            Some((group, name)) if group.ends_with("root_motion") => format!("{name}_RM"),
            Some((_, name)) => name.to_owned(),
            None => asset.clone(),
        };
        if !animations.iter().any(|(name, _)| *name == expected) {
            println!("FAILED: the GLB does not contain the recipe clip {expected}");
            return ExitCode::FAILURE;
        }
    }
    app.world_mut().spawn(WorldAssetRoot(scene));
    wait(&mut app, "scene spawn", |world| {
        let mut players = world.query::<&AnimationPlayer>();
        let mut skins = world.query::<&SkinnedMesh>();
        Ok(skins.iter(world).count() > 0
            && (animations.is_empty() || players.iter(world).count() > 0))
    });
    app.update();

    // Rest check: the scene as loaded, before any clip plays.
    let gpu: Vec<_> = live
        .human
        .meshes
        .iter()
        .map(|mesh| gpu4_weights(&mesh.weights).expect("gpu4 weights"))
        .collect();
    let compare = |app: &mut App, label: &str, locals: &[human_core::rig::LocalTransform]| {
        let globals = rig.globals(locals).expect("globals");
        let matrices = rig.joint_matrices(locals).expect("matrices");
        let world = app.world_mut();
        let joints = {
            let mut query = world.query::<&SkinnedMesh>();
            query
                .iter(world)
                .next()
                .expect("skinned mesh")
                .joints
                .clone()
        };
        assert_eq!(joints.len(), rig.names.len(), "joint count");
        let mut joint_error = 0f32;
        for (index, joint) in joints.iter().enumerate() {
            assert_eq!(
                world.get::<Name>(*joint).unwrap().as_str(),
                rig.names[index]
            );
            let loaded = world.get::<GlobalTransform>(*joint).unwrap().translation();
            let expected = globals[index].transform_point3(Vec3::ZERO);
            joint_error = joint_error.max((loaded - expected).length());
        }
        let mut vertex_error = 0f32;
        let mut vertices = 0;
        let loaded = skinned_meshes(world);
        for (mesh, skin) in live.human.meshes.iter().zip(&gpu) {
            if mesh.indices.is_empty() {
                continue;
            }
            let node = format!("mesh.{}", mesh.name);
            let (_, positions) = loaded
                .iter()
                .find(|(name, _)| *name == node)
                .unwrap_or_else(|| panic!("the scene has no node {node}"));
            assert_eq!(positions.len(), mesh.positions.len(), "{node} vertex count");
            for (index, position) in positions.iter().enumerate() {
                let expected: Vec3 = skin.joints[index]
                    .iter()
                    .zip(skin.weights[index])
                    .map(|(joint, weight)| {
                        matrices[*joint as usize].transform_point3(mesh.positions[index]) * weight
                    })
                    .sum();
                vertex_error = vertex_error.max((*position - expected).length());
            }
            vertices += positions.len();
        }
        let ok = joint_error <= POSITION_LIMIT && vertex_error <= POSITION_LIMIT;
        println!(
            "{label}: joints={} max_joint_error={joint_error:.2e} vertices={vertices} max_vertex_error={vertex_error:.2e} {}",
            joints.len(),
            if ok { "ok" } else { "FAILED" }
        );
        ok
    };
    failed |= !compare(&mut app, "initial pose", &rig.pose_local);

    let player = {
        let world = app.world_mut();
        let mut query = world.query_filtered::<Entity, With<AnimationPlayer>>();
        query.iter(world).next()
    };
    for (name, clip) in &animations {
        let player = player.expect("animation player");
        let baked = live.clip(name, forced).expect("live clip");
        let (graph, node) = AnimationGraph::from_clip(clip.clone());
        let graph = app
            .world_mut()
            .resource_mut::<Assets<AnimationGraph>>()
            .add(graph);
        app.world_mut()
            .entity_mut(player)
            .insert(AnimationGraphHandle(graph));
        let mut all = true;
        for fraction in [0.0, 0.31, 0.5, 0.83, 1.0] {
            let time = baked.duration * fraction;
            {
                let mut entity = app.world_mut().entity_mut(player);
                let mut player = entity.get_mut::<AnimationPlayer>().unwrap();
                player.stop_all();
                player.play(node).pause().seek_to(time);
            }
            app.update();
            app.update();
            let locals = rig.posed(&baked, time);
            all &= compare(&mut app, &format!("{name} t={time:.3}"), &locals);
        }
        failed |= !all;
    }
    println!(
        "checked: {} animations, limit {POSITION_LIMIT} m: {}",
        animations.len(),
        if failed { "FAILED" } else { "ok" }
    );
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

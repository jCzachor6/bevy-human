//! Real-package plugin checks for CPU-full and GPU4 skinning installation.
#![cfg(feature = "render")]
use bevy::{asset::AssetPlugin, mesh::VertexAttributeValues, prelude::*};
use bevy_human::{
    HumanActive, HumanBuildState, HumanCpuSkin, HumanDiagnostics, HumanOwned, HumanPackageRegistry,
    HumanPart, HumanPlugin, HumanRecipe, HumanRequest, HumanSkeleton, HumanSkinning,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn pump(app: &mut App, root: Entity) {
    let started = Instant::now();
    loop {
        app.update();
        if app
            .world()
            .get::<HumanDiagnostics>(root)
            .is_some_and(|diagnostics| diagnostics.in_flight == 0)
            && matches!(
                app.world().get::<HumanBuildState>(root),
                Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
            )
        {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        app.update();
    }
}

fn test_app() -> App {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let registry = HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        root.join("human.motion/people-v1/manifest.human.pack.json"),
        root.join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
    ])
    .unwrap();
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
    app
}

/// Number of mesh changes that the asset system reported. Each one is a new upload.
#[derive(Resource, Default)]
struct MeshWrites(usize);

fn count_mesh_writes(mut events: MessageReader<AssetEvent<Mesh>>, mut writes: ResMut<MeshWrites>) {
    writes.0 += events
        .read()
        .filter(|event| matches!(event, AssetEvent::Modified { .. }))
        .count();
}

/// Run some frames and return the mesh changes of those frames.
fn writes_in_frames(app: &mut App, frames: usize) -> usize {
    app.world_mut().resource_mut::<MeshWrites>().0 = 0;
    for _ in 0..frames {
        app.update();
    }
    app.world().resource::<MeshWrites>().0
}

fn spawn_recipe(app: &mut App, text: &str) -> Entity {
    app.world_mut()
        .spawn((
            HumanRequest::from_recipe(HumanRecipe::from_json(text).unwrap().into_recipe()),
            Transform::from_xyz(3.0, 2.0, 1.0),
        ))
        .id()
}

fn body_child(app: &mut App, root: Entity) -> Entity {
    let mut query = app.world_mut().query::<(Entity, &HumanOwned, &HumanPart)>();
    query
        .iter(app.world())
        .find(|(_, owned, part)| owned.root == root && **part == HumanPart::Body)
        .map(|(entity, _, _)| entity)
        .unwrap()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn gpu4_mesh_contains_four_influences_and_skinned_joint_handles() {
    let mut app = test_app();
    let root = spawn_recipe(
        &mut app,
        include_str!("../../../assets/humans/rigged-gpu4.human.json"),
    );
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    assert_eq!(skeleton.canonical_joints, 65);
    assert!(skeleton.joints.len() > 65);
    assert_eq!(skeleton.names.len(), skeleton.joints.len());
    let skinning = app.world().get::<HumanSkinning>(root).unwrap().clone();
    assert_eq!(skinning.mode, Some(human_core::recipe::Skinning::Gpu4));
    assert_eq!(skinning.joints, skeleton.joints.len());
    assert!(skinning.bind_pose_max_error < 1e-5);
    assert!(skinning.gpu4_max_discarded_weight >= 0.0);
    let body = body_child(&mut app, root);
    let skinned = app
        .world()
        .get::<bevy::mesh::skinning::SkinnedMesh>(body)
        .expect("gpu4 body has SkinnedMesh");
    assert_eq!(skinned.joints.len(), skeleton.joints.len());
    let binds = app
        .world()
        .resource::<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>()
        .get(&skinned.inverse_bindposes)
        .unwrap();
    assert_eq!(binds.len(), skeleton.joints.len());
    let mesh3d = app.world().get::<Mesh3d>(body).unwrap();
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&mesh3d.0).unwrap();
    let Some(VertexAttributeValues::Uint16x4(joints)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
    else {
        panic!("missing joint indices");
    };
    let Some(VertexAttributeValues::Float32x4(weights)) =
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
    else {
        panic!("missing joint weights");
    };
    assert_eq!(joints.len(), weights.len());
    for weights in weights {
        assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn cpu_full_updates_its_owned_mesh_when_a_joint_transform_changes() {
    let mut app = test_app();
    let root = spawn_recipe(
        &mut app,
        include_str!("../../../assets/humans/rigged.human.json"),
    );
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    assert_eq!(skeleton.canonical_joints, 65);
    let body = body_child(&mut app, root);
    assert!(
        app.world()
            .get::<bevy::mesh::skinning::SkinnedMesh>(body)
            .is_none()
    );
    let cpu = app.world().get::<HumanCpuSkin>(body).unwrap();
    assert_eq!(cpu.weights.len(), cpu.rest_geometry.positions.len());
    let rest = cpu.rest_geometry.positions.clone();
    // The root sits at (3, 2, 1). CPU skinning writes human-local mesh positions, so
    // the host placement must not be applied twice while the rest pose is unchanged.
    let mesh3d = app.world().get::<Mesh3d>(body).unwrap();
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&mesh3d.0).unwrap();
    let Some(VertexAttributeValues::Float32x3(initial)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing rest positions");
    };
    let difference = initial
        .iter()
        .zip(&rest)
        .map(|(posed, rest)| Vec3::from_array(*posed).distance(*rest))
        .fold(0.0f32, f32::max);
    if difference >= 1e-5 {
        let mesh_global = app.world().get::<GlobalTransform>(body).unwrap();
        let root_transform = app.world().get::<GlobalTransform>(root).unwrap();
        eprintln!("mesh {mesh_global:?} root {root_transform:?} max {difference}");
    }
    assert!(difference < 1e-5);
    // A pose that does not change must not write the mesh again.
    assert_eq!(writes_in_frames(&mut app, 6), 0);
    let upperarm = skeleton
        .names
        .iter()
        .position(|name| name == "upperarm_l")
        .unwrap();
    let joint = skeleton.joints[upperarm];
    let mut transform = *app.world().get::<Transform>(joint).unwrap();
    transform.rotation = Quat::from_rotation_z(0.35) * transform.rotation;
    *app.world_mut().get_mut::<Transform>(joint).unwrap() = transform;
    // The changed joint gives a write. The frames after it give none.
    assert!(writes_in_frames(&mut app, 3) >= 1);
    assert_eq!(writes_in_frames(&mut app, 6), 0);
    let mesh3d = app.world().get::<Mesh3d>(body).unwrap();
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&mesh3d.0).unwrap();
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing posed positions");
    };
    let mut moved = 0usize;
    for (posed, rest) in positions.iter().zip(&rest) {
        if Vec3::from_array(*posed).distance(*rest) > 1e-4 {
            moved += 1;
        }
    }
    assert!(moved > 0, "CPU skinning did not update the mesh");
    let active = app.world().get::<HumanActive>(root).unwrap();
    assert_eq!(
        active.position_digest,
        human_core::deform::logical_position_digest(
            &app.world()
                .get::<bevy_human::HumanInspection>(root)
                .unwrap()
                .generated
                .logical_positions
        )
    );
}

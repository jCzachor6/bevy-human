//! Headless S1 API probe. The triangle is diagnostic geometry, not a generated human.
use bevy::{
    asset::{AssetApp, RenderAssetUsages},
    mesh::{
        Indices, PrimitiveTopology,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use bevy_human::{HumanPlugin, HumanRecipeAsset};
use futures_lite::future;
use std::time::{Duration, Instant};

#[derive(Message)]
struct ProbeComplete;

#[derive(Resource)]
struct Probe {
    recipe: Handle<HumanRecipeAsset>,
    task: Option<Task<u32>>,
    task_done: bool,
    message_seen: bool,
    mesh: Handle<Mesh>,
    graph: Handle<AnimationGraph>,
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut binds: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut clips: ResMut<Assets<AnimationClip>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut messages: MessageWriter<ProbeComplete>,
) {
    // This assignment proves that the core and Bevy use the same glam Vec3 type.
    let core_position = human_core::Vec3::ZERO;
    let _: bevy::math::Vec3 = core_position;
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    );
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    let mesh = meshes.add(mesh);
    let joint = commands.spawn(Transform::IDENTITY).id();
    commands.spawn((
        Mesh3d(mesh.clone()),
        SkinnedMesh {
            inverse_bindposes: binds.add(vec![Mat4::IDENTITY]),
            joints: vec![joint],
        },
    ));
    let mut clip = AnimationClip::default();
    clip.set_duration(1.0);
    let (graph, node) = AnimationGraph::from_clip(clips.add(clip));
    let graph = graphs.add(graph);
    let mut player = AnimationPlayer::default();
    player.play(node).repeat();
    commands.spawn((player, AnimationGraphHandle(graph.clone())));
    commands.insert_resource(Probe {
        recipe: server.load("humans/default.human.json"),
        task: Some(AsyncComputeTaskPool::get().spawn(async { 42 })),
        task_done: false,
        message_seen: false,
        mesh,
        graph,
    });
    messages.write(ProbeComplete);
}

fn poll(mut probe: ResMut<Probe>, mut messages: MessageReader<ProbeComplete>) {
    probe.message_seen |= messages.read().next().is_some();
    if let Some(task) = probe.task.as_mut()
        && let Some(result) = future::block_on(future::poll_once(task))
    {
        assert_eq!(result, 42);
        probe.task_done = true;
        probe.task = None;
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: format!("{}/../../assets", env!("CARGO_MANIFEST_DIR")),
            ..default()
        },
        HumanPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<SkinnedMeshInverseBindposes>()
    .init_asset::<AnimationClip>()
    .init_asset::<AnimationGraph>()
    .add_message::<ProbeComplete>()
    .add_systems(Startup, setup)
    .add_systems(Update, poll);
    let server = app.world().resource::<AssetServer>().clone();
    let loader = future::block_on(server.get_asset_loader_with_extension("human.json"))
        .expect("compound extension loader");
    assert_eq!(loader.extensions(), &["human.json"]);
    assert!(future::block_on(server.get_asset_loader_with_extension("json")).is_err());

    let started = Instant::now();
    loop {
        app.update();
        let probe = app.world().resource::<Probe>();
        if let bevy::asset::LoadState::Failed(error) = server.load_state(&probe.recipe) {
            panic!("recipe load failed: {error}");
        }
        if probe.task_done
            && probe.message_seen
            && app
                .world()
                .resource::<Assets<HumanRecipeAsset>>()
                .contains(&probe.recipe)
        {
            let mesh = app
                .world()
                .resource::<Assets<Mesh>>()
                .get(&probe.mesh)
                .unwrap();
            assert_eq!(mesh.count_vertices(), 3);
            assert!(
                app.world()
                    .resource::<Assets<AnimationGraph>>()
                    .contains(&probe.graph)
            );
            println!(
                "S1 host verified: .human.json loading, shared math, mesh/skin assets, messages, async task, animation graph. No window or GPU."
            );
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "S1 host timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

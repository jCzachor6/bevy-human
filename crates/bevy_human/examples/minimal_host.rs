//! Headless S1 API probe. The triangle is diagnostic geometry, not a generated human.
//!
//! With a package folder as argument, the probe goes on with the game path: a player and an NPC
//! that walk, hold an item, and change their outfit, through the same code as `view_human --play`.
//!
//! ```sh
//! cargo run --locked -p bevy_human --no-default-features --features animation --example minimal_host -- assets/packs
//! ```
use bevy::{
    asset::{AssetApp, RenderAssetUsages},
    mesh::{
        Indices, PrimitiveTopology,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use bevy_human::{HumanPlugin, HumanRecipe, HumanRecipeAsset, HumanRigChange};
use futures_lite::future;
use std::time::{Duration, Instant};

#[path = "support/game.rs"]
mod game;
#[path = "support/probe.rs"]
mod probe;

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

    if let Some(package_root) = std::env::args().nth(1) {
        game_probe(&package_root);
    }
}

/// The game path on the real packages: the same motion and equipment code for both actors.
fn game_probe(package_root: &str) {
    let recipe_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/humans/dressed-walk.human.json"
    );
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string(recipe_path).unwrap())
        .expect("the recipe is valid")
        .into_recipe();
    let report = probe::run_probe(std::path::Path::new(package_root), recipe)
        .unwrap_or_else(|error| panic!("game probe failed: {error}"));
    println!(
        "game probe: player ticks {}, npc ticks {}, generation {} -> {}, rig change {:?}, props on hands {}, npc generation unchanged {}, largest phase jump {:.3}, swapped {}, driven after swap {}, ticks after swap {} and {}, largest phase jump after swap {:.3}",
        report.player_ticks,
        report.npc_ticks,
        report.player_generation_before,
        report.player_generation_after,
        report.rig_change,
        report.props_on_hands,
        report.npc_generation_unchanged,
        report.largest_phase_jump,
        report.swapped,
        report.driven_after_swap,
        report.ticks_after_swap.0,
        report.ticks_after_swap.1,
        report.largest_phase_jump_after_swap,
    );
    assert!(report.props_on_hands, "a prop is not in the right hand");
    assert!(
        report.npc_generation_unchanged,
        "the outfit change rebuilt the NPC"
    );
    assert_eq!(report.rig_change, HumanRigChange::Compatible);
    assert!(
        report.largest_phase_jump < 0.2,
        "the walk phase jumped by {}",
        report.largest_phase_jump
    );
    assert!(report.player_ticks > 100 && report.npc_ticks > 100);
    assert!(report.swapped, "the controllers did not swap");
    assert!(
        report.driven_after_swap,
        "an actor is not driven after the swap"
    );
    assert!(
        report.ticks_after_swap.0 >= 59 && report.ticks_after_swap.1 >= 59,
        "the clocks stopped after the swap: {:?}",
        report.ticks_after_swap
    );
    assert!(
        report.largest_phase_jump_after_swap < 0.2,
        "the walk phase jumped by {} after the swap",
        report.largest_phase_jump_after_swap
    );
    println!("game host verified: one motion and equipment path for the player and the NPC.");
}

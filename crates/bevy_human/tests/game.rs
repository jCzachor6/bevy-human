//! A player, an NPC and a plain recipe run in one world. The game layer acts only on the roots
//! that opted in with `HumanCharacter`; the plain root keeps its recipe clip and its direct
//! clip controls. The checks use the real hm08 and UAL packages and run with and without the
//! `render` feature.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanCharacter, HumanCharacterKind, HumanDiagnostics,
    HumanFailed, HumanGamePlugin, HumanInspection, HumanMotion, HumanMotionState,
    HumanPackageRegistry, HumanPlugin, HumanReady, HumanRecipe, HumanRequest, HumanSkeleton,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const IDLE: &str = "ual.core/animations/in_place/Idle_Loop";
const TICK: f32 = 1.0 / 60.0;
/// The step for the checks of the derived motion: a time constant of 0.08 s covers most of a
/// step in two frames, so the test needs few updates.
const COARSE: f32 = 0.1;

#[derive(Resource, Default)]
struct Log {
    ready: Vec<HumanReady>,
    failed: Vec<HumanFailed>,
}

fn record(
    mut log: ResMut<Log>,
    mut ready: MessageReader<HumanReady>,
    mut failed: MessageReader<HumanFailed>,
) {
    log.ready.extend(ready.read().copied());
    log.failed.extend(failed.read().cloned());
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
        HumanGamePlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        TICK,
    )))
    .init_resource::<Log>()
    .add_systems(Last, record);
    app
}

/// The walking recipe with GPU skinning: the same human, but the render build does no CPU
/// skinning per frame, so the many updates of this test stay cheap.
fn request() -> HumanRequest {
    let mut recipe: serde_json::Value = serde_json::from_str(WALK).unwrap();
    assert_eq!(recipe["rig"]["skinning"], "cpu_full");
    recipe["rig"]["skinning"] = serde_json::json!("gpu4");
    HumanRequest::from_recipe(
        HumanRecipe::from_json(&recipe.to_string())
            .unwrap()
            .into_recipe(),
    )
}

/// Update until every root is `Ready` or `Failed` and no build is in flight.
fn pump(app: &mut App, roots: &[Entity]) {
    let started = Instant::now();
    loop {
        app.update();
        let settled = roots.iter().all(|root| {
            app.world()
                .get::<HumanDiagnostics>(*root)
                .is_some_and(|diagnostics| diagnostics.in_flight == 0)
                && matches!(
                    app.world().get::<HumanBuildState>(*root),
                    Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
                )
        });
        if settled {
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

fn joint_named(skeleton: &HumanSkeleton, name: &str) -> Entity {
    let index = skeleton
        .names
        .iter()
        .position(|candidate| candidate.as_str() == name)
        .unwrap_or_else(|| panic!("the rig has no joint {name}"));
    skeleton.joints[index]
}

fn rotation(app: &App, joint: Entity) -> Quat {
    app.world().get::<Transform>(joint).unwrap().rotation
}

fn state(app: &App, root: Entity) -> HumanMotionState {
    *app.world().get::<HumanMotionState>(root).unwrap()
}

fn drive(app: &mut App, roots: [Entity; 2], velocity: Vec3, grounded: bool, frames: usize) {
    for root in roots {
        let mut motion = app.world_mut().get_mut::<HumanMotion>(root).unwrap();
        motion.velocity = velocity;
        motion.grounded = grounded;
    }
    for _ in 0..frames {
        app.update();
    }
}

fn set_step(app: &mut App, seconds: f32) {
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        seconds,
    )));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn player_npc_and_plain_recipe_share_one_world() {
    let mut app = test_app();
    let player = app
        .world_mut()
        .spawn((request(), HumanCharacter::player(), HumanMotion::default()))
        .id();
    let npc = app
        .world_mut()
        .spawn((request(), HumanCharacter::npc(), HumanMotion::default()))
        .id();
    // A plain recipe. A `HumanMotion` alone opts in to nothing.
    let plain = app
        .world_mut()
        .spawn((
            request(),
            HumanMotion {
                velocity: Vec3::new(0.0, 0.0, 3.0),
                ..HumanMotion::default()
            },
        ))
        .id();
    pump(&mut app, &[player, npc, plain]);

    // All three reach Ready.
    for root in [player, npc, plain] {
        assert!(matches!(
            app.world().get::<HumanBuildState>(root),
            Some(HumanBuildState::Ready)
        ));
        assert!(app.world().get::<HumanAnimation>(root).is_some());
    }
    let log = app.world().resource::<Log>();
    assert!(log.failed.is_empty());
    assert_eq!(log.ready.len(), 3);

    // The derived state exists on the players only.
    assert!(app.world().get::<HumanMotionState>(player).is_some());
    assert!(app.world().get::<HumanMotionState>(npc).is_some());
    assert!(app.world().get::<HumanMotionState>(plain).is_none());
    assert_eq!(
        app.world().get::<HumanCharacter>(player).unwrap().kind,
        HumanCharacterKind::Player
    );
    assert_eq!(
        app.world().get::<HumanCharacter>(npc).unwrap().kind,
        HumanCharacterKind::Npc
    );

    // Every actor still plays its recipe clip through `HumanAnimation`.
    let thighs: Vec<(Entity, Entity)> = [player, npc, plain]
        .into_iter()
        .map(|root| {
            let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
            (root, joint_named(skeleton, "thigh_l"))
        })
        .collect();
    let started: Vec<(f32, Quat)> = thighs
        .iter()
        .map(|(root, thigh)| {
            let time = app
                .world()
                .get::<HumanAnimation>(*root)
                .unwrap()
                .playback
                .time;
            (time, rotation(&app, *thigh))
        })
        .collect();
    let mut moved = [false; 3];
    for _ in 0..30 {
        app.update();
        for (index, (_, thigh)) in thighs.iter().enumerate() {
            moved[index] |= rotation(&app, *thigh).angle_between(started[index].1) > 1e-3;
        }
    }
    assert_eq!(moved, [true; 3], "a recipe clip stopped playing");
    for (index, (root, _)) in thighs.iter().enumerate() {
        let animation = app.world().get::<HumanAnimation>(*root).unwrap();
        assert_ne!(animation.playback.time, started[index].0);
    }
    assert!(app.world().get::<HumanMotionState>(plain).is_none());

    // The derived state follows the intent, and the player responds faster than the NPC.
    // A larger time step shortens the run: two frames of 0.1 s.
    set_step(&mut app, COARSE);
    app.update();
    drive(&mut app, [player, npc], Vec3::new(0.0, 0.0, 3.0), true, 2);
    let (fast, slow) = (state(&app, player), state(&app, npc));
    assert!(
        fast.speed > slow.speed && slow.speed > 0.0 && fast.speed < 3.0,
        "player {} npc {}",
        fast.speed,
        slow.speed
    );
    assert!(fast.course.abs() < 1e-3 && slow.course.abs() < 1e-3);
    drive(&mut app, [player, npc], Vec3::new(0.0, 0.0, 3.0), true, 20);
    for root in [player, npc] {
        let value = state(&app, root);
        assert!((value.speed - 3.0).abs() < 0.01);
        assert!(value.grounded);
    }
    // To the left of the facing: +X for an identity rotation.
    drive(&mut app, [player, npc], Vec3::new(3.0, 0.0, 0.0), true, 20);
    for root in [player, npc] {
        let value = state(&app, root);
        assert!((value.course - 90.0).abs() < 1.0, "course {}", value.course);
    }
    // A jump and a landing.
    drive(&mut app, [player, npc], Vec3::new(0.0, 4.0, 0.0), false, 4);
    for root in [player, npc] {
        let value = state(&app, root);
        assert!(!value.grounded && value.vertical_speed == 4.0);
    }
    drive(&mut app, [player, npc], Vec3::ZERO, true, 1);
    for root in [player, npc] {
        let value = state(&app, root);
        assert!(value.grounded && value.just_landed);
    }
    set_step(&mut app, TICK);
    // The plain root never got a state, whatever the world did.
    assert!(app.world().get::<HumanMotionState>(plain).is_none());

    // The direct clip controls of the plain root work as before.
    let idle = {
        let inspection = app.world().get::<HumanInspection>(plain).unwrap();
        let registry = app.world().resource::<HumanPackageRegistry>();
        registry
            .adapted_clip(inspection, &IDLE.parse().unwrap())
            .unwrap()
    };
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(plain).unwrap();
        animation.set_clip(idle.clone());
        animation.seek(0.5);
    }
    app.update();
    let animation = app.world().get::<HumanAnimation>(plain).unwrap();
    assert!(std::sync::Arc::ptr_eq(&animation.clip, &idle));
    assert!(animation.playback.time >= 0.5 && animation.playback.time < 0.6);
    // The opted-in actors still play their own clip.
    let other = app.world().get::<HumanAnimation>(player).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&other.clip, &idle));
}

#[test]
fn the_game_plugin_needs_the_human_plugin() {
    let result = std::panic::catch_unwind(|| {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanGamePlugin));
    });
    assert!(result.is_err());
}

//! A host without a renderer installs, plays and replaces a real dressed human.
//! These checks run with and without the `render` feature.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanActive, HumanAnimation, HumanBuildState, HumanDiagnostics, HumanFailed,
    HumanPackageRegistry, HumanPart, HumanPlugin, HumanReady, HumanRecipe, HumanRequest,
    HumanRootMotion, HumanSkeleton,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/dressed-walk.human.json"
);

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
        root.join("human.wardrobe/generated-hm08-v3/manifest.human.pack.json"),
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
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )))
    .init_resource::<Log>()
    .add_systems(Last, record);
    app
}

fn walk_json() -> String {
    std::fs::read_to_string(WALK).unwrap()
}

fn request(json: &str) -> HumanRequest {
    HumanRequest::from_recipe(HumanRecipe::from_json(json).unwrap().into_recipe())
}

/// Update until the root is `Ready` or `Failed` and no build is in flight.
fn pump(app: &mut App, root: Entity) {
    let started = Instant::now();
    loop {
        app.update();
        let settled = app
            .world()
            .get::<HumanDiagnostics>(root)
            .is_some_and(|diagnostics| diagnostics.in_flight == 0)
            && matches!(
                app.world().get::<HumanBuildState>(root),
                Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
            );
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

fn local(app: &App, joint: Entity) -> Transform {
    *app.world().get::<Transform>(joint).unwrap()
}

fn part_count(app: &mut App) -> usize {
    let mut query = app.world_mut().query::<&HumanPart>();
    query.iter(app.world()).count()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn dressed_walk_installs_and_walks() {
    let mut app = test_app();
    let root = app.world_mut().spawn(request(&walk_json())).id();
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let log = app.world().resource::<Log>();
    assert!(log.failed.is_empty());
    assert_eq!(log.ready.len(), 1);
    assert_eq!((log.ready[0].entity, log.ready[0].generation), (root, 1));

    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    assert_eq!(skeleton.joints.len(), 141);
    assert!(app.world().get::<HumanAnimation>(root).is_some());
    assert!(app.world().get::<HumanRootMotion>(root).is_some());
    let active = app.world().get::<HumanActive>(root).unwrap();
    assert_eq!(active.generation, 1);
    assert!(active.triangles > 0);
    assert!(active.render_vertices > 0);

    let thigh = joint_named(&skeleton, "thigh_l");
    let calf = joint_named(&skeleton, "calf_l");
    let before = (local(&app, thigh).rotation, local(&app, calf).rotation);
    let mut thigh_moved = false;
    let mut calf_moved = false;
    for _ in 0..30 {
        app.update();
        thigh_moved |= local(&app, thigh).rotation.angle_between(before.0) > 1e-3;
        calf_moved |= local(&app, calf).rotation.angle_between(before.1) > 1e-3;
    }
    assert!(thigh_moved && calf_moved, "the walk does not move the legs");

    #[cfg(feature = "render")]
    {
        // The body, the outfit and the face, and the hair where the build can generate it.
        let parts = 11 + usize::from(cfg!(feature = "ips"));
        let mut query = app.world_mut().query::<(&HumanPart, &Mesh3d)>();
        assert_eq!(query.iter(app.world()).count(), parts);
    }
    #[cfg(not(feature = "render"))]
    assert_eq!(part_count(&mut app), 0);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn failed_rebuild_keeps_the_previous_generation() {
    let mut app = test_app();
    let root = app.world_mut().spawn(request(&walk_json())).id();
    pump(&mut app, root);
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    let parts = part_count(&mut app);

    let mut broken: serde_json::Value = serde_json::from_str(&walk_json()).unwrap();
    broken["packages"][1]["revision"] = serde_json::json!("missing-revision");
    let broken = request(&broken.to_string());
    app.world_mut().entity_mut(root).insert(broken);
    pump(&mut app, root);

    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Failed(_))
    ));
    let log = app.world().resource::<Log>();
    assert_eq!(log.ready.len(), 1);
    assert_eq!(log.failed.len(), 1);
    assert_eq!(log.failed[0].entity, root);
    assert!(log.failed[0].previous_generation_active);

    assert_eq!(app.world().get::<HumanActive>(root).unwrap().generation, 1);
    let kept = app.world().get::<HumanSkeleton>(root).unwrap();
    assert_eq!(kept.generation, 1);
    assert_eq!(kept.joints, skeleton.joints);
    for joint in &kept.joints {
        assert!(app.world().get_entity(*joint).is_ok());
    }
    assert!(app.world().get::<HumanAnimation>(root).is_some());
    assert_eq!(part_count(&mut app), parts);
}

/// `HumanPlugin` installs the hair renderer once, also after a host that added it first.
#[cfg(feature = "render")]
#[test]
fn the_hair_renderer_is_installed_once() {
    use bevy_human::bevy_human_hair::{HairPlugin, HairRenderer, generator};
    for host_first in [false, true] {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::transform::TransformPlugin,
            AssetPlugin::default(),
        ));
        if host_first {
            app.add_plugins(HairPlugin);
        }
        app.add_plugins(HumanPlugin);
        assert!(app.is_plugin_added::<HairPlugin>());
        let renderer = app.world().resource::<HairRenderer>();
        assert_eq!(renderer.generator, generator());
        assert_eq!(renderer.motion, cfg!(feature = "hair-motion"));
    }
}

/// Without the `ips` feature a recipe with hair builds a bare scalp and says so. The snapshot
/// keeps the hair as the recipe gave it, and a new world restores it.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn the_hair_of_a_recipe_survives_a_snapshot() {
    use bevy_human::{HumanCharacter, HumanClock, HumanGameId, HumanGamePlugin, HumanSnapshot};
    let hair = serde_json::json!({
        "style": "woven_braid",
        "seed": 5,
        "length": 1.1,
        "density": 0.9,
        "curl": 0.4,
        "tint": "#54382b",
        "gray": 0.2,
        "motion": true
    });
    let mut recipe: serde_json::Value = serde_json::from_str(&walk_json()).unwrap();
    recipe["hair"] = hair.clone();
    let game = || {
        let mut app = test_app();
        app.add_plugins(HumanGamePlugin);
        app
    };
    let mut app = game();
    let actor = app
        .world_mut()
        .spawn((
            HumanGameId("braid".into()),
            request(&recipe.to_string()),
            HumanCharacter::player(),
            HumanClock::manual(),
        ))
        .id();
    pump(&mut app, actor);
    assert!(matches!(
        app.world().get::<HumanBuildState>(actor),
        Some(HumanBuildState::Ready)
    ));
    let warnings = &app.world().get::<HumanDiagnostics>(actor).unwrap().warnings;
    let hair_warnings = warnings
        .iter()
        .filter(|warning| warning.starts_with("HUMAN_UNSUPPORTED_FEATURE /hair: "))
        .count();
    assert_eq!(
        hair_warnings,
        usize::from(!cfg!(feature = "ips")),
        "{warnings:?}"
    );
    let saved = HumanSnapshot::capture(app.world_mut(), actor).unwrap();
    let encoded = serde_json::to_value(&saved).unwrap();
    assert_eq!(encoded["recipe"]["hair"], hair);
    let saved: HumanSnapshot = serde_json::from_value(encoded).unwrap();
    let mut next = game();
    let restored = saved.restore(next.world_mut()).unwrap();
    pump(&mut next, restored);
    assert!(matches!(
        next.world().get::<HumanBuildState>(restored),
        Some(HumanBuildState::Ready)
    ));
    let Some(HumanRequest::Recipe(again)) = next.world().get::<HumanRequest>(restored) else {
        panic!("the restored actor has no recipe");
    };
    assert_eq!(serde_json::to_value(&again.hair).unwrap(), hair);
    let again = HumanSnapshot::capture(next.world_mut(), restored);
    assert_eq!(
        serde_json::to_value(again.unwrap()).unwrap()["recipe"]["hair"],
        hair
    );
}

//! A hidden root hides the whole character, and a part kept hidden stays hidden through
//! a rebuild. The checks read `InheritedVisibility`, so they need the `render` feature.
#![cfg(feature = "render")]
use bevy::{
    asset::AssetPlugin, camera::visibility::VisibilityPlugin, prelude::*, time::TimeUpdateStrategy,
};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanHiddenParts, HumanOwned,
    HumanPackageRegistry, HumanPart, HumanPlugin, HumanRecipe, HumanRequest, HumanSkeleton,
    human_core,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/dressed-walk.human.json"
);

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
        VisibilityPlugin,
        HumanPlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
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

/// Update until the root shows generation `generation` and it is `Ready`. The generation
/// before it is `Ready` too, so this waits for the new one.
fn wait_for_generation(app: &mut App, root: Entity, generation: u64) {
    let started = Instant::now();
    loop {
        app.update();
        let state = app.world().get::<HumanBuildState>(root).cloned();
        if let Some(HumanBuildState::Failed(error)) = &state {
            panic!("rebuild failed: {error}");
        }
        let shown = app
            .world()
            .get::<HumanActive>(root)
            .is_some_and(|active| active.generation == generation);
        if shown && matches!(state, Some(HumanBuildState::Ready)) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "rebuild timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        app.update();
    }
}

/// Two updates, so a change reaches the visibility of the children in the same frame.
fn settle(app: &mut App) {
    app.update();
    app.update();
}

fn joint_named(skeleton: &HumanSkeleton, name: &str) -> Entity {
    let index = skeleton
        .names
        .iter()
        .position(|candidate| candidate.as_str() == name)
        .unwrap_or_else(|| panic!("the rig has no joint {name}"));
    skeleton.joints[index]
}

fn belt() -> HumanPart {
    HumanPart::Attachment(human_core::AssetId::new("human.wardrobe/clothes/belt").unwrap())
}

fn visible(app: &App, entity: Entity) -> bool {
    app.world()
        .get::<InheritedVisibility>(entity)
        .expect("the entity has InheritedVisibility")
        .get()
}

/// The visibility of every part of `root`, in order.
fn part_visibility(app: &mut App, root: Entity) -> Vec<(HumanPart, bool)> {
    let mut query = app
        .world_mut()
        .query::<(&HumanOwned, &HumanPart, &InheritedVisibility)>();
    let mut parts: Vec<(HumanPart, bool)> = query
        .iter(app.world())
        .filter(|(owned, _, _)| owned.root == root)
        .map(|(_, part, visible)| (part.clone(), visible.get()))
        .collect();
    parts.sort();
    parts
}

/// Each part of `root` is visible when the root is shown and the part is not in `hidden`.
fn expect_parts(app: &mut App, root: Entity, root_shown: bool, hidden: &[HumanPart]) {
    let parts = part_visibility(app, root);
    // The body, the outfit and the face, and the hair where the build can generate it.
    let count = 11 + usize::from(cfg!(feature = "ips"));
    assert_eq!(parts.len(), count, "the parts of the root");
    for (part, visible) in parts {
        let expected = root_shown && !hidden.contains(&part);
        assert_eq!(visible, expected, "visibility of {part:?}");
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe and ual.core"]
fn root_and_parent_visibility_reach_parts_and_items() {
    let mut app = test_app();
    let root = app.world_mut().spawn(request(&walk_json())).id();
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    let hand = joint_named(&skeleton, "hand_r");
    let item = app
        .world_mut()
        .spawn((Transform::default(), Visibility::Inherited, ChildOf(hand)))
        .id();
    let belt = belt();

    app.world_mut()
        .entity_mut(root)
        .insert(HumanHiddenParts::new([belt.clone()]));
    settle(&mut app);
    assert!(visible(&app, root));
    expect_parts(&mut app, root, true, std::slice::from_ref(&belt));
    assert!(visible(&app, item));

    app.world_mut().entity_mut(root).insert(Visibility::Hidden);
    settle(&mut app);
    assert!(!visible(&app, root));
    expect_parts(&mut app, root, false, std::slice::from_ref(&belt));
    assert!(
        !visible(&app, item),
        "an item under a joint follows the hidden root"
    );

    app.world_mut()
        .entity_mut(root)
        .insert(Visibility::Inherited);
    settle(&mut app);
    assert!(visible(&app, root));
    expect_parts(&mut app, root, true, std::slice::from_ref(&belt));
    assert!(visible(&app, item));

    // A hidden parent hides the root through the same propagation.
    let parent = app
        .world_mut()
        .spawn((Transform::default(), Visibility::Hidden))
        .id();
    app.world_mut().entity_mut(root).insert(ChildOf(parent));
    settle(&mut app);
    assert!(!visible(&app, root));
    expect_parts(&mut app, root, false, std::slice::from_ref(&belt));
    assert!(!visible(&app, item));

    app.world_mut()
        .entity_mut(parent)
        .insert(Visibility::Inherited);
    settle(&mut app);
    assert!(visible(&app, root));
    expect_parts(&mut app, root, true, std::slice::from_ref(&belt));
    assert!(visible(&app, item));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe and ual.core"]
fn hidden_part_survives_reload_and_show() {
    let mut app = test_app();
    let root = app.world_mut().spawn(request(&walk_json())).id();
    pump(&mut app, root);
    let belt = belt();

    app.world_mut()
        .entity_mut(root)
        .insert(HumanHiddenParts::new([belt.clone()]));
    settle(&mut app);
    expect_parts(&mut app, root, true, std::slice::from_ref(&belt));

    // The same recipe with a different body weight builds a new generation.
    let mut recipe: serde_json::Value = serde_json::from_str(&walk_json()).unwrap();
    recipe["body"]["weight"] = serde_json::json!(0.6);
    app.world_mut()
        .entity_mut(root)
        .insert(request(&recipe.to_string()));
    wait_for_generation(&mut app, root, 2);
    settle(&mut app);
    expect_parts(&mut app, root, true, std::slice::from_ref(&belt));

    app.world_mut()
        .entity_mut(root)
        .remove::<HumanHiddenParts>();
    settle(&mut app);
    expect_parts(&mut app, root, true, &[]);
}

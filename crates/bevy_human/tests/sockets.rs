//! A game item stays at a joint through animation and rebuilds, and a game entity under a
//! joint survives a rebuild. These checks run with and without the `render` feature.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanPackageRegistry, HumanPlugin, HumanRecipe,
    HumanRequest, HumanSkeleton, HumanSocket, HumanSocketBinding, human_core,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/dressed-walk.human.json"
);
const TOLERANCE: f32 = 1e-4;

fn plugin_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
    app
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
    let mut app = plugin_app();
    app.insert_resource(registry);
    app
}

fn walk_recipe(weight: f64) -> HumanRecipe {
    let mut recipe = HumanRecipe::from_json(&std::fs::read_to_string(WALK).unwrap())
        .unwrap()
        .into_recipe();
    recipe.body.weight = weight;
    recipe
}

/// The same human without a rig and without an animation, so it has no skeleton.
fn rigless(weight: f64) -> HumanRequest {
    let mut recipe = walk_recipe(weight);
    recipe.rig = None;
    recipe.pose.animation = None;
    HumanRequest::from_recipe(recipe)
}

fn walk(weight: f64) -> HumanRequest {
    HumanRequest::from_recipe(walk_recipe(weight))
}

fn generation(app: &App, root: Entity) -> Option<u64> {
    app.world()
        .get::<HumanActive>(root)
        .map(|active| active.generation)
}

/// Update until the root shows `target` and no build is in flight. The loop stops in the
/// update that installs the generation, so the caller sees that very frame.
fn install(app: &mut App, root: Entity, target: u64) {
    install_with(app, root, target, |_| {});
}

/// Like `install`, and `before` runs before each update, so the caller can keep the state
/// of the frame that comes before the installation.
fn install_with(app: &mut App, root: Entity, target: u64, mut before: impl FnMut(&mut App)) {
    let started = Instant::now();
    loop {
        before(app);
        app.update();
        if let Some(HumanBuildState::Failed(error)) = app.world().get::<HumanBuildState>(root) {
            panic!("build failed: {error}");
        }
        if generation(app, root) == Some(target) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let started = Instant::now();
    while app
        .world()
        .get::<HumanDiagnostics>(root)
        .is_none_or(|diagnostics| diagnostics.in_flight != 0)
    {
        app.update();
        assert!(started.elapsed() < Duration::from_secs(120), "build hangs");
        std::thread::sleep(Duration::from_millis(2));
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

fn hand(app: &App, root: Entity, name: &str) -> Entity {
    joint_named(app.world().get::<HumanSkeleton>(root).unwrap(), name)
}

fn global(app: &App, entity: Entity) -> GlobalTransform {
    *app.world().get::<GlobalTransform>(entity).unwrap()
}

fn local(app: &App, entity: Entity) -> Transform {
    *app.world().get::<Transform>(entity).unwrap()
}

fn socket(app: &App, item: Entity) -> HumanSocket {
    app.world().get::<HumanSocket>(item).unwrap().clone()
}

fn same(left: &GlobalTransform, right: &GlobalTransform) -> bool {
    left.to_matrix().abs_diff_eq(right.to_matrix(), TOLERANCE)
}

/// The item is at the joint times the grip, in the world.
fn assert_in_hand(app: &App, item: Entity, joint: Entity, grip: Transform) {
    let expected = global(app, joint) * grip;
    let actual = global(app, item);
    assert!(
        same(&actual, &expected),
        "the item is not in the hand: {actual:?} against {expected:?}"
    );
}

fn grip() -> Transform {
    Transform::from_xyz(0.02, 0.05, -0.03).with_rotation(Quat::from_euler(
        EulerRot::XYZ,
        0.9,
        -0.4,
        0.3,
    ))
}

fn ready_walker(app: &mut App) -> Entity {
    let root = app.world_mut().spawn(walk(0.5)).id();
    install(app, root, 1);
    root
}

fn skeleton_of(names: &[&str], generation: u64, world: &mut World, root: Entity) -> Vec<Entity> {
    let joints: Vec<Entity> = names
        .iter()
        .enumerate()
        .map(|(index, _)| {
            world
                .spawn((ChildOf(root), Transform::from_xyz(index as f32, 0.0, 0.0)))
                .id()
        })
        .collect();
    world.entity_mut(root).insert(HumanSkeleton {
        root,
        generation,
        names: names.iter().map(|name| name.to_string()).collect(),
        joints: joints.clone(),
        inverse_binds: Default::default(),
        canonical_joints: names.len(),
        signature: human_core::ContentDigest([0; 32]),
    });
    joints
}

#[test]
fn a_socket_follows_the_joint_and_rebinds_to_a_new_skeleton() {
    let mut app = plugin_app();
    let root = app
        .world_mut()
        .spawn(Transform::from_xyz(5.0, 0.0, 0.0))
        .id();
    let grip = Transform::from_xyz(0.0, 1.0, 0.0);
    let item = app
        .world_mut()
        .spawn((HumanSocket::right_hand(root, grip), ChildOf(root)))
        .id();
    app.update();
    // The actor has no skeleton yet.
    assert_eq!(socket(&app, item).binding(), HumanSocketBinding::Unbound);
    assert_eq!(socket(&app, item).joint(), None);
    assert_eq!(local(&app, item), Transform::default());

    let first = skeleton_of(&["root", "hand_r"], 1, app.world_mut(), root);
    app.update();
    assert_eq!(socket(&app, item).joint(), Some(first[1]));
    assert_eq!(
        socket(&app, item).binding(),
        HumanSocketBinding::Bound {
            joint: first[1],
            generation: 1
        }
    );
    assert_in_hand(&app, item, first[1], grip);
    assert_eq!(global(&app, item).translation(), Vec3::new(6.0, 1.0, 0.0));

    // A new generation puts the joint at another index of another entity.
    for joint in &first {
        app.world_mut().despawn(*joint);
    }
    let second = skeleton_of(&["hand_l", "root", "hand_r"], 2, app.world_mut(), root);
    app.update();
    assert_eq!(socket(&app, item).joint(), Some(second[2]));
    assert_in_hand(&app, item, second[2], grip);
    assert_eq!(global(&app, item).translation(), Vec3::new(7.0, 1.0, 0.0));

    // Another joint name binds the other hand.
    app.world_mut()
        .get_mut::<HumanSocket>(item)
        .unwrap()
        .joint_name = "hand_l".into();
    app.update();
    assert_eq!(socket(&app, item).joint(), Some(second[0]));

    // A name that the rig lacks leaves the item alive and in place.
    let placed = local(&app, item);
    app.world_mut()
        .get_mut::<HumanSocket>(item)
        .unwrap()
        .joint_name = "tail".into();
    app.update();
    assert_eq!(socket(&app, item).binding(), HumanSocketBinding::Unbound);
    assert_eq!(local(&app, item), placed);

    // A despawned actor leaves the item alive and unbound.
    app.world_mut()
        .get_mut::<HumanSocket>(item)
        .unwrap()
        .joint_name = "hand_r".into();
    app.update();
    assert!(socket(&app, item).joint().is_some());
    app.world_mut().entity_mut(item).remove::<ChildOf>();
    let placed = local(&app, item);
    app.world_mut().despawn(root);
    app.update();
    assert_eq!(socket(&app, item).binding(), HumanSocketBinding::Unbound);
    assert_eq!(local(&app, item), placed);
}

#[test]
fn a_socket_in_a_moved_parent_is_placed_in_the_space_of_the_parent() {
    let mut app = plugin_app();
    let root = app
        .world_mut()
        .spawn(Transform::from_xyz(1.0, 2.0, 3.0).with_rotation(Quat::from_rotation_y(0.8)))
        .id();
    let joints = skeleton_of(&["hand_r"], 1, app.world_mut(), root);
    let holder = app
        .world_mut()
        .spawn(
            Transform::from_xyz(-4.0, 0.5, 2.0)
                .with_rotation(Quat::from_rotation_z(0.6))
                .with_scale(Vec3::splat(2.0)),
        )
        .id();
    let grip = grip();
    let loose = app
        .world_mut()
        .spawn(HumanSocket::right_hand(root, grip))
        .id();
    let held = app
        .world_mut()
        .spawn((HumanSocket::right_hand(root, grip), ChildOf(holder)))
        .id();
    let child = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 1.0), ChildOf(held)))
        .id();
    app.update();
    assert_in_hand(&app, loose, joints[0], grip);
    assert_in_hand(&app, held, joints[0], grip);
    // A child of the item moves with it in the same frame.
    let expected = global(&app, joints[0]) * grip * Transform::from_xyz(0.0, 0.0, 1.0);
    assert!(same(&global(&app, child), &expected));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_item_is_in_the_hand_in_the_same_frame_as_the_walk() {
    let mut app = test_app();
    let root = ready_walker(&mut app);
    app.world_mut()
        .get_mut::<Transform>(root)
        .unwrap()
        .translation = Vec3::new(2.0, 0.0, -1.0);
    app.world_mut().get_mut::<Transform>(root).unwrap().rotation = Quat::from_rotation_y(1.1);
    let hand_r = hand(&app, root, "hand_r");
    let grip = grip();
    let held = app
        .world_mut()
        .spawn((
            HumanSocket::right_hand(root, grip),
            Transform::default(),
            ChildOf(root),
        ))
        .id();
    let loose = app
        .world_mut()
        .spawn((HumanSocket::right_hand(root, grip), Transform::default()))
        .id();
    let holder = app
        .world_mut()
        .spawn(
            Transform::from_xyz(-3.0, 1.0, 4.0).with_rotation(Quat::from_euler(
                EulerRot::YXZ,
                0.7,
                -0.3,
                0.2,
            )),
        )
        .id();
    let nested = app
        .world_mut()
        .spawn((HumanSocket::right_hand(root, grip), ChildOf(holder)))
        .id();

    // The left hand is another joint of the same rig.
    let hand_l = hand(&app, root, "hand_l");
    let left = app
        .world_mut()
        .spawn((HumanSocket::left_hand(root, grip), ChildOf(root)))
        .id();
    let mut hand_moved = false;
    let mut last = global(&app, hand_r).translation();
    for _ in 0..8 {
        app.update();
        for item in [held, loose, nested] {
            assert_in_hand(&app, item, hand_r, grip);
            assert_eq!(socket(&app, item).joint(), Some(hand_r));
        }
        assert_eq!(socket(&app, left).joint(), Some(hand_l));
        assert_in_hand(&app, left, hand_l, grip);
        let now = global(&app, hand_r).translation();
        hand_moved |= now.distance(last) > 1e-4;
        last = now;
    }
    assert!(hand_moved, "the walk does not move the hand");
    assert_ne!(local(&app, held), Transform::default());
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_item_keeps_its_entity_and_its_hand_through_a_rebuild() {
    let mut app = test_app();
    let root = ready_walker(&mut app);
    let old_hand = hand(&app, root, "hand_r");
    let grip = grip();
    let item = app
        .world_mut()
        .spawn((
            HumanSocket::right_hand(root, grip),
            Transform::default(),
            ChildOf(root),
        ))
        .id();
    app.update();
    assert_eq!(socket(&app, item).joint(), Some(old_hand));
    assert_in_hand(&app, item, old_hand, grip);

    app.world_mut().entity_mut(root).insert(walk(0.6));
    install(&mut app, root, 2);
    // The check follows the update that installed the generation, without another update.
    let new_hand = hand(&app, root, "hand_r");
    assert_ne!(new_hand, old_hand);
    assert!(app.world().get_entity(old_hand).is_err());
    assert!(app.world().get_entity(item).is_ok());
    assert_eq!(
        socket(&app, item).binding(),
        HumanSocketBinding::Bound {
            joint: new_hand,
            generation: 2
        }
    );
    assert_in_hand(&app, item, new_hand, grip);
    for _ in 0..3 {
        app.update();
        assert_in_hand(&app, item, new_hand, grip);
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_item_stays_alive_and_unbound_when_the_rig_is_removed() {
    let mut app = test_app();
    let root = ready_walker(&mut app);
    let item = app
        .world_mut()
        .spawn((
            HumanSocket::right_hand(root, grip()),
            Transform::default(),
            ChildOf(root),
        ))
        .id();
    app.update();
    assert!(socket(&app, item).joint().is_some());

    app.world_mut().entity_mut(root).insert(rigless(0.5));
    let mut kept = local(&app, item);
    install_with(&mut app, root, 2, |app| kept = local(app, item));
    assert!(app.world().get::<HumanSkeleton>(root).is_none());
    assert!(app.world().get_entity(item).is_ok());
    assert_eq!(socket(&app, item).binding(), HumanSocketBinding::Unbound);
    assert_eq!(local(&app, item), kept);
    app.update();
    assert_eq!(local(&app, item), kept);

    // The rig comes back and the item returns to the hand.
    app.world_mut().entity_mut(root).insert(walk(0.5));
    install(&mut app, root, 3);
    let hand_r = hand(&app, root, "hand_r");
    assert_eq!(socket(&app, item).joint(), Some(hand_r));
    assert_in_hand(&app, item, hand_r, socket(&app, item).grip);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn a_child_of_a_joint_survives_a_rebuild() {
    let mut app = test_app();
    let root = ready_walker(&mut app);
    let old_hand = hand(&app, root, "hand_r");
    let offset = Transform::from_xyz(0.01, 0.2, -0.05).with_rotation(Quat::from_euler(
        EulerRot::XYZ,
        0.2,
        0.5,
        -0.1,
    ));
    let item = app.world_mut().spawn((offset, ChildOf(old_hand))).id();
    let head = hand(&app, root, "Head");
    let on_head = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 1.0, 0.0), ChildOf(head)))
        .id();
    // A child of a body part has no joint to follow. It goes to the root.
    #[cfg(feature = "render")]
    let (on_part, part_world) = {
        let mut parts = app.world_mut().query::<(Entity, &bevy_human::HumanPart)>();
        let part = parts.iter(app.world()).next().unwrap().0;
        let child = app
            .world_mut()
            .spawn((Transform::from_xyz(0.1, 0.2, 0.3), ChildOf(part)))
            .id();
        (child, Transform::from_xyz(0.1, 0.2, 0.3))
    };
    app.update();

    app.world_mut().entity_mut(root).insert(walk(0.6));
    install(&mut app, root, 2);
    let new_hand = hand(&app, root, "hand_r");
    assert_ne!(new_hand, old_hand);
    assert!(app.world().get_entity(item).is_ok());
    assert_eq!(app.world().get::<ChildOf>(item).unwrap().parent(), new_hand);
    assert_eq!(local(&app, item), offset);
    let new_head = hand(&app, root, "Head");
    assert_eq!(
        app.world().get::<ChildOf>(on_head).unwrap().parent(),
        new_head
    );
    assert_eq!(local(&app, on_head), Transform::from_xyz(0.0, 1.0, 0.0));
    #[cfg(feature = "render")]
    {
        assert_eq!(app.world().get::<ChildOf>(on_part).unwrap().parent(), root);
        assert_eq!(local(&app, on_part), part_world);
    }

    // Without a rig the child goes to the root and keeps its place in the world.
    app.world_mut().entity_mut(root).insert(rigless(0.6));
    let mut world_before = global(&app, item);
    install_with(&mut app, root, 3, |app| world_before = global(app, item));
    assert!(app.world().get_entity(item).is_ok());
    assert_eq!(app.world().get::<ChildOf>(item).unwrap().parent(), root);
    assert!(
        same(&global(&app, item), &world_before),
        "the child moved when its joint went away"
    );
    assert_eq!(app.world().get::<ChildOf>(on_head).unwrap().parent(), root);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_item_outlives_a_despawned_actor() {
    let mut app = test_app();
    let root = ready_walker(&mut app);
    let item = app
        .world_mut()
        .spawn((HumanSocket::right_hand(root, grip()), Transform::default()))
        .id();
    app.update();
    assert!(socket(&app, item).joint().is_some());
    let placed = local(&app, item);

    app.world_mut().despawn(root);
    app.update();
    app.update();
    assert!(app.world().get_entity(item).is_ok());
    assert_eq!(socket(&app, item).binding(), HumanSocketBinding::Unbound);
    assert_eq!(local(&app, item), placed);
}

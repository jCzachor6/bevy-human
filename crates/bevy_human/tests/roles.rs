//! Joint roles and fitted dimensions. The role sockets and the dimensions work with and without
//! the `render` feature. The real-package checks use the hm08, wardrobe and UAL packages with
//! GPU skinning, so a render build does no CPU skinning per frame.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanDimensions, HumanDimensionsOverride,
    HumanFittedDimensions, HumanInspection, HumanJointRoles, HumanPackageRegistry, HumanPlugin,
    HumanRecipe, HumanRequest, HumanSkeleton, HumanSocket, HumanSocketBinding, HumanSocketMissing,
    JointRole,
    human_core::{self, deform::EyeSource, geometry::Bounds},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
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
        root.join("human.wardrobe/generated-hm08-v2/manifest.human.pack.json"),
        root.join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
    ])
    .unwrap();
    let mut app = plugin_app();
    app.insert_resource(registry);
    app
}

const CLOTHES: [&str; 5] = ["tunic", "trousers", "shoes", "belt", "buckle"];

/// The walking recipe with GPU skinning, the given body, and the wardrobe clothes and hair
/// of `dressed-walk` when `clothed`.
fn request(height: f64, weight: f64, clothed: bool) -> HumanRequest {
    let mut recipe: serde_json::Value = serde_json::from_str(WALK).unwrap();
    assert_eq!(recipe["rig"]["skinning"], "cpu_full");
    recipe["rig"]["skinning"] = serde_json::json!("gpu4");
    recipe["body"] = serde_json::json!({ "height": height, "weight": weight });
    if clothed {
        recipe["packages"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "human.wardrobe",
                "revision": "generated-hm08-v2",
            }));
        let mut attachments: Vec<_> = CLOTHES
            .iter()
            .map(|name| {
                serde_json::json!({
                    "slot": "clothes",
                    "asset": format!("human.wardrobe/clothes/{name}"),
                })
            })
            .collect();
        attachments.push(serde_json::json!({
            "slot": "hair",
            "asset": "human.wardrobe/hair/short",
        }));
        recipe["attachments"] = attachments.into();
    }
    HumanRequest::from_recipe(
        HumanRecipe::from_json(&recipe.to_string())
            .unwrap()
            .into_recipe(),
    )
}

fn generation(app: &App, root: Entity) -> Option<u64> {
    app.world()
        .get::<HumanActive>(root)
        .map(|active| active.generation)
}

/// Update until every root shows its target generation and no build is in flight.
fn install(app: &mut App, roots: &[(Entity, u64)]) {
    let started = Instant::now();
    loop {
        app.update();
        for (root, _) in roots {
            if let Some(HumanBuildState::Failed(error)) = app.world().get::<HumanBuildState>(*root)
            {
                panic!("build failed: {error}");
            }
        }
        let ready = roots.iter().all(|(root, target)| {
            generation(app, *root) == Some(*target)
                && app
                    .world()
                    .get::<HumanDiagnostics>(*root)
                    .is_some_and(|diagnostics| diagnostics.in_flight == 0)
        });
        if ready {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn global(app: &App, entity: Entity) -> GlobalTransform {
    *app.world().get::<GlobalTransform>(entity).unwrap()
}

fn dimensions(app: &App, root: Entity) -> HumanDimensions {
    *app.world().get::<HumanDimensions>(root).unwrap()
}

fn fitted(app: &App, root: Entity) -> human_core::deform::BodyDimensions {
    app.world().get::<HumanFittedDimensions>(root).unwrap().0
}

fn capsule(dimensions: &HumanDimensions) -> human_core::deform::BodyCapsule {
    dimensions.capsule.expect("the rig has shoulders")
}

fn assert_in_hand(app: &App, item: Entity, hand: Entity, grip: Transform) {
    let expected = global(app, hand) * grip;
    let actual = global(app, item);
    assert!(
        actual
            .to_matrix()
            .abs_diff_eq(expected.to_matrix(), TOLERANCE),
        "the item is not in the hand: {actual:?} against {expected:?}"
    );
}

#[test]
fn a_role_that_the_rig_lacks_is_told_apart_from_a_missing_skeleton() {
    let mut app = plugin_app();
    let root = app.world_mut().spawn(Transform::default()).id();
    let grip = Transform::from_xyz(0.0, 0.1, 0.0);
    let by_role = app
        .world_mut()
        .spawn(HumanSocket::at_role(root, JointRole::Head, grip))
        .id();
    let by_name = app
        .world_mut()
        .spawn(HumanSocket::new(root, "tail", grip))
        .id();
    app.update();
    let status = |app: &App, item: Entity| {
        let socket = app.world().get::<HumanSocket>(item).unwrap();
        (socket.binding(), socket.missing())
    };
    // No skeleton yet.
    for item in [by_role, by_name] {
        assert_eq!(
            status(&app, item),
            (
                HumanSocketBinding::Unbound,
                Some(HumanSocketMissing::Skeleton)
            )
        );
    }
    // A skeleton of a rig that has no head joint: the role has no joint, and so has the name.
    let names = ["root", "hand_r"];
    let joints: Vec<Entity> = names
        .iter()
        .map(|_| {
            app.world_mut()
                .spawn((ChildOf(root), Transform::default()))
                .id()
        })
        .collect();
    app.world_mut().entity_mut(root).insert(HumanSkeleton {
        root,
        generation: 1,
        names: names.iter().map(|name| name.to_string()).collect(),
        joints: joints.clone(),
        inverse_binds: Default::default(),
        canonical_joints: names.len(),
        signature: human_core::ContentDigest([0; 32]),
    });
    let right = app
        .world_mut()
        .spawn(HumanSocket::right_hand(root, grip))
        .id();
    let left = app
        .world_mut()
        .spawn(HumanSocket::left_hand(root, grip))
        .id();
    app.update();
    assert_eq!(
        status(&app, by_role),
        (
            HumanSocketBinding::Unbound,
            Some(HumanSocketMissing::Role(JointRole::Head))
        )
    );
    assert_eq!(
        status(&app, by_name),
        (HumanSocketBinding::Unbound, Some(HumanSocketMissing::Joint))
    );
    assert_eq!(
        status(&app, left).1,
        Some(HumanSocketMissing::Role(JointRole::LeftHand))
    );
    // The role that the rig has is bound, and nothing is missing.
    assert_eq!(status(&app, right).1, None);
    assert_eq!(
        app.world().get::<HumanSocket>(right).unwrap().joint(),
        Some(joints[1])
    );
    // The items stay alive.
    for item in [by_role, by_name, left, right] {
        assert!(app.world().get_entity(item).is_ok());
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn the_same_hand_item_works_on_a_tall_and_a_short_body() {
    let mut app = test_app();
    let place = |x: f32| Transform::from_xyz(x, 0.0, 2.0).with_rotation(Quat::from_rotation_y(x));
    let tall = app
        .world_mut()
        .spawn((request(0.8, 0.5, false), place(1.0)))
        .id();
    let short = app
        .world_mut()
        .spawn((request(0.2, 0.5, false), place(-1.0)))
        .id();
    install(&mut app, &[(tall, 1), (short, 1)]);

    // One grip and one constructor for both bodies.
    let grip = Transform::from_xyz(0.02, 0.05, -0.03).with_rotation(Quat::from_euler(
        EulerRot::XYZ,
        0.9,
        -0.4,
        0.3,
    ));
    let items: Vec<(Entity, Entity)> = [tall, short]
        .into_iter()
        .map(|root| {
            (
                root,
                app.world_mut()
                    .spawn(HumanSocket::right_hand(root, grip))
                    .id(),
            )
        })
        .collect();
    app.update();
    let mut hand_heights = Vec::new();
    for (root, item) in items {
        let roles = app.world().get::<HumanJointRoles>(root).unwrap();
        assert_eq!(roles.missing().count(), 0);
        assert_eq!(roles.map().id, "ual1");
        let hand = roles.get(JointRole::RightHand).unwrap();
        let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
        let index = skeleton.joints.iter().position(|joint| *joint == hand);
        assert_eq!(
            index.map(|index| skeleton.names[index].as_str()),
            Some("hand_r")
        );
        assert_eq!(
            roles.get(JointRole::Chest),
            Some(skeleton.joints[skeleton.names.iter().position(|n| n == "spine_03").unwrap()])
        );
        let socket = app.world().get::<HumanSocket>(item).unwrap();
        assert_eq!(socket.joint(), Some(hand));
        assert_eq!(socket.missing(), None);
        assert_in_hand(&app, item, hand, grip);
        hand_heights.push(global(&app, hand).translation().y);
    }
    // The hands are at different places, and the item went to each.
    assert!(
        hand_heights[0] > hand_heights[1] + 0.05,
        "the hands are at {hand_heights:?}"
    );

    // The fitted dimensions follow the body.
    let (tall_size, short_size) = (dimensions(&app, tall), dimensions(&app, short));
    println!("tall {tall_size:?}\nshort {short_size:?}");
    assert!(tall_size.eye_height > short_size.eye_height + 0.1);
    assert!(tall_size.height() > short_size.height() + 0.1);
    assert!(capsule(&tall_size).height > capsule(&short_size).height + 0.1);
    assert!(capsule(&tall_size).radius > 0.1 && capsule(&short_size).radius > 0.1);
    for size in [tall_size, short_size] {
        // The eyes are the fitted eye anchors, below the top of the head and above the chest.
        assert_eq!(size.eye_source, Some(EyeSource::Anchors));
        assert!(size.eye_height < size.height() && size.eye_height > 0.8 * size.height());
        // The recipe stands the human on its feet, and the capsule stands on them.
        let active = app.world().get::<HumanActive>(tall).unwrap();
        assert!(active.visible_min_y.abs() < 1e-4);
        assert!(size.foot.y.abs() < 1e-4);
        let capsule = capsule(&size);
        assert!((capsule.center.y - capsule.height * 0.5 - size.foot.y).abs() < 1e-5);
    }
    // The eye joints of the fitted rig agree with the eye anchors to a centimetre or two.
    for root in [tall, short] {
        let generated = &app.world().get::<HumanInspection>(root).unwrap().generated;
        let rig = generated.rig.as_ref().unwrap();
        let [left, right] = rig
            .roles()
            .eyes
            .unwrap()
            .map(|name| rig.rest_point(name).unwrap());
        let joint_height = (left.y + right.y) * 0.5 - dimensions(&app, root).foot.y;
        let anchor_height = dimensions(&app, root).eye_height;
        assert!(
            (joint_height - anchor_height).abs() < 0.03,
            "joints {joint_height}, anchors {anchor_height}"
        );
    }
    // The effective values are the fitted ones when the host overrides nothing.
    assert_eq!(fitted(&app, tall).eye_height, tall_size.eye_height);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn clothes_leave_the_dimensions_unchanged() {
    let mut app = test_app();
    let bare = app.world_mut().spawn(request(0.6, 0.5, false)).id();
    let dressed = app.world_mut().spawn(request(0.6, 0.5, true)).id();
    install(&mut app, &[(bare, 1), (dressed, 1)]);
    // The clothes are really there: the box of the whole human changes with them.
    let (bare_active, dressed_active) = (
        app.world().get::<HumanActive>(bare).unwrap(),
        app.world().get::<HumanActive>(dressed).unwrap(),
    );
    assert!(dressed_active.triangles > bare_active.triangles);
    assert_ne!(bare_active.rest_bounds, dressed_active.rest_bounds);
    // The dimensions are the same, bit for bit.
    assert_eq!(dimensions(&app, bare), dimensions(&app, dressed));
    assert_eq!(fitted(&app, bare), fitted(&app, dressed));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_override_survives_a_rebuild_and_the_other_values_follow_the_body() {
    let mut app = test_app();
    let overrides = HumanDimensionsOverride {
        eye_height: Some(1.11),
        capsule_radius: Some(0.45),
        ..default()
    };
    let root = app
        .world_mut()
        .spawn((request(0.5, 0.1, false), overrides))
        .id();
    install(&mut app, &[(root, 1)]);
    let first_fitted = fitted(&app, root);
    let first = dimensions(&app, root);
    assert_eq!(first.eye_height, 1.11);
    assert_eq!(first.eye_source, None);
    assert_eq!(capsule(&first).radius, 0.45);
    // The rest follows the fitted body.
    assert_eq!(first.bounds, first_fitted.bounds);
    assert_eq!(capsule(&first).height, first_fitted.capsule.unwrap().height);
    assert_ne!(first.eye_height, first_fitted.eye_height);

    // A rebuild with another weight.
    app.world_mut()
        .entity_mut(root)
        .insert(request(0.5, 0.9, false));
    install(&mut app, &[(root, 2)]);
    let second_fitted = fitted(&app, root);
    let second = dimensions(&app, root);
    assert_ne!(
        second_fitted.bounds, first_fitted.bounds,
        "the weight changes the body"
    );
    assert_eq!(second.eye_height, 1.11);
    assert_eq!(capsule(&second).radius, 0.45);
    assert_eq!(second.bounds, second_fitted.bounds);
    assert_ne!(second.bounds, first.bounds);
    assert_eq!(
        capsule(&second).height,
        second_fitted.capsule.unwrap().height
    );
    assert_eq!(
        app.world().get::<HumanDimensionsOverride>(root),
        Some(&overrides)
    );

    // A change of the override takes effect without a rebuild.
    let box_override = Bounds {
        min: Vec3::splat(-1.0),
        max: Vec3::splat(1.0),
    };
    app.world_mut()
        .get_mut::<HumanDimensionsOverride>(root)
        .unwrap()
        .bounds = Some(box_override);
    app.update();
    assert_eq!(dimensions(&app, root).bounds, box_override);
    assert_eq!(generation(&app, root), Some(2));
    // Removing the override gives the fitted values back.
    app.world_mut()
        .entity_mut(root)
        .remove::<HumanDimensionsOverride>();
    app.update();
    let back = dimensions(&app, root);
    assert_eq!(back.eye_height, second_fitted.eye_height);
    assert_eq!(back.eye_source, Some(second_fitted.eye_source));
    assert_eq!(back.bounds, second_fitted.bounds);
    assert_eq!(back.capsule, second_fitted.capsule);
}

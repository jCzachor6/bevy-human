//! The soft parts of dressed bodies in the clips of a game, without a renderer. The checks use the
//! real packages.
#![cfg(feature = "render")]
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanBuildState, HumanJelly, HumanPackageRegistry, HumanPlugin, HumanRecipe, HumanRequest,
    HumanResourceLimits, HumanSkeleton,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

const PACKAGES: [(&str, &str); 4] = [
    ("human.core", "hm08-v1"),
    ("human.wardrobe", "generated-hm08-v3"),
    ("human.motion", "people-v1"),
    ("ual.core", "desktop-ual1-v3"),
];

fn app(rate: f64) -> App {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let manifest = |(id, revision)| root.join(format!("{id}/{revision}/manifest.human.pack.json"));
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(HumanPackageRegistry::from_manifests(PACKAGES.map(manifest)).unwrap())
    // Four humans with a skin of their own each.
    .insert_resource(HumanResourceLimits {
        image_bytes: 1 << 30,
        ..default()
    })
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1.0 / rate,
    )));
    app
}

/// Dressed humans with bodies of `assets/humans/bodies` that play a clip each.
fn spawn<const N: usize>(app: &mut App, cast: [(&str, &str); N]) -> [Entity; N] {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/humans");
    let read = |file: String| -> Value {
        serde_json::from_str(&std::fs::read_to_string(format!("{folder}/{file}")).unwrap()).unwrap()
    };
    let roots = cast.map(|(body, clip)| {
        let mut recipe = read("dressed-walk.human.json".into());
        let form = read(format!("bodies/{body}.json"));
        recipe["body"] = form["body"].clone();
        recipe["modifiers"] = form["modifiers"].clone();
        recipe["pose"]["animation"]["asset"] =
            json!(format!("ual.core/animations/in_place/{clip}"));
        let recipe = HumanRecipe::from_json(&recipe.to_string()).unwrap();
        assert!(recipe.recipe().body.age >= 0.5);
        let request = HumanRequest::from_recipe(recipe.into_recipe());
        app.world_mut().spawn(request).id()
    });
    let started = Instant::now();
    let ready = |app: &App| {
        roots.iter().all(|root| match app.world().get(*root) {
            Some(HumanBuildState::Failed(error)) => panic!("{error}"),
            state => matches!(state, Some(HumanBuildState::Ready)),
        })
    };
    while !ready(app) {
        app.update();
        assert!(started.elapsed() < Duration::from_secs(240), "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    roots
}

/// How far each soft part is from its place on the joint above it, in millimeters.
fn ways(app: &App, root: Entity) -> BTreeMap<String, Vec3> {
    let world = app.world();
    let skeleton = world.get::<HumanSkeleton>(root).unwrap();
    let joints = skeleton.names.iter().zip(&skeleton.joints);
    let soft = joints.filter_map(|(name, &joint)| Some((name.strip_prefix("soft_")?, joint)));
    soft.map(|(name, joint)| {
        let above = world.get::<ChildOf>(joint).unwrap().parent();
        let above = world.get::<GlobalTransform>(above).unwrap();
        let place = world.get::<Transform>(joint).unwrap().translation;
        let own = world.get::<GlobalTransform>(joint).unwrap().translation();
        (name.into(), (own - above.transform_point(place)) * 1000.0)
    })
    .collect()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported packages"]
fn soft_parts_follow_the_clips_and_a_lean_body_hardly_shows_it() {
    let mut app = app(60.0);
    let roots = spawn(
        &mut app,
        [
            ("heavy-man", "Walk_Loop"),
            ("heavy-man", "Jog_Fwd_Loop"),
            ("curvy-woman", "Walk_Loop"),
            ("lean-man", "Jog_Fwd_Loop"),
        ],
    );
    let mut all = vec![BTreeMap::<String, Vec<Vec3>>::new(); roots.len()];
    for frame in 0..240 {
        app.update();
        if frame >= 60 {
            for (root, all) in roots.iter().zip(&mut all) {
                for (name, way) in ways(&app, *root) {
                    all.entry(name).or_default().push(way);
                }
            }
        }
    }
    // Half of the way from one end of a swing to the other.
    let swings = all.iter().map(|parts| {
        let swing = |ways: &Vec<Vec3>| {
            let low = ways.iter().copied().fold(Vec3::MAX, Vec3::min);
            let high = ways.iter().copied().fold(Vec3::MIN, Vec3::max);
            0.5 * (high - low).length()
        };
        let parts = parts.iter().map(|(name, ways)| (name.clone(), swing(ways)));
        parts.collect::<BTreeMap<_, _>>()
    });
    let swings = swings.collect::<Vec<_>>();
    println!("{swings:.1?}");
    let [heavy, run, curvy, lean] = &swings[..] else {
        panic!("one table for each actor");
    };
    assert_eq!(heavy.len(), 12);
    assert!((3.0..9.0).contains(&heavy["belly"]), "{heavy:?}");
    assert!((10.0..20.0).contains(&run["belly"]), "{run:?}");
    assert!((1.0..5.0).contains(&curvy["chest_l"]), "{curvy:?}");
    assert!(heavy.values().all(|way| *way > 0.5), "{heavy:?}");
    assert!(lean.values().all(|way| *way < 0.7), "{lean:?}");

    // A teleport throws no part about. A throw would push the belly and the chest to their limits, and
    // one frame of a walk moves them by two millimeters.
    let root = roots[0];
    let before = ways(&app, root);
    *app.world_mut().get_mut::<Transform>(root).unwrap() =
        Transform::from_xyz(30.0, 0.0, -8.0).with_rotation(Quat::from_rotation_y(2.5));
    app.update();
    let after = ways(&app, root);
    for name in ["belly", "chest_l", "chest_r"] {
        let change = after[name].length() - before[name].length();
        assert!(
            change.abs() < 3.0,
            "{name}: {} {}",
            before[name],
            after[name]
        );
    }
    // Without the marker each part is back at its place.
    app.world_mut().entity_mut(root).remove::<HumanJelly>();
    app.update();
    assert!(ways(&app, root).values().all(|way| way.length() < 1e-2));
}

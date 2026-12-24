//! Real-package plugin checks for independent playback, root motion, and face layers.
#![cfg(feature = "render")]
use bevy::{asset::AssetPlugin, prelude::*};
use bevy_human::{
    HumanActive, HumanAnimation, HumanBuildState, HumanDiagnostics, HumanFacialPose,
    HumanInspection, HumanOwned, HumanPackageRegistry, HumanPart, HumanPlugin, HumanRecipe,
    HumanRequest, HumanRootMotion, HumanSkeleton,
};
use human_core::{
    recipe::RootMotion,
    rig::{LocalTransform, UAL1_JOINT_COUNT},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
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
    .insert_resource(registry);
    app
}

fn spawn_recipe(app: &mut App, recipe: &str, translation: Vec3) -> Entity {
    app.world_mut()
        .spawn((
            HumanRequest::from_recipe(HumanRecipe::from_json(recipe).unwrap().into_recipe()),
            Transform::from_translation(translation),
        ))
        .id()
}

fn tailored(base: &str, animation: &str, face: Option<Value>, body: Option<Value>) -> String {
    let mut value: Value = serde_json::from_str(base).unwrap();
    if !value["pose"].is_object() {
        value["pose"] = json!({});
    }
    value["pose"]["animation"]["asset"] = json!(animation);
    value["pose"]["animation"]["time_seconds"] = json!(0.0);
    value["pose"]["animation"]["root_motion"] = json!("in_place");
    if let Some(body) = body {
        value["body"] = body;
    }
    if let Some(face) = face {
        value["pose"]["face_units"] = face;
    }
    serde_json::to_string(&value).unwrap()
}

fn joint_transform(app: &mut App, skeleton: &HumanSkeleton, index: usize) -> Transform {
    let entity = skeleton.joints[index];
    *app.world().get::<Transform>(entity).unwrap()
}

fn joint_locals(app: &mut App, skeleton: &HumanSkeleton) -> Vec<LocalTransform> {
    skeleton
        .joints
        .iter()
        .map(|entity| {
            let transform = app.world().get::<Transform>(*entity).unwrap();
            LocalTransform {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
            }
        })
        .collect()
}

fn same_rotation(a: Quat, b: Quat) -> bool {
    a.to_array()
        .iter()
        .zip(b.to_array())
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

fn rotation_changed(a: Quat, b: Quat) -> bool {
    a.to_array()
        .iter()
        .zip(b.to_array())
        .any(|(a, b)| (a - b).abs() > 1e-5)
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn playback_advances_seeks_and_applies_all_root_motion_policies() {
    let mut app = test_app();
    let base = include_str!("../../../assets/humans/ual-walk.human.json");
    let recipe = tailored(
        base,
        "ual.core/animations/root_motion/Walk_Loop",
        None,
        None,
    );
    let root = spawn_recipe(&mut app, &recipe, Vec3::ZERO);
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_paused(true);
        animation.seek(0.0);
    }
    app.update();
    let start = joint_transform(&mut app, &skeleton, 1);
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        let time = animation.clip.duration * 0.5;
        animation.seek(time);
    }
    app.update();
    let middle = joint_transform(&mut app, &skeleton, 1);
    assert!(
        middle.translation.distance(start.translation) > 1e-4,
        "paused seek did not apply a different sample"
    );
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.seek(0.0);
    }
    app.update();
    let reset = joint_transform(&mut app, &skeleton, 1);
    assert!(reset.translation.distance(start.translation) < 1e-5);

    // Extract keeps the rig root at its baseline and emits the trajectory.
    let root_entity = skeleton.joints[0];
    let baseline = *app.world().get::<Transform>(root_entity).unwrap();
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_root_motion(RootMotion::Extract);
        animation.playback.time = animation.clip.duration * 0.7;
    }
    app.update();
    let extract_root = *app.world().get::<Transform>(root_entity).unwrap();
    let extract_delta = app.world().get::<HumanRootMotion>(root).unwrap().delta;
    assert!(extract_delta.translation.length() > 1e-4);
    assert!(extract_root.translation.distance(baseline.translation) < 1e-5);

    // Preserve moves the rig root instead of emitting a host delta.
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_root_motion(RootMotion::Preserve);
        animation.playback.time = animation.clip.duration * 0.7;
    }
    app.update();
    let preserve_root = *app.world().get::<Transform>(root_entity).unwrap();
    let preserve_delta = app.world().get::<HumanRootMotion>(root).unwrap().delta;
    assert!(preserve_root.translation.distance(baseline.translation) > 1e-4);
    assert!(preserve_delta.translation.length() < 1e-6);

    // In-place suppresses horizontal motion but keeps vertical motion.
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.playback.time = 0.0;
        animation.set_root_motion(RootMotion::InPlace);
        animation.playback.time = animation.clip.duration * 0.7;
    }
    app.update();
    let in_place_root = *app.world().get::<Transform>(root_entity).unwrap();
    assert!((in_place_root.translation.x - baseline.translation.x).abs() < 1e-5);
    assert!((in_place_root.translation.z - baseline.translation.z).abs() < 1e-5);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn a_start_time_or_seek_after_the_clip_end_stays_in_the_clip_without_a_root_jump() {
    let mut app = test_app();
    let base = include_str!("../../../assets/humans/ual-walk.human.json");
    let mut value: Value = serde_json::from_str(&tailored(
        base,
        "ual.core/animations/root_motion/Walk_Loop",
        None,
        None,
    ))
    .unwrap();
    // The contract accepts this time. It is about one million cycles of the clip.
    value["pose"]["animation"]["time_seconds"] = json!(1.0e6);
    value["pose"]["animation"]["loop"] = json!(true);
    value["pose"]["animation"]["root_motion"] = json!("extract");
    let root = spawn_recipe(
        &mut app,
        &serde_json::to_string(&value).unwrap(),
        Vec3::ZERO,
    );
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let (time, duration) = {
        let animation = app.world().get::<HumanAnimation>(root).unwrap();
        (animation.playback.time, animation.clip.duration)
    };
    assert!((0.0..duration).contains(&time), "start time {time}");
    // Only the frames since the build can move the root. A cycle jump is far larger.
    let delta = app.world().get::<HumanRootMotion>(root).unwrap().delta;
    assert!(
        delta.translation.length() < 5.0,
        "start time emitted a root jump: {delta:?}"
    );
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_paused(true);
        animation.seek(duration * 2.5);
    }
    app.update();
    let animation = app.world().get::<HumanAnimation>(root).unwrap();
    assert!((animation.playback.time - duration * 0.5).abs() < 1e-4);
    let delta = app.world().get::<HumanRootMotion>(root).unwrap().delta;
    assert!(
        delta.translation.length() < 1e-5,
        "seek emitted a root jump: {delta:?}"
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn two_humans_keep_independent_clips_times_and_proportions() {
    let mut app = test_app();
    let base = include_str!("../../../assets/humans/ual-walk.human.json");
    let walk = tailored(base, "ual.core/animations/in_place/Walk_Loop", None, None);
    let sprint = tailored(
        base,
        "ual.core/animations/in_place/Sprint_Loop",
        None,
        Some(json!({"height": 0.8, "proportions": 0.7, "weight": 0.3})),
    );
    let first = spawn_recipe(&mut app, &walk, Vec3::new(-1.0, 0.0, 0.0));
    let second = spawn_recipe(&mut app, &sprint, Vec3::new(1.0, 0.0, 0.0));
    pump(&mut app, first);
    pump(&mut app, second);
    let first_skeleton = app.world().get::<HumanSkeleton>(first).unwrap().clone();
    let second_skeleton = app.world().get::<HumanSkeleton>(second).unwrap().clone();
    assert_eq!(first_skeleton.canonical_joints, UAL1_JOINT_COUNT);
    assert_eq!(second_skeleton.canonical_joints, UAL1_JOINT_COUNT);
    let first_rest = joint_transform(&mut app, &first_skeleton, 56).translation;
    let second_rest = joint_transform(&mut app, &second_skeleton, 56).translation;
    assert!(
        first_rest.distance(second_rest) > 0.01,
        "two humans do not have independent proportional rigs"
    );
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(first).unwrap();
        animation.set_paused(true);
        let time = animation.clip.duration * 0.2;
        animation.seek(time);
    }
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(second).unwrap();
        animation.set_paused(true);
        let time = animation.clip.duration * 0.8;
        animation.seek(time);
    }
    app.update();
    let first_pose = joint_locals(&mut app, &first_skeleton);
    let second_pose = joint_locals(&mut app, &second_skeleton);
    assert_ne!(
        first_pose[10].rotation, second_pose[10].rotation,
        "independent clips sampled the same pose"
    );
    assert!(first_pose.iter().all(|local| local.is_valid()));
    assert!(second_pose.iter().all(|local| local.is_valid()));
    let first_time = app
        .world()
        .get::<HumanAnimation>(first)
        .unwrap()
        .playback
        .time;
    let second_time = app
        .world()
        .get::<HumanAnimation>(second)
        .unwrap()
        .playback
        .time;
    assert!((first_time - second_time).abs() > 0.01);
    let jaw = first_skeleton
        .names
        .iter()
        .position(|name| name == "jaw")
        .unwrap();
    let first_jaw = joint_transform(&mut app, &first_skeleton, jaw).rotation;
    let second_jaw = joint_transform(&mut app, &second_skeleton, jaw).rotation;
    assert!(
        rotation_changed(first_jaw, second_jaw),
        "two humans did not keep independent face values"
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn facial_layer_changes_only_supplementary_bones_during_animation() {
    let mut app = test_app();
    let base = include_str!("../../../assets/humans/ual-walk.human.json");
    let recipe = tailored(
        base,
        "ual.core/animations/in_place/Walk_Loop",
        Some(json!({"JawDrop": 0.2})),
        None,
    );
    let root = spawn_recipe(&mut app, &recipe, Vec3::ZERO);
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    assert!(app.world().get::<HumanFacialPose>(root).is_some());
    let jaw = skeleton
        .names
        .iter()
        .position(|name| name == "jaw")
        .expect("jaw joint");
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_paused(true);
        let time = animation.clip.duration * 0.4;
        animation.seek(time);
    }
    app.update();
    let canonical_before = joint_locals(&mut app, &skeleton)[..UAL1_JOINT_COUNT].to_vec();
    let jaw_before = joint_transform(&mut app, &skeleton, jaw).rotation;
    let brow = app
        .world_mut()
        .query::<(&HumanOwned, &HumanPart, &Mesh3d)>()
        .iter(app.world())
        .find(|(owner, part, _)| {
            owner.root == root
                && matches!(
                    part, HumanPart::Attachment(id) if id.as_str() == "human.face/parts/eyebrows"
                )
        })
        .unwrap()
        .2
        .0
        .clone();
    let vertices = |app: &App| {
        let mesh = app.world().resource::<Assets<Mesh>>().get(&brow).unwrap();
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap()
            .to_vec()
    };
    let before = vertices(&app);
    {
        let mut face = app.world_mut().get_mut::<HumanFacialPose>(root).unwrap();
        face.layer.set_values(BTreeMap::from([
            ("JawDrop".to_string(), 0.85),
            ("LeftInnerBrowUp".to_string(), 0.85),
        ]));
    }
    app.update();
    let canonical_after = joint_locals(&mut app, &skeleton)[..UAL1_JOINT_COUNT].to_vec();
    let jaw_after = joint_transform(&mut app, &skeleton, jaw).rotation;
    // At a fixed time in the walk, the face layer moves the roots, the
    // raised clusters, and the individual hairs of the left brow.
    let after = vertices(&app);
    let mesh = app.world().resource::<Assets<Mesh>>().get(&brow).unwrap();
    let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) =
        mesh.attribute(Mesh::ATTRIBUTE_UV_0)
    else {
        panic!("missing brow UVs");
    };
    for band in [0.0..0.375, 0.375..0.875, 0.875..1.0] {
        assert!(
            uvs.iter()
                .enumerate()
                .any(|(i, uv)| { band.contains(&uv[1]) && after[i][1] > before[i][1] + 0.001 }),
            "no brow motion in {band:?}"
        );
    }
    for (index, (before, after)) in canonical_before.iter().zip(&canonical_after).enumerate() {
        assert!(
            same_rotation(before.rotation, after.rotation)
                && before.translation.distance(after.translation) < 1e-6,
            "face layer disturbed canonical joint {index}: {before:?} -> {after:?}"
        );
    }
    assert!(
        rotation_changed(jaw_before, jaw_after),
        "face layer did not move the jaw"
    );
    {
        let mut face = app.world_mut().get_mut::<HumanFacialPose>(root).unwrap();
        face.layer.set_values(BTreeMap::new());
    }
    app.update();
    let jaw_rest = joint_transform(&mut app, &skeleton, jaw).rotation;
    assert!(
        vertices(&app).iter().zip(before).all(|(rest, start)| {
            Vec3::from_array(*rest).distance(Vec3::from_array(start)) < 1e-4
        })
    );
    assert!(rotation_changed(jaw_rest, jaw_after));
    let canonical_rest = joint_locals(&mut app, &skeleton)[..UAL1_JOINT_COUNT].to_vec();
    for (before, after) in canonical_before.iter().zip(&canonical_rest) {
        assert!(same_rotation(before.rotation, after.rotation));
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe, and ual.core"]
fn cpu_full_mesh_deforms_during_animation_and_returns_on_seek() {
    let mut app = test_app();
    let base = include_str!("../../../assets/humans/dressed-rigged.human.json");
    let recipe = tailored(base, "ual.core/animations/in_place/Walk_Loop", None, None);
    let root = spawn_recipe(&mut app, &recipe, Vec3::ZERO);
    pump(&mut app, root);
    assert!(app.world().get::<HumanSkeleton>(root).is_some());
    let body = {
        let mut query = app.world_mut().query::<(Entity, &HumanOwned, &HumanPart)>();
        query
            .iter(app.world())
            .find(|(_, owned, part)| owned.root == root && **part == HumanPart::Body)
            .map(|(entity, _, _)| entity)
            .unwrap()
    };
    let mesh_handle = app.world().get::<Mesh3d>(body).unwrap().0.clone();
    let read = |app: &App| {
        let meshes = app.world().resource::<Assets<Mesh>>();
        let mesh = meshes.get(&mesh_handle).unwrap();
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(values)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing positions");
        };
        values.clone()
    };
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_paused(true);
        animation.seek(0.0);
    }
    app.update();
    let rest = read(&app);
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.playback.time = animation.clip.duration * 0.5;
    }
    app.update();
    let posed = read(&app);
    assert!(
        rest.iter()
            .zip(&posed)
            .any(|(a, b)| Vec3::from_array(*a).distance(Vec3::from_array(*b)) > 1e-4),
        "CPU-full mesh did not deform during playback"
    );
    {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.seek(0.0);
    }
    app.update();
    let reset = read(&app);
    assert!(
        rest.iter()
            .zip(&reset)
            .all(|(a, b)| Vec3::from_array(*a).distance(Vec3::from_array(*b)) < 1e-4),
        "CPU-full mesh did not return to the clip start pose"
    );
    assert!(app.world().get::<HumanActive>(root).is_some());
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe, and ual.core"]
fn rebuild_removes_playback_and_face_layers_from_the_previous_skeleton() {
    let mut app = test_app();
    let root = spawn_recipe(
        &mut app,
        include_str!("../../../assets/humans/ual-face-layer.human.json"),
        Vec3::ZERO,
    );
    pump(&mut app, root);
    assert!(app.world().get::<HumanAnimation>(root).is_some());
    assert!(app.world().get::<HumanFacialPose>(root).is_some());
    let old_joints = app
        .world()
        .get::<HumanSkeleton>(root)
        .unwrap()
        .joints
        .clone();
    app.world_mut()
        .entity_mut(root)
        .insert(HumanRequest::from_recipe(
            HumanRecipe::from_json(include_str!("../../../assets/humans/rigged.human.json"))
                .unwrap()
                .into_recipe(),
        ));
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    assert!(app.world().get::<HumanAnimation>(root).is_none());
    assert!(app.world().get::<HumanFacialPose>(root).is_none());
    assert!(app.world().get::<HumanRootMotion>(root).is_none());
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    // Both recipes use the same fitted UAL skeleton. A pose-only edit
    // resets the supplementary joints and keeps their entity identities.
    assert_eq!(skeleton.joints, old_joints);
    let generated = app
        .world()
        .get::<HumanInspection>(root)
        .unwrap()
        .generated
        .clone();
    let rig = generated.rig.as_ref().unwrap();
    for (actual, rest) in joint_locals(&mut app, &skeleton).iter().zip(&rig.bones) {
        assert!(actual.rotation.dot(rest.rest_local.rotation).abs() > 1.0 - 1e-6);
    }
    app.world_mut()
        .entity_mut(root)
        .insert(HumanRequest::from_recipe(
            HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json"))
                .unwrap()
                .into_recipe(),
        ));
    pump(&mut app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    assert!(app.world().get::<HumanSkeleton>(root).is_none());
    assert!(
        old_joints
            .iter()
            .all(|joint| app.world().get_entity(*joint).is_err())
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn a_host_changes_and_adds_clips_through_the_registry() {
    let mut app = test_app();
    let walking = spawn_recipe(
        &mut app,
        include_str!("../../../assets/humans/ual-walk.human.json"),
        Vec3::ZERO,
    );
    let rigged = spawn_recipe(
        &mut app,
        include_str!("../../../assets/humans/rigged.human.json"),
        Vec3::X,
    );
    pump(&mut app, walking);
    pump(&mut app, rigged);
    let registry = app.world().resource::<HumanPackageRegistry>().clone();
    let walk = "ual.core/animations/in_place/Walk_Loop".parse().unwrap();

    // The recipe clip comes from the same cache as a host request for it.
    let inspection = app.world().get::<HumanInspection>(walking).unwrap().clone();
    let current = app
        .world()
        .get::<HumanAnimation>(walking)
        .unwrap()
        .clip
        .clone();
    let same = registry.adapted_clip(&inspection, &walk).unwrap();
    assert!(std::sync::Arc::ptr_eq(&current, &same));

    // A different clip replaces the first one and moves the joints.
    let skeleton = app.world().get::<HumanSkeleton>(walking).unwrap().clone();
    let before = joint_locals(&mut app, &skeleton);
    let idle = registry
        .adapted_clip(
            &inspection,
            &"ual.core/animations/in_place/Idle_Loop".parse().unwrap(),
        )
        .unwrap();
    assert!(!std::sync::Arc::ptr_eq(&current, &idle));
    app.world_mut()
        .get_mut::<HumanAnimation>(walking)
        .unwrap()
        .set_clip(idle.clone());
    app.update();
    let after = joint_locals(&mut app, &skeleton);
    assert!(
        before
            .iter()
            .zip(&after)
            .any(|(a, b)| rotation_changed(a.rotation, b.rotation))
    );

    // A rigged human without a recipe clip receives playback from the host.
    assert!(app.world().get::<HumanAnimation>(rigged).is_none());
    let inspection = app.world().get::<HumanInspection>(rigged).unwrap().clone();
    let skeleton = app.world().get::<HumanSkeleton>(rigged).unwrap().clone();
    let clip = registry.adapted_clip(&inspection, &walk).unwrap();
    let before = joint_locals(&mut app, &skeleton);
    let animation = HumanAnimation::for_human(&skeleton, &inspection, clip).unwrap();
    app.world_mut()
        .entity_mut(rigged)
        .insert((animation, HumanRootMotion::default()));
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(20));
        app.update();
    }
    let after = joint_locals(&mut app, &skeleton);
    assert!(
        before
            .iter()
            .zip(&after)
            .any(|(a, b)| rotation_changed(a.rotation, b.rotation))
    );

    // An unknown clip and a human without a rig give errors.
    assert!(
        registry
            .adapted_clip(
                &inspection,
                &"ual.core/animations/in_place/None".parse().unwrap()
            )
            .is_err()
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn face_motion_releases_authored_eyes_and_obeys_playback_ownership() {
    use bevy_human::{HumanFaceMotion, HumanHostPose, HumanLodLevel, HumanLodState};
    let mut app = test_app();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        Duration::from_millis(32),
    ));
    let recipe = tailored(
        include_str!("../../../assets/humans/ual-walk.human.json"),
        "ual.core/animations/in_place/Walk_Loop",
        Some(json!({"JawDrop":0.18,"LeftEyeturn":-0.18})),
        None,
    );
    let root = spawn_recipe(&mut app, &recipe, Vec3::ZERO);
    pump(&mut app, root);
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    let joint = |name| skeleton.joints[skeleton.names.iter().position(|v| v == name).unwrap()];
    let eye = joint("eye.L");
    let jaw = joint("jaw");
    let rotation = |app: &App, joint| app.world().get::<Transform>(joint).unwrap().rotation;
    let base = rotation(&app, eye);
    let mouth = rotation(&app, jaw);
    let authored = app
        .world()
        .get::<HumanFacialPose>(root)
        .unwrap()
        .layer
        .values
        .clone();
    app.world_mut().entity_mut(root).insert((
        InheritedVisibility::VISIBLE,
        HumanFaceMotion {
            target: Some(Vec3::new(0.5, 1.5, 2.0)),
            seed: Some(7),
            ..default()
        },
    ));
    app.update();
    let turned = rotation(&app, eye);
    assert!(rotation_changed(turned, base));
    assert!(same_rotation(mouth, rotation(&app, jaw)));
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .set_paused(true);
    app.world_mut()
        .get_mut::<HumanFaceMotion>(root)
        .unwrap()
        .target = Some(Vec3::new(-0.4, 1.4, 1.7));
    app.update();
    assert!(same_rotation(turned, rotation(&app, eye)));
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .seek(0.3);
    app.update();
    assert!(same_rotation(turned, rotation(&app, eye)));
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .set_paused(false);
    app.world_mut().entity_mut(root).insert(HumanHostPose);
    let host = Quat::from_rotation_x(0.14);
    app.world_mut().get_mut::<Transform>(eye).unwrap().rotation = host;
    app.update();
    assert!(same_rotation(host, rotation(&app, eye)));
    app.world_mut().entity_mut(root).remove::<HumanHostPose>();
    app.update();
    assert!(rotation_changed(host, rotation(&app, eye)));
    app.world_mut().entity_mut(root).insert(HumanLodState {
        active: HumanLodLevel::L2,
        ..default()
    });
    app.update();
    assert!(same_rotation(base, rotation(&app, eye)));
    app.world_mut().entity_mut(root).remove::<HumanLodState>();
    app.update();
    assert!(rotation_changed(base, rotation(&app, eye)));
    app.world_mut().entity_mut(root).remove::<HumanFaceMotion>();
    app.update();
    assert!(same_rotation(base, rotation(&app, eye)));
    assert_eq!(
        app.world()
            .get::<HumanFacialPose>(root)
            .unwrap()
            .layer
            .values,
        authored
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn face_motion_binds_a_neutral_rig_on_demand_and_preserves_a_wink() {
    use bevy_human::{HumanFaceMotion, HumanLodLevel, HumanLodState};
    let mut app = test_app();
    let recipe = tailored(
        include_str!("../../../assets/humans/ual-walk.human.json"),
        "ual.core/animations/in_place/Idle_Loop",
        None,
        None,
    );
    let root = spawn_recipe(&mut app, &recipe, Vec3::ZERO);
    pump(&mut app, root);
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    let lid = |name| skeleton.joints[skeleton.names.iter().position(|v| v == name).unwrap()];
    let (left, right) = (lid("orbicularis03.L"), lid("orbicularis03.R"));
    let rotation = |app: &App, joint| app.world().get::<Transform>(joint).unwrap().rotation;
    let open = rotation(&app, right);
    let mut clip = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
    clip.set_paused(true);
    clip.seek(1.19);
    app.world_mut().entity_mut(root).insert((
        InheritedVisibility::VISIBLE,
        HumanLodState {
            active: HumanLodLevel::L3,
            ..default()
        },
        HumanFaceMotion {
            seed: Some(0),
            ..default()
        },
    ));
    app.update();
    assert!(app.world().get::<HumanFacialPose>(root).is_none());
    app.world_mut().entity_mut(root).remove::<HumanLodState>();
    app.update();
    let closed = rotation(&app, right);
    assert!(rotation_changed(closed, open));
    let mut face = app.world_mut().get_mut::<HumanFacialPose>(root).unwrap();
    assert!(face.layer.values.is_empty());
    face.layer.values.insert("LeftUpperLidClosed".into(), 0.94);
    app.update();
    let wink = rotation(&app, left);
    assert!(same_rotation(closed, rotation(&app, right)));
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .seek(0.5);
    app.update();
    assert!(same_rotation(open, rotation(&app, right)));
    assert!(same_rotation(wink, rotation(&app, left)));
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .seek(1.19);
    app.update();
    assert!(same_rotation(closed, rotation(&app, right)));
    app.world_mut().entity_mut(root).remove::<HumanFaceMotion>();
    app.update();
    assert!(same_rotation(open, rotation(&app, right)));
    assert!(same_rotation(wink, rotation(&app, left)));
    // The wide eyes of a surprise blink too, and open wide again.
    let mut face = app.world_mut().get_mut::<HumanFacialPose>(root).unwrap();
    face.layer.values = [("LeftUpperLidClosed".into(), -0.5)].into();
    app.update();
    let wide = rotation(&app, left);
    assert!(rotation_changed(wide, wink));
    app.world_mut().entity_mut(root).insert(HumanFaceMotion {
        seed: Some(0),
        ..default()
    });
    app.update();
    assert!(same_rotation(wink, rotation(&app, left)));
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .seek(0.5);
    app.update();
    assert!(same_rotation(wide, rotation(&app, left)));
}

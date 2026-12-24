//! Real-package S7 coverage: every UAL variant, native poses, expressions, and shapes.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    generate::{capabilities, outfit_assets, pose_data, rig_assets, source_clip},
    package::{load_clip_and_rig, merge_catalogs, packages_for_recipe},
};
use human_core::{
    HumanRecipe, Mat4, Quat, Vec3,
    animation::{ClipPlayback, SourceClip, SourceTrackProperty, adapt_clip, blend_poses},
    build::{GeneratedHuman, ResolvedHuman, generate},
    outline::{Clearances, Outline},
    recipe::RootMotion,
    rig::{
        FittedRig, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS, Ual1Profile,
        skin_position,
    },
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

mod cast;
use cast::CAST;

fn package_root() -> PathBuf {
    PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"))
}

struct Built {
    generated: GeneratedHuman,
    resolved: ResolvedHuman,
    packages: Vec<ValidatedPackage>,
}

fn build_text(text: &str) -> Built {
    let root = package_root();
    let limits = PackageLimits::default();
    let checked = HumanRecipe::from_json(text).unwrap();
    let packages = packages_for_recipe(&root, &checked, &limits).unwrap();
    let catalog = merge_catalogs(&packages).unwrap();
    let model_id = checked.recipe().model.clone();
    let owner = packages
        .iter()
        .find(|package| package.catalog.models.contains_key(&model_id))
        .unwrap();
    let imported = owner.load_model(&model_id).unwrap();
    let targets = owner.load_targets(&model_id).unwrap();
    let assets = body_assets(&imported, &targets).unwrap();
    let outfit = outfit_assets(&packages, &checked, &imported.base).unwrap();
    let rig = rig_assets(&packages, &checked, &imported.base).unwrap();
    let (pose, expression, clip) = pose_data(&packages, &checked, &imported.base).unwrap();
    let mut resolved = ResolvedHuman::with_body(
        checked,
        Arc::new(catalog),
        Arc::new(imported.base.clone()),
        assets,
        &capabilities(),
    )
    .unwrap();
    resolved.outfit = Some(Arc::new(outfit));
    resolved.rig = rig.map(Arc::new);
    resolved.pose = pose.map(Arc::new);
    resolved.expression = expression.map(Arc::new);
    resolved.clip = clip.map(Arc::new);
    let generated = generate(&resolved).unwrap();
    Built {
        generated,
        resolved,
        packages,
    }
}

fn tailored(base: &str, variant: &str, pose: Option<Value>) -> String {
    let mut value: Value = serde_json::from_str(base).unwrap();
    let source: Value = serde_json::from_str(variant).unwrap();
    if let Some(body) = source.get("body") {
        value["body"] = body.clone();
    }
    if let Some(modifiers) = source.get("modifiers") {
        value["modifiers"] = modifiers.clone();
    }
    if !value["packages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|package| package["id"] == "ual.core")
    {
        value["packages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "ual.core", "revision": "desktop-ual1-v3"}));
    }
    value["rig"] = json!({"asset": "ual.core/rigs/ual1", "skinning": "cpu_full"});
    if let Some(pose) = pose {
        value["pose"] = pose;
    } else if let Some(object) = value.as_object_mut() {
        object.remove("pose");
    }
    serde_json::to_string(&value).unwrap()
}

/// A foot of the source and that of the body at one time, relative to the root.
#[derive(Clone, Copy)]
struct Step {
    /// How far the sole looks down: 1 for a flat foot, 0 for one that points to the side.
    down: f32,
    /// `[source, body]`.
    ball: [Vec3; 2],
    ankle: [Vec3; 2],
}

/// Check the pose of a body against the source clip. The result has the feet, for
/// [`assert_feet_follow`].
fn assert_limb_directions(
    profile: &Ual1Profile,
    clip: &SourceClip,
    fitted: &FittedRig,
    local: &[human_core::rig::LocalTransform],
    time: f32,
) -> [Step; 2] {
    let mut rotations = profile
        .source_rest_local
        .iter()
        .map(|local| local.rotation)
        .collect::<Vec<_>>();
    let mut places = profile
        .source_rest_local
        .iter()
        .map(|local| local.translation)
        .collect::<Vec<_>>();
    for track in &clip.tracks {
        if track.property == SourceTrackProperty::Scale {
            continue;
        }
        let last = track.times.len() - 1;
        let lo = track
            .times
            .partition_point(|t| *t <= time)
            .saturating_sub(1);
        let hi = (lo + 1).min(last);
        let factor = if hi == lo {
            0.0
        } else {
            ((time - track.times[lo]) / (track.times[hi] - track.times[lo])).clamp(0.0, 1.0)
        };
        if track.property == SourceTrackProperty::Translation {
            let place = |i| Vec3::from_slice(&track.values[i * 3..i * 3 + 3]);
            places[track.joint] = place(lo).lerp(place(hi), factor);
            continue;
        }
        let rotation = |i| Quat::from_slice(&track.values[i * 4..i * 4 + 4]).normalize();
        rotations[track.joint] = rotation(lo).slerp(rotation(hi), factor).normalize();
    }
    let source_local = rotations.clone();
    for index in 0..UAL1_JOINT_COUNT {
        let (parent, origin) = UAL1_JOINT_PARENTS[index]
            .map(|parent| (rotations[parent as usize], places[parent as usize]))
            .unwrap_or((profile.source_armature_rotation, Vec3::ZERO));
        rotations[index] = (parent * rotations[index]).normalize();
        places[index] = origin + parent * places[index];
    }
    let globals = fitted.globals(local);
    // A collar bone turns like that of the source, and it follows the arm: a quarter of the way
    // that the arm sinks below its rest pose, and an eighth of the way that it rises above it.
    for (outward, [chest, collar, shoulder]) in [(1.0, [4, 7, 8]), (-1.0, [4, 31, 32])] {
        let rotation = |matrix: &Mat4| Quat::from_mat4(matrix).normalize();
        let turn = |joint: usize| {
            rotation(&globals[joint]) * rotation(&fitted.rest_globals[joint]).inverse()
        };
        let body = turn(chest);
        let rest = rotation(&fitted.rest_globals[collar]);
        let source = profile.source_rest_local[collar].rotation.inverse() * source_local[collar];
        let arm =
            |joints: &[Mat4]| (joints[shoulder + 1].w_axis - joints[shoulder].w_axis).truncate();
        let below = |arm: Vec3| arm.angle_between(Vec3::NEG_Y);
        let way = below(body.inverse() * arm(&globals)) - below(arm(&fitted.rest_globals));
        let (share, tolerance) = if way < 0.0 {
            (0.25, 0.02)
        } else {
            (0.12, 0.06)
        };
        let follow = Quat::from_rotation_z(outward * share * way);
        let expected = follow * (rest * source * rest.inverse());
        let actual = body.inverse() * turn(collar);
        assert!(
            actual.angle_between(expected) < tolerance,
            "{} at {time}: {} turns by {actual:?}, expected {expected:?} for an arm {way} rad away",
            clip.id,
            fitted.bones[collar].name,
        );
        // The shoulder stays at the end of its collar bone.
        let place = |joints: &[Mat4], joint: usize| joints[joint].w_axis.truncate();
        let bone = |joints: &[Mat4]| place(joints, shoulder) - place(joints, collar);
        let error = bone(&globals) - turn(collar) * bone(&fitted.rest_globals);
        assert!(error.length() < 1e-4, "{} at {time}: {error}", clip.id);
    }
    // Follow each arm and every finger. A finite, normalized transform can
    // still put a forearm through the chest or twist a wrist backwards.
    for (joint, child) in [
        (8, 9),
        (9, 10),
        (10, 15),
        (11, 12),
        (12, 13),
        (15, 16),
        (16, 17),
        (19, 20),
        (20, 21),
        (23, 24),
        (24, 25),
        (27, 28),
        (28, 29),
        (32, 33),
        (33, 34),
        (34, 39),
        (35, 36),
        (36, 37),
        (39, 40),
        (40, 41),
        (43, 44),
        (44, 45),
        (47, 48),
        (48, 49),
        (51, 52),
        (52, 53),
    ] {
        let source_direction = profile.source_rest_global[child].transform_point3(Vec3::ZERO)
            - profile.source_rest_global[joint].transform_point3(Vec3::ZERO);
        let source_rest = Quat::from_mat4(&profile.source_rest_global[joint]).normalize();
        let expected = (rotations[joint] * source_rest.inverse() * source_direction).normalize();
        let actual = (globals[child].transform_point3(Vec3::ZERO)
            - globals[joint].transform_point3(Vec3::ZERO))
        .normalize();
        assert!(
            actual.dot(expected) > 0.9999,
            "{} at {time}: {} -> {} points in the wrong direction: {actual:?} != {expected:?}",
            clip.id,
            fitted.bones[joint].name,
            fitted.bones[child].name,
        );
    }
    // The torso, the head and the feet turn from the rest pose like those of the source: both
    // rest poses are upright on flat feet.
    for joint in [1, 2, 3, 4, 5, 6, 57, 58, 62, 63] {
        let turn = |now: Quat, rest: &Mat4| now * Quat::from_mat4(rest).normalize().inverse();
        let expected = turn(rotations[joint], &profile.source_rest_global[joint]);
        let actual = turn(
            Quat::from_mat4(&globals[joint]).normalize(),
            &fitted.rest_globals[joint],
        );
        assert!(
            actual.dot(expected).abs() > 0.99999,
            "{} at {time}: {} turns by {actual:?}, the source by {expected:?}",
            clip.id,
            fitted.bones[joint].name
        );
    }
    let root = Quat::from_mat4(&globals[0]).normalize();
    [57, 62].map(|ankle| {
        // The point of the sole below the ball of the foot. The next joint after an ankle is the ball.
        let foot = |rest: &[Mat4], root: Quat, place: Vec3, now: Quat| {
            let at = |joint: usize| rest[joint].w_axis.truncate();
            let sole = (at(ankle + 1) - at(ankle)).with_y(-at(ankle).y);
            let turn = now * Quat::from_mat4(&rest[ankle]).normalize().inverse();
            let local = |point: Vec3| root.inverse() * point;
            (local(place + turn * sole), local(place), (turn * Vec3::Y).y)
        };
        let source = foot(
            &profile.source_rest_global,
            rotations[0],
            places[ankle] - places[0],
            rotations[ankle],
        );
        let own = foot(
            &fitted.rest_globals,
            root,
            (globals[ankle].w_axis - globals[0].w_axis).truncate(),
            Quat::from_mat4(&globals[ankle]).normalize(),
        );
        Step {
            down: source.2,
            ball: [source.0, own.0],
            ankle: [source.1, own.1],
        }
    })
}

/// The ball of a foot covers the way of that of the source in units of the leg length. So it stands
/// still when that of the source does, also while the foot rolls or turns on it, and it is on the
/// ground when that of the source is. The ankle leads a foot that points away from the ground.
fn assert_feet_follow(
    profile: &Ual1Profile,
    fitted: &FittedRig,
    id: &human_core::AssetId,
    poses: &[[Step; 2]],
) {
    let length = |rest: &[Mat4], joints: [usize; 3]| -> f32 {
        let place = |joint: usize| rest[joint].w_axis.truncate();
        place(joints[0]).distance(place(joints[1])) + place(joints[1]).distance(place(joints[2]))
    };
    let legs = [[55, 56, 57], [60, 61, 62]];
    let total = |rest: &[Mat4]| legs.iter().map(|leg| length(rest, *leg)).sum::<f32>();
    let scale = total(&fitted.rest_globals) / total(&profile.source_rest_global);
    let up = Quat::from_mat4(&profile.source_rest_global[0]).inverse() * Vec3::Y;
    // A stretched leg can miss its place by a little.
    let near = 0.012;
    for side in [0, 1] {
        let steps = || poses.iter().map(|pose| pose[side]);
        let balls: Vec<_> = steps()
            .filter(|step| step.down > 0.58)
            .map(|step| step.ball)
            .collect();
        let ankles: Vec<_> = steps()
            .filter(|step| step.down < 0.0)
            .map(|step| step.ankle)
            .collect();
        for points in [&balls, &ankles] {
            for [source, own] in points {
                let [from, to] = points[0];
                let miss = *own - to - (*source - from) * scale;
                assert!(
                    miss.length() < near,
                    "{id}: the foot {side} covers {:?}, the source {:?}",
                    *own - to,
                    (*source - from) * scale
                );
            }
        }
        for ball in balls {
            let [source, own] = ball.map(|ball| ball.dot(up));
            assert!(
                (own - source * scale).abs() < near,
                "{id}: the foot {side} is {own} m above the ground, the source {source} m"
            );
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core and ual.core packages"]
fn all_240_supplied_clip_variants_adapt_and_sample_with_fitted_lengths() {
    let built = build_text(include_str!("../../../assets/humans/rigged.human.json"));
    let fitted = built.generated.rig.as_ref().unwrap();
    let profile = &built.resolved.rig.as_ref().unwrap().profile;
    let ual = built
        .packages
        .iter()
        .find(|package| package.manifest.id.as_str() == "ual.core")
        .unwrap();
    let mut cases = 0usize;
    // These clips hold the pelvis at a constant offset from the rest pose.
    // The minimum drop is in meters of model space for the default human.
    let lowered = [
        ("Sitting_Idle_Loop", 0.2),
        ("Driving_Loop", 0.2),
        ("Crawl_Idle_Loop", 0.4),
        ("GroundSit_Idle_Loop", 0.4),
    ];
    let mut lowered_cases = 0usize;
    let rest_height = fitted.rest_globals[1].transform_point3(Vec3::ZERO).y;
    for variant in ["in_place", "root_motion"] {
        let rig = ual.load_ual_rig(variant).unwrap();
        let prefix = format!("ual.core/animations/{variant}/");
        let ids = ual
            .catalog
            .animations
            .keys()
            .filter(|id| id.as_str().starts_with(&prefix))
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 120, "{variant} clip coverage");
        for id in ids {
            let (loaded_variant, imported) = ual.load_clip(&id).unwrap();
            assert_eq!(loaded_variant, variant);
            let source = source_clip(&rig, imported).unwrap();
            let adapted = adapt_clip(profile, &source, fitted).unwrap();
            assert_eq!(adapted.source_name, source.source_name);
            assert_eq!(adapted.id, source.id);
            assert!((adapted.duration - source.duration).abs() < 1e-6);
            // Most of these moments lie between two samples.
            let mut steps = Vec::new();
            for time in (0..=32).map(|part| source.duration * part as f32 / 32.0) {
                let sample = adapted.sample(time);
                steps.push(assert_limb_directions(
                    profile,
                    &source,
                    fitted,
                    &sample.local,
                    time,
                ));
                assert_eq!(sample.local.len(), UAL1_JOINT_COUNT);
                for (joint, local) in sample.local.iter().enumerate() {
                    assert!(local.is_valid(), "{} {time} joint {joint}", source.id);
                    // Only the motion root and the pelvis carry positional motion.
                    // This check does not use the adapter's own rule.
                    if joint > 1 {
                        let expected = fitted.bones[joint].rest_local.translation;
                        assert!(
                            (local.translation - expected).length() < 1e-5,
                            "{} {time} joint {joint} changed a fitted length",
                            source.id
                        );
                    }
                }
                let height = fitted.globals(&sample.local)[1]
                    .transform_point3(Vec3::ZERO)
                    .y;
                if let Some((_, drop)) =
                    lowered.iter().find(|(name, _)| *name == source.source_name)
                {
                    assert!(
                        rest_height - height > *drop,
                        "{} {time} keeps the hips at standing height: {height} vs {rest_height}",
                        source.id
                    );
                } else if source.source_name == "A_TPose" {
                    // The body only closes its legs, which stand apart at rest.
                    let move_of_pelvis =
                        sample.local[1].translation - fitted.bones[1].rest_local.translation;
                    assert!(move_of_pelvis.length() < 0.03, "{}", source.id);
                    assert!((height - rest_height).abs() > 1e-4 || move_of_pelvis.length() < 1e-4);
                }
            }
            assert_feet_follow(profile, fitted, &source.id, &steps);
            if lowered.iter().any(|(name, _)| *name == source.source_name) {
                lowered_cases += 1;
            }
            cases += 1;
        }
    }
    assert_eq!(cases, 240);
    assert_eq!(lowered_cases, 2 * lowered.len());
}

/// No joint of our own clips jumps or snaps: the way to the next key is close to the middle of the ways before
/// and after it, also where the loop starts again. The first and the last key alone cannot show that point,
/// because the writer copies the first one to the end.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.motion and ual.core"]
fn no_joint_of_our_own_clips_snaps() {
    let built = build_text(include_str!("../../../assets/humans/rigged.human.json"));
    let fitted = built.generated.rig.as_ref().unwrap();
    let profile = &built.resolved.rig.as_ref().unwrap().profile;
    let own = built
        .packages
        .iter()
        .find(|package| package.manifest.id.as_str() == "human.motion")
        .unwrap();
    let mut clips = 0;
    for id in own.catalog.animations.keys() {
        let (rig, clip) = load_clip_and_rig(&built.packages, id).unwrap();
        let source = source_clip(&rig, clip).unwrap();
        let keys = source.tracks.iter().map(|track| track.times.len()).max();
        let count = keys.unwrap() - 1;
        let clip = adapt_clip(profile, &source, fitted).unwrap();
        let keys: Vec<Vec<Mat4>> = (0..count)
            .map(|key| clip.duration * key as f32 / count as f32)
            .map(|time| fitted.globals(&clip.sample(time).local))
            .collect();
        let mut worst = (0.0f32, String::new());
        for key in 0..count {
            for (joint, name) in UAL1_JOINT_NAMES.iter().enumerate() {
                let place = |on: usize| keys[(key + on) % count][joint].w_axis.truncate();
                let way = |on: usize| place(on + 1) - place(on);
                let off = (way(1) - (way(0) + way(2)) * 0.5).length();
                if off > worst.0 {
                    worst = (
                        off,
                        format!("{name} at key {} of {count}", (key + 1) % count),
                    );
                }
            }
        }
        println!("{:6.1} mm: {} in {id}", worst.0 * 1000.0, worst.1);
        // The hands of a clap stop within 18 mm.
        assert!(worst.0 < 0.022, "{id}: {} by {} m", worst.1, worst.0);
        clips += 1;
    }
    assert_eq!(clips, 14);
}

/// The hands of a stand lie on the thighs, and those of a gait pass beside them. So a fade of 0.15 s
/// brings a hand deep into the body within a frame or two. The arms still come out of it without a twitch,
/// from any phase of the gait.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe, human.motion and ual.core"]
fn no_arm_twitches_when_a_gait_ends_in_a_stand() {
    const FRAME: f32 = 1.0 / 60.0;
    let built = build_text(include_str!(
        "../../../assets/humans/dressed-walk.human.json"
    ));
    let fitted = built.generated.rig.as_ref().unwrap();
    let profile = &built.resolved.rig.as_ref().unwrap().profile;
    let outline = Outline::of(&built.generated).unwrap();
    let clip = |id: String| {
        let (rig, clip) = load_clip_and_rig(&built.packages, &id.parse().unwrap()).unwrap();
        adapt_clip(profile, &source_clip(&rig, clip).unwrap(), fitted).unwrap()
    };
    let gaits =
        ["Walk_Loop", "Jog_Fwd_Loop"].map(|name| format!("ual.core/animations/in_place/{name}"));
    let stands = ["Stand_Relaxed_Loop", "Stand_Relaxed_F_Loop"]
        .map(|name| format!("human.motion/animations/in_place/{name}"));
    let stands = stands.map(clip);
    for gait in gaits.map(clip) {
        for stand in &stands {
            for phase in 0..24 {
                let mut from = gait.sample(gait.duration * phase as f32 / 24.0).local;
                outline.clear(&mut from, None);
                let mut shown = from.clone();
                let mut clearances = Clearances::default();
                for frame in 1..=20 {
                    let part = (frame as f32 / 9.0).min(1.0);
                    let still = stand.sample(frame as f32 * FRAME).local;
                    let mut pose = blend_poses(&from, &still, part * part * (3.0 - 2.0 * part));
                    clearances = outline.clear(&mut pose, Some((clearances, FRAME)));
                    for joint in outline.joints() {
                        let turn = shown[joint].rotation.angle_between(pose[joint].rotation);
                        // The fade alone turns an elbow by up to 0.21 rad in a frame.
                        assert!(
                            turn < 0.25,
                            "{} into {}, phase {phase}, frame {frame}: {} turns by {turn}",
                            gait.id,
                            stand.id,
                            UAL1_JOINT_NAMES[joint]
                        );
                    }
                    shown = pose;
                }
                // The hands end where a still picture has them.
                let mut still = stand.sample(20.0 * FRAME).local;
                outline.clear(&mut still, None);
                for joint in outline.joints() {
                    let off = still[joint].rotation.angle_between(shown[joint].rotation);
                    assert!(off < 3e-3, "{}: {off}", UAL1_JOINT_NAMES[joint]);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe, and ual.core"]
fn native_body_face_and_expression_layers_work_across_supported_shapes() {
    let base = include_str!("../../../assets/humans/dressed-rigged.human.json");
    let variants = [
        (
            "default",
            include_str!("../../../assets/humans/rigged.human.json"),
        ),
        (
            "short",
            include_str!("../../../assets/humans/dressed-short.human.json"),
        ),
        (
            "tall",
            include_str!("../../../assets/humans/dressed-tall.human.json"),
        ),
        (
            "heavy",
            include_str!("../../../assets/humans/dressed-heavy.human.json"),
        ),
        (
            "long-arms",
            include_str!("../../../assets/humans/dressed-long-arms.human.json"),
        ),
    ];
    let pose = json!({
        "body_units": {
            "HeadTurn": 0.35,
            "LeftUpperArmRotHorizontal": 0.25,
            "LeftUpperArmRotDepth": -0.2,
            "LowerBodyBendDepth": 0.15
        },
        "face_units": {"JawDrop": 0.25},
        "expression": {"asset": "human.core/expressions/smile", "weight": 0.8},
        "animation": null
    });
    let mut heights = Vec::new();
    for (name, variant) in variants {
        let built = build_text(&tailored(base, variant, Some(pose.clone())));
        let generated = &built.generated;
        let rig = generated.rig.as_ref().unwrap();
        let pose = generated.pose.as_ref().unwrap();
        assert_eq!(pose.base_local.len(), rig.bones.len(), "{name}");
        assert!(pose.local.iter().all(|local| local.is_valid()), "{name}");
        assert!(!pose.face.mask.is_empty(), "{name}");
        assert!(
            pose.face
                .mask
                .iter()
                .all(|index| *index as usize >= UAL1_JOINT_COUNT),
            "{name} face layer touched a canonical joint"
        );
        let mut changed_canonical = false;
        let mut changed_face = false;
        for index in 0..pose.local.len() {
            let differs = pose.local[index]
                .rotation
                .angle_between(rig.bones[index].rest_local.rotation)
                > 1e-4
                || pose.local[index]
                    .translation
                    .distance(rig.bones[index].rest_local.translation)
                    > 1e-4;
            if differs {
                if index < UAL1_JOINT_COUNT {
                    changed_canonical = true;
                } else {
                    changed_face = true;
                }
            }
        }
        assert!(changed_canonical, "{name} body pose was not applied");
        assert!(changed_face, "{name} face expression was not applied");
        let mut empty = pose.face.clone();
        empty.set_values(BTreeMap::new());
        let restored = empty.evaluate().unwrap();
        for index in 0..pose.local.len() {
            if pose.face.mask.contains(&(index as u32)) {
                assert!(
                    (restored[index].rotation - pose.base_local[index].rotation).length() < 1e-5,
                    "{name} removed expression did not restore face bone {index}"
                );
            } else {
                assert_eq!(
                    restored[index].rotation, pose.local[index].rotation,
                    "{name} expression changed unrelated bone {index}"
                );
            }
        }
        heights.push(rig.rest_globals[6].transform_point3(Vec3::ZERO).y);
        assert!(
            !generated.attachments.is_empty(),
            "{name} dressed attachments were not generated"
        );
    }
    assert!(
        heights
            .windows(2)
            .any(|pair| (pair[0] - pair[1]).abs() > 0.02)
    );
}

fn sample_matrices(
    fitted: &human_core::rig::FittedRig,
    local: &[human_core::rig::LocalTransform],
) -> Vec<Mat4> {
    fitted.joint_matrices(&fitted.globals(local)).unwrap()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn fitted_lids_meet_over_a_turning_eye_and_carry_the_lashes() {
    use human_core::face::{CORNEA_HEIGHT, FaceKind, fitted_eyes};

    let mut recipe: Value =
        serde_json::from_str(include_str!("../../../assets/humans/rigged.human.json")).unwrap();
    // A tall right eye needs more travel than the default UAL blink.
    recipe["modifiers"] = json!({
        "eyes/r-eye-height1-decr|incr": 0.7,
        "eyes/r-eye-height2-decr|incr": 0.8,
        "eyes/r-eye-height3-decr|incr": 0.68,
    });
    recipe["pose"] = json!({"face_units":{"RightUpperLidClosed":0.94,"RightLowerLidUp":0.12}});
    let human = build_text(&recipe.to_string()).generated;
    let rig = human.rig.as_ref().unwrap();
    let layer = &human.pose.as_ref().unwrap().face;
    let part = |kind: FaceKind| {
        human
            .attachments
            .iter()
            .find(|p| p.asset == kind.asset())
            .unwrap()
    };
    let center = fitted_eyes(&human.attachments).unwrap()[1];
    let pole = part(FaceKind::Eyes).geometry.positions[0];
    let radius = center.distance(pole) / (1. + CORNEA_HEIGHT);
    let eye = rig.bones.iter().position(|b| b.name == "eye.R").unwrap();
    let sample = |close: f32, gaze: f32| {
        let values = BTreeMap::from([
            ("RightUpperLidClosed".into(), 0.94 * close),
            ("RightLowerLidUp".into(), 0.12 * close),
            ("RightEyeturn".into(), gaze * 0.8),
            ("RightEyeVertical".into(), gaze * -0.58),
        ]);
        let local = layer.evaluate_with_values(&values).unwrap();
        let matrices = sample_matrices(rig, &local);
        let point = |i: usize| {
            skin_position(human.logical_positions[i], &rig.weights[i], &matrices).unwrap()
        };
        let globe = matrices[eye].transform_point3(center);
        // hm08 logical vertices through the right pupil. Each cross section
        // goes from the buried return through the film to the exposed shelf.
        for [inside, film, shelf] in [[1082, 1056, 6756], [1095, 1069, 6774]] {
            assert!(point(inside).distance(globe) < radius);
            assert!(point(shelf).distance(globe) > radius);
            assert!(rig.weights[film].len() <= 2);
            assert_eq!(rig.weights[inside], rig.weights[film]);
            assert_eq!(rig.weights[shelf], rig.weights[film]);
        }
        (
            point(1056).y - point(1069).y,
            matrices[eye].transform_point3(pole),
        )
    };
    let (open, _) = sample(0., 0.);
    let (half, _) = sample(0.5, 0.);
    let (shut, straight) = sample(1., 0.);
    let (turned, looking) = sample(1., 1.);
    assert!(open > 0.009 && half > 0.002 && half < open);
    assert!((-0.001..0.0002).contains(&shut), "{shut}");
    assert!(straight.distance(looking) > 0.002);
    assert!((shut - turned).abs() < 1e-5);

    // Each lash moves as one with its root: two vertices at each of seven knots.
    let lashes = part(FaceKind::Lashes);
    let first = lashes.geometry.uvs.iter().position(|uv| uv.y > 0.5);
    let side = &lashes.skin_weights[first.unwrap()..lashes.skin_weights.len() / 2];
    assert!(!side.is_empty() && side.len().is_multiple_of(14));
    for hair in side.as_chunks::<14>().0 {
        assert!((1..=4).contains(&hair[0].len()));
        assert!(hair.iter().all(|weights| weights == &hair[0]));
    }
}

/// A shut lid covers the whole eye on the drawn surface, also the cornea of an eye that looks to
/// the side.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn a_shut_lid_covers_a_turned_eye_on_every_head() {
    use human_core::face::{FaceKind, IRIS_UV_RADIUS, fitted_eyes};
    for (name, text) in CAST {
        let mut recipe: Value =
            serde_json::from_str(include_str!("../../../assets/humans/rigged.human.json")).unwrap();
        let person: Value = serde_json::from_str(text).unwrap();
        for part in ["body", "modifiers", "face"] {
            recipe[part] = person.get(part).cloned().unwrap_or_else(|| json!({}));
        }
        recipe["pose"] = json!({"face_units": {"RightUpperLidClosed": 0.94}});
        let human = build_text(&recipe.to_string()).generated;
        let rig = human.rig.as_ref().unwrap();
        let layer = &human.pose.as_ref().unwrap().face;
        let eyes = human
            .attachments
            .iter()
            .find(|part| part.asset == FaceKind::Eyes.asset())
            .unwrap();
        let center = fitted_eyes(&human.attachments).unwrap()[1];
        let body = &human.body;
        // The skin around the right eye up to the brow, and the clear part of that eye.
        let near: Vec<[u32; 3]> = body.indices.as_chunks::<3>().0.to_vec();
        let near: Vec<_> = near
            .into_iter()
            .filter(|t| body.positions[t[0] as usize].distance(center) < 0.036)
            .collect();
        let cornea: Vec<usize> = (0..eyes.geometry.positions.len() / 2)
            .filter(|i| {
                let from_axis = eyes.geometry.uvs[*i] - human_core::Vec2::splat(0.5);
                from_axis.length() <= IRIS_UV_RADIUS
            })
            .collect();
        let joint = rig.bones.iter().position(|b| b.name == "eye.R").unwrap();
        for (turn, tilt) in [(0., 0.), (0.8, 0.), (-0.8, 0.), (0., 0.6), (0., -0.6)] {
            let values = BTreeMap::from([
                ("RightUpperLidClosed".into(), 0.94),
                ("RightLowerLidUp".into(), 0.12),
                ("RightEyeturn".into(), turn),
                ("RightEyeVertical".into(), tilt),
            ]);
            let local = layer.evaluate_with_values(&values).unwrap();
            let matrices = sample_matrices(rig, &local);
            let globe = matrices[joint].transform_point3(center);
            let skin: BTreeMap<u32, Vec3> = near
                .iter()
                .flatten()
                .map(|&i| {
                    let k = i as usize;
                    let weights = &human.body_weights[k];
                    let place = skin_position(body.positions[k], weights, &matrices).unwrap();
                    (i, place - globe)
                })
                .collect();
            for &i in &cornea {
                let eye = &eyes.geometry.positions[i];
                let eye = skin_position(*eye, &eyes.skin_weights[i], &matrices).unwrap() - globe;
                let out = eye.normalize();
                // How far the outermost skin lies in the direction of this point.
                let cover = near
                    .iter()
                    .filter_map(|t| {
                        let [a, b, c] = t.map(|k| skin[&k]);
                        let normal = (b - a).cross(c - a);
                        let along = normal.dot(out);
                        let inside = [(a, b), (b, c), (c, a)]
                            .iter()
                            .all(|(p, q)| p.cross(*q).dot(out) * along >= 0.);
                        inside.then(|| normal.dot(a) / along)
                    })
                    .fold(0., f32::max);
                assert!(
                    cover > eye.length() + 1e-4,
                    "{name}, gaze {turn} {tilt}: the skin is {} mm under the eye at {out}",
                    (eye.length() - cover) * 1000.
                );
            }
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, human.wardrobe, and ual.core"]
fn focused_clips_play_on_all_supported_proportions_with_attachments() {
    let base = include_str!("../../../assets/humans/dressed-rigged.human.json");
    let variants = [
        include_str!("../../../assets/humans/rigged.human.json"),
        include_str!("../../../assets/humans/dressed-short.human.json"),
        include_str!("../../../assets/humans/dressed-tall.human.json"),
        include_str!("../../../assets/humans/dressed-heavy.human.json"),
        include_str!("../../../assets/humans/dressed-long-arms.human.json"),
    ];
    let focused = [
        "A_TPose",
        "Idle_Loop",
        "Walk_Loop",
        "Sprint_Loop",
        "Jump_Start",
        "Crouch_Fwd_Loop",
        "Punch_Jab",
        "Pistol_Reload",
        "Climb_Up_Loop",
        "Turn90_L",
    ];
    let ual = ValidatedPackage::open(
        &package_root().join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    for variant in variants {
        let pose = json!({
            "animation": {
                "asset": "ual.core/animations/in_place/Walk_Loop",
                "time_seconds": 0.0,
                "speed": 1.0,
                "loop": true,
                "root_motion": "in_place"
            }
        });
        let built = build_text(&tailored(base, variant, Some(pose)));
        let fitted = built.generated.rig.as_ref().unwrap();
        let profile = &built.resolved.rig.as_ref().unwrap().profile;
        for name in focused {
            let id = format!("ual.core/animations/in_place/{name}");
            let id: human_core::AssetId = id.parse().unwrap();
            let (_, imported) = ual.load_clip(&id).unwrap();
            let rig = ual.load_ual_rig("in_place").unwrap();
            let source = source_clip(&rig, imported).unwrap();
            let adapted = adapt_clip(profile, &source, fitted).unwrap();
            let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::InPlace);
            let steps = focused.len() as f32;
            let mut previous_root = adapted.rest_root.translation;
            for _ in 0..(steps as usize * 4) {
                let sample = playback.advance(&adapted, adapted.duration / 17.0);
                assert!(sample.local.iter().all(|local| local.is_valid()), "{name}");
                let root = sample.local[0].translation;
                assert!(
                    (root.x - previous_root.x).abs() < 0.2,
                    "{name} in-place root teleported horizontally"
                );
                previous_root = root;
            }
            let sample = adapted.sample(adapted.duration * 0.5);
            assert_limb_directions(
                profile,
                &source,
                fitted,
                &sample.local,
                adapted.duration * 0.5,
            );
            let matrices = sample_matrices(fitted, &sample.local);
            for (index, weights) in fitted.weights.iter().enumerate().take(200) {
                assert!(
                    skin_position(built.generated.logical_positions[index], weights, &matrices)
                        .unwrap()
                        .is_finite(),
                    "{name} body skin failed on vertex {index}"
                );
            }
            for part in &built.generated.attachments {
                // Include every layer of the brows, including the last fine hairs.
                let count = if part.asset.as_str() == "human.face/parts/eyebrows" {
                    part.geometry.positions.len()
                } else {
                    40
                };
                for (index, weights) in part.skin_weights.iter().enumerate().take(count) {
                    assert!(
                        skin_position(part.geometry.positions[index], weights, &matrices)
                            .unwrap()
                            .is_finite(),
                        "{name} attachment {} skin failed",
                        part.asset
                    );
                }
            }
            // Five garments and five generated face parts.
            assert_eq!(built.generated.attachments.len(), 10);
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core and ual.core packages"]
fn root_motion_policies_preserve_or_extract_without_double_application() {
    let built = build_text(include_str!("../../../assets/humans/ual-walk.human.json"));
    let fitted = built.generated.rig.as_ref().unwrap();
    let profile = &built.resolved.rig.as_ref().unwrap().profile;
    let ual = built
        .packages
        .iter()
        .find(|package| package.manifest.id.as_str() == "ual.core")
        .unwrap();
    let rig = ual.load_ual_rig("root_motion").unwrap();
    let (_, imported) = ual
        .load_clip(&"ual.core/animations/root_motion/Walk_Loop".parse().unwrap())
        .unwrap();
    let source = source_clip(&rig, imported).unwrap();
    let adapted = adapt_clip(profile, &source, fitted).unwrap();
    let mut preserve = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Preserve);
    let first = preserve.sample(&adapted);
    let mut extract = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    let second = extract.sample(&adapted);
    assert!((first.local[0].translation - second.local[0].translation).length() < 1e-5);
    assert!(second.root_motion.unwrap().translation.length() < 1e-5);
    for _ in 0..80 {
        preserve.advance(&adapted, 1.0 / 24.0);
        extract.advance(&adapted, 1.0 / 24.0);
    }
    let preserve_sample = preserve.sample(&adapted);
    let extract_sample = extract.sample(&adapted);
    let delta = extract_sample.root_motion.unwrap();
    assert!(delta.translation.length() > 0.05);
    assert!(
        preserve_sample.local[0]
            .translation
            .distance(adapted.rest_root.translation)
            > 0.05
    );
    assert!((extract_sample.local[0].translation - adapted.rest_root.translation).length() < 1e-5);
}

/// Model-space joint positions and rotations of a posed default human.
fn posed_joints(units: Value) -> (Vec<Vec3>, Vec<Quat>, Vec<Vec3>, Vec<Quat>) {
    let pose = json!({"body_units": units, "animation": null});
    let built = build_text(&tailored(
        include_str!("../../../assets/humans/rigged.human.json"),
        include_str!("../../../assets/humans/rigged.human.json"),
        Some(pose),
    ));
    let fitted = built.generated.rig.as_ref().unwrap();
    let split = |globals: &[Mat4]| {
        (
            globals
                .iter()
                .map(|global| global.transform_point3(Vec3::ZERO))
                .collect::<Vec<_>>(),
            globals
                .iter()
                .map(|global| Quat::from_mat4(global).normalize())
                .collect::<Vec<_>>(),
        )
    };
    let posed = fitted.globals(&built.generated.pose.as_ref().unwrap().local);
    let (positions, rotations) = split(&posed);
    let (rest_positions, rest_rotations) = split(&fitted.rest_globals);
    (positions, rotations, rest_positions, rest_rotations)
}

fn joint(name: &str) -> usize {
    human_core::rig::UAL1_JOINT_NAMES
        .iter()
        .position(|joint| *joint == name)
        .unwrap()
}

/// The rotation that a pose gave to one joint, in model space.
fn model_turn(rotations: &[Quat], rest: &[Quat], index: usize) -> (Vec3, f32) {
    let turn = (rotations[index] * rest[index].inverse()).normalize();
    // Use the short way round: a quaternion and its negative are the same rotation.
    let turn = if turn.w < 0.0 { -turn } else { turn };
    let (axis, angle) = turn.to_axis_angle();
    (axis, angle.to_degrees())
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn body_pose_units_turn_fitted_joints_as_the_source_pose_does_in_model_space() {
    let (upper, lower, hand) = (joint("upperarm_l"), joint("lowerarm_l"), joint("hand_l"));

    // The source turns the clavicle, shoulder, and upper arm about the front axis
    // by 5, 58, and 48 degrees. The fitted upper arm must show the full turn.
    let (positions, rotations, rest_positions, rest) =
        posed_joints(json!({"LeftUpperArmRotHorizontal": 1.0}));
    let rest_arm = (rest_positions[lower] - rest_positions[upper]).normalize();
    let arm = (positions[lower] - positions[upper]).normalize();
    assert!(rest_arm.y < -0.4, "rest arm {rest_arm:?}");
    assert!(
        arm.y > 0.6 && arm.z.abs() < 0.2,
        "the arm does not go up in the frontal plane: {arm:?}"
    );
    let (axis, angle) = model_turn(&rotations, &rest, upper);
    assert!(axis.z > 0.98, "upper arm axis {axis:?}");
    assert!((angle - 111.3).abs() < 3.0, "upper arm turn {angle}");

    // An elbow bends about an axis across the forearm.
    let (positions, rotations, rest_positions, rest) =
        posed_joints(json!({"LeftLowerArmRotDepth": 1.0}));
    let rest_forearm = (rest_positions[hand] - rest_positions[lower]).normalize();
    let forearm = (positions[hand] - positions[lower]).normalize();
    let (axis, angle) = model_turn(&rotations, &rest, lower);
    assert!((angle - 108.9).abs() < 2.0, "elbow turn {angle}");
    // The source matrix of `lowerarm01.L` turns about this model axis.
    let source_axis = Vec3::new(-0.74, -0.67, 0.04).normalize();
    assert!(axis.dot(source_axis) > 0.99, "elbow axis {axis:?}");
    assert!(
        axis.dot(rest_forearm).abs() < 0.05,
        "the elbow axis is not across the forearm: {axis:?}"
    );
    assert!(
        forearm.angle_between(rest_forearm).to_degrees() > 100.0,
        "the forearm did not bend: {forearm:?}"
    );
    assert!(
        (positions[lower] - rest_positions[lower]).length() < 1e-4,
        "the upper arm moved"
    );

    // The neck segments and the head turn 10, 17, and 37 degrees. The head keeps the sum.
    let (_, rotations, _, rest) = posed_joints(json!({"HeadTurn": 1.0}));
    let (axis, angle) = model_turn(&rotations, &rest, joint("Head"));
    assert!((angle - 64.4).abs() < 2.0, "head turn {angle}");
    assert!(axis.y.abs() > 0.95, "head axis {axis:?}");

    // The metacarpals spread the fingers. The hand itself stays at rest.
    let (_, rotations, _, rest) = posed_joints(json!({
        "LeftHandFingerSpread": 1.0,
        "LeftHandIndexFinger": -1.0
    }));
    assert!(
        rotations[hand].dot(rest[hand]).abs() > 1.0 - 1e-6,
        "a finger unit turned the hand"
    );
    for finger in ["index_01_l", "ring_01_l", "pinky_01_l"] {
        let (_, angle) = model_turn(&rotations, &rest, joint(finger));
        assert!(angle > 5.0, "{finger} did not move: {angle}");
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn pose_set_is_catalogued_and_expressions_are_selected_by_id() {
    let mut recipe: Value =
        serde_json::from_str(include_str!("../../../assets/humans/adult.human.json")).unwrap();
    recipe["pose"]["expression"] = json!({
        "asset": "human.core/expressions/smile",
        "weight": 0.75
    });
    let built = build_text(&serde_json::to_string(&recipe).unwrap());
    let library = built.resolved.pose.as_ref().unwrap();
    assert!(library.body.len() >= 50);
    assert!(library.face.len() >= 35);
    assert!(
        library
            .body
            .iter()
            .any(|unit| unit.id == "HeadTurn" && unit.positive.len() >= 2)
    );
    assert!(
        library
            .face
            .iter()
            .any(|unit| unit.id == "JawDrop" && !unit.positive.is_empty())
    );
    let expression = built.resolved.expression.as_ref().unwrap();
    assert_eq!(expression.id.as_str(), "human.core/expressions/smile");
    assert!(built.generated.pose.is_some());
}

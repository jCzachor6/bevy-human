//! Real-package S7 coverage: every UAL variant, native poses, expressions, and shapes.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    generate::{outfit_assets, pose_data, rig_assets, source_clip},
    package::{merge_catalogs, packages_for_recipe},
};
use human_core::{
    Capabilities, HumanRecipe, Mat4, Quat, Vec3,
    animation::{ClipPlayback, SourceClip, SourceTrackProperty, adapt_clip},
    build::{GeneratedHuman, ResolvedHuman, generate},
    recipe::RootMotion,
    rig::{FittedRig, UAL1_JOINT_COUNT, UAL1_JOINT_PARENTS, Ual1Profile, skin_position},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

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
        &Capabilities::rigged_generation(),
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
            .push(json!({"id": "ual.core", "revision": "desktop-ual1-v1"}));
    }
    value["rig"] = json!({"asset": "ual.core/rigs/ual1", "skinning": "cpu_full"});
    if let Some(pose) = pose {
        value["pose"] = pose;
    } else if let Some(object) = value.as_object_mut() {
        object.remove("pose");
    }
    serde_json::to_string(&value).unwrap()
}

fn dynamic_translation_joints(clip: &human_core::animation::SourceClip) -> Vec<bool> {
    let mut dynamic = vec![false; UAL1_JOINT_COUNT];
    for track in &clip.tracks {
        if track.property != human_core::animation::SourceTrackProperty::Translation {
            continue;
        }
        let width = 3;
        let varying = (0..width).any(|channel| {
            let values = track.values.iter().skip(channel).step_by(width);
            let mut low = f32::INFINITY;
            let mut high = f32::NEG_INFINITY;
            for value in values {
                low = low.min(*value);
                high = high.max(*value);
            }
            high - low > 1e-5
        });
        if varying {
            dynamic[track.joint] = true;
        }
    }
    dynamic
}

fn assert_limb_directions(
    profile: &Ual1Profile,
    clip: &SourceClip,
    fitted: &FittedRig,
    local: &[human_core::rig::LocalTransform],
    time: f32,
) {
    let mut rotations = profile
        .source_rest_local
        .iter()
        .map(|local| local.rotation)
        .collect::<Vec<_>>();
    for track in &clip.tracks {
        if track.property != SourceTrackProperty::Rotation {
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
        let rotation = |i| Quat::from_slice(&track.values[i * 4..i * 4 + 4]).normalize();
        rotations[track.joint] = rotation(lo).slerp(rotation(hi), factor).normalize();
    }
    let source_local = rotations.clone();
    for index in 0..UAL1_JOINT_COUNT {
        let parent = UAL1_JOINT_PARENTS[index]
            .map(|parent| rotations[parent as usize])
            .unwrap_or(profile.source_armature_rotation);
        rotations[index] = (parent * rotations[index]).normalize();
    }
    let globals = sample_globals(fitted, local);
    for (clavicle, shoulder) in [(7, 8), (31, 32)] {
        let parent = fitted.bones[clavicle].parent.unwrap() as usize;
        let rest_anchor = (fitted.rest_globals[parent].inverse() * fitted.rest_globals[shoulder])
            .transform_point3(Vec3::ZERO);
        let posed_anchor =
            (globals[parent].inverse() * globals[shoulder]).transform_point3(Vec3::ZERO);
        let articulation =
            source_local[clavicle].angle_between(profile.source_rest_local[clavicle].rotation);
        let radius = fitted.bones[shoulder].rest_local.translation.length();
        // A rotation can move an endpoint by at most this chord length.
        // A source bind-angle difference must not add another displacement.
        let maximum_displacement = 2.0 * radius * (articulation * 0.5).sin() + 1e-4;
        assert!(
            rest_anchor.distance(posed_anchor) <= maximum_displacement,
            "{} at {time}: {} moved the shoulder beyond its articulation: {} > {maximum_displacement}",
            clip.id,
            fitted.bones[clavicle].name,
            rest_anchor.distance(posed_anchor)
        );
    }
    // Follow each limb and every finger. A finite, normalized transform can
    // still put a forearm through the chest or twist a wrist backwards.
    for (joint, child) in [
        (8, 9),
        (9, 10),
        (10, 11),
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
        (34, 35),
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
        (55, 56),
        (56, 57),
        (57, 58),
        (60, 61),
        (61, 62),
        (62, 63),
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
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported mh2.core and ual.core packages"]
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
            let dynamic = dynamic_translation_joints(&source);
            let adapted = adapt_clip(profile, &source, fitted).unwrap();
            assert_eq!(adapted.source_name, source.source_name);
            assert_eq!(adapted.id, source.id);
            assert!((adapted.duration - source.duration).abs() < 1e-6);
            let mut times = vec![0.0, source.duration * 0.125, source.duration * 0.5];
            times.push(source.duration * 0.875);
            times.push(source.duration);
            for time in times {
                let sample = adapted.sample(time);
                assert_limb_directions(profile, &source, fitted, &sample.local, time);
                assert_eq!(sample.local.len(), UAL1_JOINT_COUNT);
                for (joint, local) in sample.local.iter().enumerate() {
                    assert!(local.is_valid(), "{} {time} joint {joint}", source.id);
                    if !dynamic[joint] {
                        let expected = fitted.bones[joint].rest_local.translation;
                        assert!(
                            (local.translation - expected).length() < 1e-5,
                            "{} {time} joint {joint} changed a fitted static length",
                            source.id
                        );
                    }
                }
            }
            cases += 1;
        }
    }
    assert_eq!(cases, 240);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with mh2.core, human.wardrobe, and ual.core"]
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
        "expression": {"asset": "mh2.core/expressions/smile", "weight": 0.8},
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

fn sample_globals(
    fitted: &human_core::rig::FittedRig,
    local: &[human_core::rig::LocalTransform],
) -> Vec<Mat4> {
    let mut globals = Vec::with_capacity(fitted.bones.len());
    for index in 0..fitted.bones.len() {
        let transform = if index < UAL1_JOINT_COUNT {
            local[index]
        } else {
            fitted.bones[index].rest_local
        };
        let matrix = match fitted.bones[index].parent {
            Some(parent) => globals[parent as usize] * transform.matrix(),
            None => transform.matrix(),
        };
        globals.push(matrix);
    }
    globals
}

fn sample_matrices(
    fitted: &human_core::rig::FittedRig,
    local: &[human_core::rig::LocalTransform],
) -> Vec<Mat4> {
    fitted
        .joint_matrices(&sample_globals(fitted, local))
        .unwrap()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with mh2.core, human.wardrobe, and ual.core"]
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
        &package_root().join("ual.core/desktop-ual1-v1/manifest.human.pack.json"),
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
                for (index, weights) in part.skin_weights.iter().enumerate().take(40) {
                    assert!(
                        skin_position(part.geometry.positions[index], weights, &matrices)
                            .unwrap()
                            .is_finite(),
                        "{name} attachment {} skin failed",
                        part.asset
                    );
                }
            }
            assert_eq!(built.generated.attachments.len(), 7);
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported mh2.core and ual.core packages"]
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

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with mh2.core and ual.core"]
fn pose_set_is_catalogued_and_expressions_are_selected_by_id() {
    let mut recipe: Value =
        serde_json::from_str(include_str!("../../../assets/humans/adult.human.json")).unwrap();
    recipe["pose"]["expression"] = json!({
        "asset": "mh2.core/expressions/smile",
        "weight": 0.75
    });
    let built = build_text(&serde_json::to_string(&recipe).unwrap());
    let library = built.resolved.pose.as_ref().unwrap();
    assert!(library.body.len() >= 50);
    assert!(library.face.len() >= 40);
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
    assert_eq!(expression.id.as_str(), "mh2.core/expressions/smile");
    assert!(built.generated.pose.is_some());
}

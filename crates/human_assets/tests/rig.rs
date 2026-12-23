//! Explicit real-package checks for the S6 fitted UAL1 rig and skinning modes.
use human_assets::{
    PackageLimits, body_assets,
    generate::{capabilities, outfit_assets, rig_assets},
    package::merge_catalogs,
    package::packages_for_recipe,
};
use human_core::{
    Capabilities, HumanRecipe, Mat4, Quat, Vec3,
    build::{GeneratedHuman, ResolvedHuman, generate},
    rig::{
        UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS, bind_pose_max_error_for,
        gpu4_weights, skin_position,
    },
};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

fn package_root() -> PathBuf {
    PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"))
}

fn build(text: &str) -> GeneratedHuman {
    generate(&resolve(text, &capabilities())).unwrap()
}

fn resolve(text: &str, capabilities: &Capabilities) -> ResolvedHuman {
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
    let mut resolved = ResolvedHuman::with_body(
        checked,
        Arc::new(catalog),
        Arc::new(imported.base.clone()),
        assets,
        capabilities,
    )
    .unwrap();
    resolved.outfit = Some(Arc::new(outfit));
    resolved.rig = rig.map(Arc::new);
    resolved
}

fn default_recipe() -> &'static str {
    include_str!("../../../assets/humans/rigged.human.json")
}

fn weight_sum(influences: &[human_core::rig::Influence]) -> f32 {
    influences.iter().map(|influence| influence.weight).sum()
}

fn descendant_set(rig: &human_core::rig::FittedRig, joint: usize) -> BTreeSet<usize> {
    let mut result = BTreeSet::from([joint]);
    for index in 0..rig.bones.len() {
        let mut parent = rig.bones[index].parent;
        while let Some(value) = parent {
            if value as usize == joint {
                result.insert(index);
                break;
            }
            parent = rig.bones[value as usize].parent;
        }
    }
    result
}

fn pose_with_joint_rotation(
    rig: &human_core::rig::FittedRig,
    joint: usize,
    rotation: Quat,
) -> Vec<Mat4> {
    let descendants = descendant_set(rig, joint);
    let mut pose = rig.rest_globals.clone();
    let rest = rig.rest_globals[joint];
    let (_, rest_rotation, translation) = rest.to_scale_rotation_translation();
    pose[joint] = Mat4::from_rotation_translation(rotation * rest_rotation, translation);
    for index in joint + 1..rig.bones.len() {
        if descendants.contains(&index)
            && let Some(parent) = rig.bones[index].parent
        {
            pose[index] = pose[parent as usize] * rig.bones[index].rest_local.matrix();
        }
    }
    pose
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core and ual.core packages"]
fn fitted_ual_rig_has_canonical_slots_normalized_weights_and_rest_identity() {
    let generated = build(default_recipe());
    let rig = generated.rig.as_ref().expect("selected rig was fitted");
    assert_eq!(rig.canonical_joints, UAL1_JOINT_COUNT);
    assert_eq!(rig.bones.len(), 126);
    assert!(
        rig.bones[UAL1_JOINT_COUNT..]
            .iter()
            .any(|bone| bone.name == "jaw")
    );
    assert!(
        rig.bones[UAL1_JOINT_COUNT..]
            .iter()
            .any(|bone| bone.name == "eye.L")
    );
    assert!(
        rig.bones[UAL1_JOINT_COUNT..]
            .iter()
            .any(|bone| bone.name == "tongue01")
    );
    for index in 0..UAL1_JOINT_COUNT {
        assert_eq!(rig.bones[index].name, UAL1_JOINT_NAMES[index]);
        assert_eq!(rig.bones[index].parent, UAL1_JOINT_PARENTS[index]);
    }
    assert_eq!(rig.weights.len(), generated.logical_positions.len());
    for influences in &rig.weights {
        assert!(influences.iter().all(|influence| {
            influence.weight.is_finite()
                && influence.weight >= 0.0
                && (influence.bone as usize) < rig.bones.len()
        }));
        assert!((weight_sum(influences) - 1.0).abs() < 1e-6);
    }
    rig.validate(generated.logical_positions.len()).unwrap();
    let bind = bind_pose_max_error_for(rig, &generated.logical_positions).unwrap();
    assert!(bind < 1e-5, "bind error {bind}");
    let gpu = gpu4_weights(&rig.weights).unwrap();
    assert_eq!(gpu.joints.len(), rig.weights.len());
    for (joints, weights) in gpu.joints.iter().zip(&gpu.weights) {
        assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(
            joints
                .iter()
                .all(|joint| (*joint as usize) < rig.bones.len())
        );
    }
    assert!(gpu.max_discarded() < 0.5);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, ual.core, and human.wardrobe"]
fn dressed_attachments_transfer_normalized_weights_and_keep_bind_pose() {
    let generated = build(include_str!(
        "../../../assets/humans/dressed-rigged.human.json"
    ));
    let rig = generated.rig.as_ref().expect("selected rig was fitted");
    // Five garments and five generated face parts.
    assert_eq!(generated.attachments.len(), 10);
    // The teeth and the tongue take the weights of their helper vertices: the upper
    // arch follows the head, the lower arch follows the jaw, the tongue its own bones.
    let part = |asset: &str| {
        generated
            .attachments
            .iter()
            .find(|part| part.asset.as_str() == asset)
            .unwrap()
    };
    let weight_of = |influences: &[human_core::rig::Influence], prefix: &str| -> f32 {
        influences
            .iter()
            .filter(|influence| rig.bones[influence.bone as usize].name.starts_with(prefix))
            .map(|influence| influence.weight)
            .sum()
    };
    let brows = part("human.face/parts/eyebrows");
    let brow_gpu = gpu4_weights(&brows.skin_weights).unwrap();
    assert_eq!(brow_gpu.joints.len(), brows.geometry.positions.len());
    for row in &brow_gpu.weights {
        assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }
    let teeth = part("human.face/parts/teeth");
    assert_eq!(teeth.skin_weights.len(), 2 * 7 * 17);
    // Two vertices of the source have a weight of 0.021 on the neck.
    assert!(
        teeth.skin_weights[..7 * 17]
            .iter()
            .all(|influences| weight_of(influences, "Head") > 0.97)
    );
    assert!(
        teeth.skin_weights[7 * 17..]
            .iter()
            .all(|influences| weight_of(influences, "jaw") > 0.999)
    );
    // Some vertices at the root of the tongue have a small weight on the head.
    let tongue: Vec<f32> = part("human.face/parts/tongue")
        .skin_weights
        .iter()
        .map(|influences| weight_of(influences, "tongue"))
        .collect();
    assert_eq!(tongue.len(), 226);
    assert!(tongue.iter().all(|weight| *weight > 0.8), "{tongue:?}");
    assert!(tongue.iter().sum::<f32>() > 0.99 * 226.0);
    let matrices = rig.joint_matrices(&rig.rest_globals).unwrap();
    for part in &generated.attachments {
        assert_eq!(part.skin_weights.len(), part.geometry.positions.len());
        for (position, influences) in part.geometry.positions.iter().zip(&part.skin_weights) {
            assert!((weight_sum(influences) - 1.0).abs() < 1e-6);
            let skinned = skin_position(*position, influences, &matrices).unwrap();
            assert!(
                (skinned - *position).length() < 1e-5,
                "{} bind mismatch",
                part.asset
            );
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core and ual.core packages"]
fn shoulders_elbows_wrists_hips_knees_fingers_and_toes_deform() {
    let generated = build(default_recipe());
    let rig = generated.rig.as_ref().expect("selected rig was fitted");
    let head_vertex = rig
        .weights
        .iter()
        .position(|influences| {
            influences.iter().any(|influence| {
                influence.weight > 0.5 && rig.bones[influence.bone as usize].name == "Head"
            })
        })
        .expect("head-weighted vertex");
    for name in [
        "upperarm_l",
        "lowerarm_l",
        "hand_l",
        "thigh_l",
        "calf_l",
        "foot_l",
        "index_01_l",
        "ball_l",
    ] {
        let joint = rig.bones.iter().position(|bone| bone.name == name).unwrap();
        let rest_position = rig.rest_globals[joint].transform_point3(Vec3::ZERO);
        let child = rig
            .bones
            .iter()
            .position(|bone| bone.parent == Some(joint as u32))
            .map(|child| rig.rest_globals[child].transform_point3(Vec3::ZERO));
        let direction = child
            .map(|child| (child - rest_position).normalize_or_zero())
            .filter(|direction| *direction != Vec3::ZERO)
            .unwrap_or(Vec3::Y);
        let axis = if direction.dot(Vec3::Z).abs() < 0.9 {
            direction.cross(Vec3::Z).normalize()
        } else {
            direction.cross(Vec3::Y).normalize()
        };
        let pose =
            pose_with_joint_rotation(rig, joint, Quat::from_axis_angle(axis, 20_f32.to_radians()));
        let matrices = rig.joint_matrices(&pose).unwrap();
        let mut maximum = 0.0f32;
        for (vertex, influences) in rig.weights.iter().enumerate() {
            if influences
                .iter()
                .any(|influence| influence.weight > 0.25 && influence.bone as usize == joint)
            {
                let skinned =
                    skin_position(generated.logical_positions[vertex], influences, &matrices)
                        .unwrap();
                maximum = maximum.max((skinned - generated.logical_positions[vertex]).length());
            }
        }
        assert!(
            maximum > 1e-5,
            "{name} did not deform its weighted vertices"
        );
        let head = skin_position(
            generated.logical_positions[head_vertex],
            &rig.weights[head_vertex],
            &matrices,
        )
        .unwrap();
        assert!(
            (head - generated.logical_positions[head_vertex]).length() < 1e-6,
            "{name} moved the unrelated head region"
        );
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core and ual.core packages"]
fn fitted_rig_and_bind_stay_stable_across_declared_body_proportions() {
    let base = HumanRecipe::from_json(default_recipe())
        .unwrap()
        .into_recipe();
    for (gender, height, weight, proportions, label) in [
        (0.0, 0.2, 0.35, 0.35, "short"),
        (1.0, 0.8, 0.4, 0.6, "tall"),
        (1.0, 0.5, 0.8, 0.5, "heavy"),
    ] {
        let mut recipe = base.clone();
        recipe.body.gender = gender;
        recipe.body.height = height;
        recipe.body.weight = weight;
        recipe.body.proportions = proportions;
        let text = serde_json::to_string(&recipe).unwrap();
        let generated = build(&text);
        let rig = generated.rig.as_ref().unwrap();
        let bind = bind_pose_max_error_for(rig, &generated.logical_positions).unwrap();
        assert!(bind < 1e-5, "{label} bind error {bind}");
        assert_eq!(rig.canonical_joints, UAL1_JOINT_COUNT);
        assert!(rig.bones.len() < human_core::rig::MAX_GPU_JOINTS);
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, ual.core, and human.wardrobe"]
fn a_proxy_body_gets_weights_through_its_own_fitting_references() {
    let mut recipe: serde_json::Value = serde_json::from_str(include_str!(
        "../../../assets/humans/dressed-rigged.human.json"
    ))
    .unwrap();
    recipe["geometry"] = serde_json::json!({ "proxy": "human.wardrobe/proxies/male-generic" });
    let human = build(&recipe.to_string());
    let rig = human.rig.as_ref().unwrap();
    assert_eq!(human.body_weights.len(), human.body.positions.len());
    for influences in &human.body_weights {
        assert!((weight_sum(influences) - 1.0).abs() < 1e-5);
    }
    // The rest pose must return each proxy vertex to its fitted position.
    let matrices = rig.joint_matrices(&rig.rest_globals).unwrap();
    for (position, influences) in human.body.positions.iter().zip(&human.body_weights) {
        let skinned = skin_position(*position, influences, &matrices).unwrap();
        assert!((skinned - *position).length() < 1e-5);
    }
    // The weights must follow the proxy surface. A raised left arm must move the
    // proxy vertices that are near the left hand joint, and no vertex near the right hand.
    let joint = |name: &str| rig.bones.iter().position(|bone| bone.name == name).unwrap();
    let origin = |index: usize| rig.rest_globals[index].transform_point3(Vec3::ZERO);
    let pose = pose_with_joint_rotation(
        rig,
        joint("upperarm_l"),
        Quat::from_rotation_z(60f32.to_radians()),
    );
    let matrices = rig.joint_matrices(&pose).unwrap();
    let moved = |near: Vec3| {
        let mut count = 0;
        let mut total = 0;
        for (position, influences) in human.body.positions.iter().zip(&human.body_weights) {
            if (*position - near).length() < 0.06 {
                total += 1;
                let skinned = skin_position(*position, influences, &matrices).unwrap();
                count += usize::from((skinned - *position).length() > 0.05);
            }
        }
        (count, total)
    };
    let (left_moved, left_total) = moved(origin(joint("hand_l")));
    let (right_moved, right_total) = moved(origin(joint("hand_r")));
    assert!(
        left_total > 20 && right_total > 20,
        "{left_total} {right_total}"
    );
    assert_eq!(left_moved, left_total);
    assert_eq!(right_moved, 0);
    // The old lookup read body weights with proxy vertex numbers. Keep the evidence
    // that this is a different result.
    let old = rig.render_weights(&human.body);
    assert!(old.is_err() || old.unwrap() != human.body_weights);
}

#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08, the wardrobe and ual.core"]
fn hair_roots_follow_a_head_turn_on_the_logical_body_and_proxy() {
    use human_assets::generate::assemble;
    use serde_json::json;
    for proxy in [false, true] {
        let mut recipe: serde_json::Value = serde_json::from_str(default_recipe()).unwrap();
        recipe["hair"] =
            json!({"style":"loose_waves","seed":1289981416,"density":if proxy {1.4} else {0.6}});
        recipe["modifiers"] =
            json!({"head/head-scale-horiz-decr|incr": if proxy {0.9} else {-0.9}});
        if proxy {
            recipe["packages"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"human.wardrobe","revision":"generated-hm08-v3"}));
            recipe["geometry"] = json!({"proxy":"human.wardrobe/proxies/male-generic"});
            recipe["body"] = json!({"gender":1.0,"age":1.0});
            recipe["rig"]["skinning"] = json!("gpu4");
        }
        let resolved = resolve(&recipe.to_string(), &capabilities());
        let build = assemble(&resolved, None).unwrap();
        let rig = build.generated.rig.as_ref().unwrap();
        let hair = &build.hair[&bevy_human_hair::HairKind::Scalp];
        let head = rig.bones.iter().position(|b| b.name == "Head").unwrap();
        let pose = pose_with_joint_rotation(rig, head, Quat::from_rotation_y(0.55));
        let matrices = rig.joint_matrices(&pose).unwrap();
        let part = build.generated.attachments.last().unwrap();
        let gpu = gpu4_weights(&part.skin_weights).unwrap();
        assert_eq!(gpu.weights.len(), part.geometry.positions.len());
        assert!(
            gpu.weights
                .iter()
                .all(|w| (w.iter().sum::<f32>() - 1.).abs() < 1e-5)
        );
        assert!(
            part.skin_weights
                .iter()
                .all(|w| (weight_sum(w) - 1.).abs() < 1e-5)
        );
        for (id, _, drift) in moved_roots(&build.generated, hair, part, &matrices) {
            assert!(drift < 0.003, "guide {id} drifted by {drift} m");
        }
    }
}

/// Each guide of a hair in a pose: its ID, how far its root moved, and how much its distance to
/// the skin below it changed.
#[cfg(feature = "ips")]
fn moved_roots(
    human: &GeneratedHuman,
    hair: &bevy_human_hair::HairBuild,
    part: &human_core::build::GeneratedPart,
    matrices: &[Mat4],
) -> Vec<(u32, f32, f32)> {
    let rig = human.rig.as_ref().unwrap();
    let rows = hair.rows().map(|row| hair.strips[row.strip].guide);
    let rows = rows.collect::<Vec<_>>();
    let guides = hair.bindings.iter().zip(&hair.guides);
    let guides = guides.map(|(binding, guide)| {
        let first = rows.iter().position(|&id| id == guide.id).unwrap();
        let weights = &part.skin_weights[2 * first];
        let root = skin_position(guide.knots[0], weights, matrices).unwrap();
        let mut attached = Vec3::ZERO;
        let mut rest = Vec3::ZERO;
        for (id, w) in binding.vertices.into_iter().zip(binding.barycentric) {
            let v = human.logical_positions[id as usize];
            rest += v * w;
            attached += skin_position(v, &rig.weights[id as usize], matrices).unwrap() * w;
        }
        let drift = (root.distance(attached) - guide.knots[0].distance(rest)).abs();
        (guide.id, root.distance(guide.knots[0]), drift)
    });
    guides.collect()
}

#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08 and ual.core"]
fn every_beard_follows_the_face_and_leaves_the_mouth_free() {
    use bevy_human_hair::{BeardStyle, HairKind};
    use human_assets::generate::assemble;
    use human_core::hair::BeardChart;
    use serde_json::json;
    for style in BeardStyle::ALL {
        let mut recipe: serde_json::Value = serde_json::from_str(default_recipe()).unwrap();
        recipe["body"] = json!({"gender": 1.0, "age": 0.7});
        recipe["beard"] = json!({"style": style.name(), "seed": 11});
        let build = assemble(&resolve(&recipe.to_string(), &capabilities()), None).unwrap();
        let rig = build.generated.rig.as_ref().unwrap();
        let beard = &build.hair[&HairKind::Beard];
        let mut parts = build.generated.attachments.iter();
        let part = parts.find(|p| p.asset == HairKind::Beard.part()).unwrap();
        // The hair over the lip ends at its red edge. A full beard lies over that edge.
        let chart = BeardChart::hm08();
        let positions = build.generated.logical_positions.iter();
        let edge = (0..).zip(positions).filter_map(|(id, p)| {
            let at = chart.place(id)?;
            (at.x.abs() < 0.03 && (-0.045..-0.03).contains(&at.y)).then_some(p.y)
        });
        let edge = edge.fold(f32::MAX, f32::min);
        let trimmed = !matches!(style, BeardStyle::FullBeard | BeardStyle::LongBeard);
        let least = edge - if trimmed { 0.004 } else { 0.007 };
        for guide in &beard.guides {
            let at = BeardChart::from_unit(guide.uv.into());
            if at.x.abs() < 0.10 && at.y < -0.04 {
                let low = guide.knots.iter().map(|p| p.y).fold(f32::MAX, f32::min);
                let what = format!("{} guide {} at {at}", style.name(), guide.id);
                assert!(low > least, "{what}: {low} below {least}");
            }
        }
        for (joint, turn) in [
            ("jaw", Quat::from_rotation_x(0.35)),
            ("Head", Quat::from_rotation_y(0.55)),
        ] {
            let bone = rig.bones.iter().position(|b| b.name == joint).unwrap();
            let pose = pose_with_joint_rotation(rig, bone, turn);
            let roots = moved_roots(
                &build.generated,
                beard,
                part,
                &rig.joint_matrices(&pose).unwrap(),
            );
            let most = |values: &mut dyn Iterator<Item = f32>| values.fold(0.0, f32::max);
            let (moved, drift) = (
                most(&mut roots.iter().map(|r| r.1)),
                most(&mut roots.iter().map(|r| r.2)),
            );
            let what = format!("{} {joint}: moved {moved}, drift {drift}", style.name());
            // The weights change inside a triangle of the skin, so a root moves a little.
            assert!(drift < 0.001, "{what}");
            let still = style == BeardStyle::Moustache && joint == "jaw";
            assert!(still || moved > 0.01, "{what}");
        }
    }
}

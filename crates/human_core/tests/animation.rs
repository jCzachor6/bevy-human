//! Focused math for native pose layering, clip adaptation, and root-motion playback.
use human_core::{
    AssetId, ContentDigest, Mat4, Quat, Vec3,
    animation::{
        AdaptedClip, ClipPlayback, ClipVariant, PoseChannel, PoseExpression, PoseLibrary, PoseUnit,
        SourceClip, SourceTrack, SourceTrackProperty, adapt_clip, evaluate_pose,
        layered_face_values,
    },
    recipe::RootMotion,
    rig::{
        BoneDefinition, FittedRig, LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES,
        UAL1_JOINT_PARENTS, Ual1Profile,
    },
};
use std::collections::BTreeMap;

fn asset(id: &str) -> AssetId {
    AssetId::new(id).unwrap()
}

fn chain_rig(scale: f32) -> FittedRig {
    let mut bones = Vec::new();
    let mut rest_globals: Vec<Mat4> = Vec::new();
    for (index, parent) in UAL1_JOINT_PARENTS.iter().copied().enumerate() {
        let translation = Vec3::new(0.0, index as f32 * 0.1 * scale, 0.0);
        let global = Mat4::from_translation(translation);
        let local = match parent {
            Some(parent) => rest_globals[parent as usize].inverse() * global,
            None => global,
        };
        let (_, rotation, translation) = local.to_scale_rotation_translation();
        bones.push(BoneDefinition {
            name: UAL1_JOINT_NAMES[index].into(),
            parent,
            rest_local: LocalTransform {
                translation,
                rotation,
                scale: Vec3::ONE,
            },
            landmark_vertices: Vec::new(),
        });
        rest_globals.push(global);
    }
    let inverse_binds = rest_globals.iter().map(Mat4::inverse).collect();
    FittedRig {
        id: asset("test.core/rigs/ual1"),
        signature: ContentDigest::of(&scale.to_le_bytes()),
        bones,
        rest_globals,
        inverse_binds,
        weights: Vec::new(),
        canonical_joints: UAL1_JOINT_COUNT,
        source_to_target: Vec::new(),
    }
}

fn chain_profile(scale: f32) -> Ual1Profile {
    let mut rest_global: Vec<Mat4> = Vec::new();
    let mut rest_local = Vec::new();
    for (index, parent) in UAL1_JOINT_PARENTS.iter().copied().enumerate() {
        let global = Mat4::from_translation(Vec3::new(0.0, index as f32 * 0.1 * scale, 0.0));
        let local = match parent {
            Some(parent) => rest_global[parent as usize].inverse() * global,
            None => global,
        };
        let (_, rotation, translation) = local.to_scale_rotation_translation();
        rest_local.push(LocalTransform {
            translation,
            rotation,
            scale: Vec3::ONE,
        });
        rest_global.push(global);
    }
    Ual1Profile {
        source_digest: ContentDigest::of(b"source"),
        source_root_motion_digest: ContentDigest::of(b"source"),
        joint_names: UAL1_JOINT_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect(),
        joint_parents: UAL1_JOINT_PARENTS.to_vec(),
        source_rest_global: rest_global,
        source_rest_local: rest_local,
        source_inverse_binds: Vec::new(),
        source_armature_rotation: Quat::IDENTITY,
    }
}

fn clip_for(profile: &Ual1Profile, dynamic_root: bool) -> SourceClip {
    let mut tracks = Vec::new();
    for (index, rest) in profile.source_rest_local.iter().enumerate() {
        let (values, dynamic) = if dynamic_root && index == 0 {
            (vec![0.0, 0.0, 0.0, 0.35, 0.0, 0.0], true)
        } else {
            (
                vec![
                    rest.translation.x,
                    rest.translation.y,
                    rest.translation.z,
                    rest.translation.x,
                    rest.translation.y,
                    rest.translation.z,
                ],
                false,
            )
        };
        tracks.push(SourceTrack {
            joint: index,
            property: SourceTrackProperty::Translation,
            times: vec![0.0, 1.0],
            values,
        });
        let rotation = if index == 3 {
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.3826834, 0.0, 0.9238795]
        } else {
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
        };
        tracks.push(SourceTrack {
            joint: index,
            property: SourceTrackProperty::Rotation,
            times: vec![0.0, 1.0],
            values: rotation,
        });
        let _ = dynamic;
    }
    SourceClip {
        id: asset("ual.core/animations/in_place/Test"),
        source_name: "Test".into(),
        variant: ClipVariant::InPlace,
        source_digest: profile.source_digest,
        duration: 1.0,
        tracks,
    }
}

#[test]
fn adapter_preserves_fitted_lengths_and_ignores_static_translation() {
    let source = chain_profile(1.0);
    let target = chain_rig(0.7);
    let clip = clip_for(&source, false);
    let adapted = adapt_clip(&source, &clip, &target).unwrap();
    assert_eq!(adapted.samples.len(), 2);
    for sample in &adapted.samples {
        for index in 0..UAL1_JOINT_COUNT {
            let expected = target.bones[index].rest_local.translation;
            let actual = sample[index].translation;
            assert!(
                (actual - expected).length() < 1e-5,
                "joint {index} adopted a static source translation: {actual:?} != {expected:?}"
            );
            assert!((sample[index].rotation.length_squared() - 1.0).abs() < 1e-5);
        }
    }
    // A source-local rotation becomes a fitted target rotation without changing lengths.
    assert!(
        adapted.samples[1][3]
            .rotation
            .angle_between(target.bones[3].rest_local.rotation)
            > 0.1
    );
}

/// Different source/target rest axes expose errors hidden by an identity-axis rig.
fn oriented_rigs() -> (Ual1Profile, FittedRig) {
    let mut source = chain_profile(1.0);
    let mut target = chain_rig(0.7);
    source.source_armature_rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for index in 0..UAL1_JOINT_COUNT {
        let source_rotation =
            Quat::from_rotation_y(index as f32 * 0.13) * Quat::from_rotation_z(index as f32 * 0.07);
        let target_rotation = Quat::from_rotation_x(index as f32 * -0.11)
            * Quat::from_rotation_y(index as f32 * 0.19);
        let source_position = source.source_rest_global[index].transform_point3(Vec3::ZERO);
        let target_position = target.rest_globals[index].transform_point3(Vec3::ZERO);
        source.source_rest_global[index] =
            Mat4::from_rotation_translation(source_rotation, source_position);
        target.rest_globals[index] =
            Mat4::from_rotation_translation(target_rotation, target_position);
        let source_parent = UAL1_JOINT_PARENTS[index]
            .map(|parent| source.source_rest_global[parent as usize])
            .unwrap_or_else(|| Mat4::from_quat(source.source_armature_rotation));
        let target_parent = UAL1_JOINT_PARENTS[index]
            .map(|parent| target.rest_globals[parent as usize])
            .unwrap_or(Mat4::IDENTITY);
        let (_, rotation, translation) = (source_parent.inverse()
            * source.source_rest_global[index])
            .to_scale_rotation_translation();
        source.source_rest_local[index] = LocalTransform {
            translation,
            rotation,
            scale: Vec3::ONE,
        };
        let (_, rotation, translation) =
            (target_parent.inverse() * target.rest_globals[index]).to_scale_rotation_translation();
        target.bones[index].rest_local = LocalTransform {
            translation,
            rotation,
            scale: Vec3::ONE,
        };
    }
    target.inverse_binds = target.rest_globals.iter().map(Mat4::inverse).collect();
    (source, target)
}

#[test]
fn clavicles_keep_fitted_shoulder_anchors_in_the_chest_frame() {
    let (source, target) = oriented_rigs();
    let mut clip = clip_for(&source, false);
    let delta = Quat::from_rotation_y(0.15);
    for track in &mut clip.tracks {
        if track.property == SourceTrackProperty::Rotation {
            let rest = source.source_rest_local[track.joint].rotation;
            let end = if [7, 31].contains(&track.joint) {
                rest * delta
            } else {
                rest
            };
            track.values = [rest.to_array(), end.to_array()].concat();
        }
    }
    let adapted = adapt_clip(&source, &clip, &target).unwrap();
    for (clavicle, shoulder) in [(7, 8), (31, 32)] {
        let parent = target.bones[clavicle].parent.unwrap() as usize;
        let expected = (target.rest_globals[parent].inverse() * target.rest_globals[shoulder])
            .transform_point3(Vec3::ZERO);
        let actual = (adapted.samples[0][clavicle].matrix()
            * adapted.samples[0][shoulder].matrix())
        .transform_point3(Vec3::ZERO);
        assert!(
            expected.distance(actual) < 1e-5,
            "{} moved its fitted shoulder anchor: {actual:?} != {expected:?}",
            UAL1_JOINT_NAMES[clavicle],
        );
        let expected = target.bones[clavicle].rest_local.rotation * delta;
        assert!(
            adapted.samples[1][clavicle].rotation.dot(expected).abs() > 1.0 - 1e-6,
            "clavicle articulation was lost or applied in the wrong basis"
        );
    }
}

#[test]
fn arm_motion_does_not_add_wrist_or_finger_rotations() {
    let (source, target) = oriented_rigs();
    // Both arms, forearms, and wrists must carry unanimated descendants rigidly.
    for driven in [8, 9, 10, 32, 33, 34] {
        let mut clip = clip_for(&source, false);
        for track in &mut clip.tracks {
            if track.property == SourceTrackProperty::Rotation {
                let rest = source.source_rest_local[track.joint].rotation;
                let end = if track.joint == driven {
                    rest * Quat::from_axis_angle(Vec3::new(0.3, 0.8, -0.4).normalize(), 0.9)
                } else {
                    rest
                };
                track.values = [rest.to_array(), end.to_array()].concat();
            }
        }
        let adapted = adapt_clip(&source, &clip, &target).unwrap();
        let mut reference_global = vec![Quat::IDENTITY; UAL1_JOINT_COUNT];
        for index in 0..UAL1_JOINT_COUNT {
            let parent = UAL1_JOINT_PARENTS[index]
                .map(|parent| reference_global[parent as usize])
                .unwrap_or(Quat::IDENTITY);
            reference_global[index] = parent * adapted.samples[0][index].rotation;
            if !matches!(index, 7 | 31) {
                let expected = Quat::from_mat4(&source.source_rest_global[index]).normalize();
                assert!(
                    reference_global[index].dot(expected).abs() > 1.0 - 1e-6,
                    "clavicle calibration changed the reference orientation of {}",
                    UAL1_JOINT_NAMES[index]
                );
            }
        }
        for (sample, local) in adapted.samples.iter().enumerate() {
            for index in 0..UAL1_JOINT_COUNT {
                if sample == 1 && index == driven {
                    continue;
                }
                let reference = adapted.samples[0][index].rotation;
                assert!(
                    local[index].rotation.dot(reference).abs() > 1.0 - 1e-6,
                    "driving {} added rotation to {} at sample {sample}: {:?} != {:?}",
                    UAL1_JOINT_NAMES[driven],
                    UAL1_JOINT_NAMES[index],
                    local[index].rotation,
                    reference,
                );
                assert!(
                    local[index]
                        .translation
                        .distance(target.bones[index].rest_local.translation)
                        < 1e-5
                );
            }
        }
        assert!(
            adapted.samples[1][driven]
                .rotation
                .angle_between(adapted.samples[0][driven].rotation)
                > 0.5,
            "the intended arm rotation was discarded"
        );
    }
}

#[test]
fn dynamic_root_translation_scales_but_never_rewrites_child_lengths() {
    let source = chain_profile(1.0);
    let target = chain_rig(0.7);
    let clip = clip_for(&source, true);
    let adapted = adapt_clip(&source, &clip, &target).unwrap();
    let root = adapted.samples[1][0].translation;
    assert!(root.x > 0.1, "dynamic root was discarded: {root:?}");
    for index in 1..UAL1_JOINT_COUNT {
        assert!(
            (adapted.samples[1][index].translation - target.bones[index].rest_local.translation)
                .length()
                < 1e-5
        );
    }
}

#[test]
fn clip_switch_resets_the_extract_baseline_without_a_reverse_teleport() {
    let first = playback_clip();
    let mut second = playback_clip();
    second.id = asset("ual.core/animations/root_motion/Other");
    for sample in &mut second.samples {
        sample[0].translation += Vec3::new(2.0, 0.0, 0.0);
    }
    let mut playback = ClipPlayback::new(0.0, 1.0, true, true, RootMotion::Extract);
    playback.time = 0.75;
    let before = playback.sample(&first).root_motion.unwrap();
    assert!((before.translation.x - 0.75).abs() < 1e-5);
    playback.set_clip(&second);
    let switched = playback.sample(&second).root_motion.unwrap();
    assert!(
        switched.translation.length() < 1e-5,
        "clip switch emitted a synthetic host jump: {switched:?}"
    );
    // The new clip still has its own trajectory after the switch.
    playback.time = 1.25;
    let after = playback.sample(&second).root_motion.unwrap();
    assert!((after.translation.x - 0.25).abs() < 1e-5);
}

fn playback_clip() -> AdaptedClip {
    let rest = LocalTransform::default();
    let mut samples = Vec::new();
    for x in [0.0f32, 1.0] {
        let mut local = vec![rest; UAL1_JOINT_COUNT];
        local[0].translation = Vec3::new(x, x * 0.25, 0.0);
        samples.push(local);
    }
    AdaptedClip {
        id: asset("ual.core/animations/root_motion/Test"),
        source_name: "Test".into(),
        variant: ClipVariant::RootMotion,
        source_digest: ContentDigest::of(b"source"),
        rig_signature: ContentDigest::of(b"rig"),
        adapter_version: 1,
        duration: 1.0,
        times: vec![0.0, 1.0],
        samples,
        rest_root: rest,
    }
}

#[test]
fn root_motion_policies_do_not_apply_motion_twice_and_loops_accumulate() {
    let clip = playback_clip();

    let mut in_place = ClipPlayback::new(0.0, 1.0, false, false, RootMotion::InPlace);
    let sample = in_place.advance(&clip, 1.0);
    assert!(sample.local[0].translation.x.abs() < 1e-6);
    assert!((sample.local[0].translation.y - 0.25).abs() < 1e-6);
    assert!(sample.root_motion.is_none());

    let mut preserve = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Preserve);
    let sample = preserve.advance(&clip, 1.25);
    assert!((sample.local[0].translation.x - 1.25).abs() < 1e-5);
    assert!(sample.root_motion.is_none());

    let mut extract = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    let sample = extract.advance(&clip, 1.25);
    assert!(sample.local[0].translation.x.abs() < 1e-6);
    let delta = sample.root_motion.unwrap();
    assert!((delta.translation.x - 1.25).abs() < 1e-5);
    assert!((delta.translation.y - 0.3125).abs() < 1e-5);

    extract.seek(0.25);
    let delta = extract.sample(&clip).root_motion.unwrap();
    assert!(delta.translation.x.abs() < 1e-5);
    assert!(delta.translation.y.abs() < 1e-5);
}

fn pose_rig() -> FittedRig {
    let mut rig = chain_rig(1.0);
    let parent_global = rig.rest_globals[UAL1_JOINT_COUNT - 1];
    let bone_global = Mat4::from_rotation_translation(Quat::IDENTITY, Vec3::new(0.0, 1.5, 0.0));
    let local = parent_global.inverse() * bone_global;
    let (_, rotation, translation) = local.to_scale_rotation_translation();
    rig.bones.push(BoneDefinition {
        name: "jaw".into(),
        parent: Some(UAL1_JOINT_COUNT as u32 - 1),
        rest_local: LocalTransform {
            translation,
            rotation,
            scale: Vec3::ONE,
        },
        landmark_vertices: Vec::new(),
    });
    rig.rest_globals.push(bone_global);
    rig.inverse_binds.push(bone_global.inverse());
    rig
}

fn unit(id: &str, bone: &str, rotation: Quat) -> PoseUnit {
    PoseUnit {
        id: id.into(),
        group: "test".into(),
        min: -1.0,
        max: 1.0,
        positive: vec![PoseChannel {
            bone: bone.into(),
            rotation,
        }],
        reverse: Vec::new(),
        translation: None,
    }
}

#[test]
fn face_layers_restore_only_masked_bones_and_leave_body_pose_alone() {
    let rig = pose_rig();
    let library = PoseLibrary {
        body: vec![unit("Bend", "spine_02", Quat::from_rotation_x(0.4))],
        face: vec![unit("Jaw", "jaw", Quat::from_rotation_x(-0.5))],
    };
    let body = BTreeMap::from([("Bend".to_string(), 1.0)]);
    let face = BTreeMap::from([("Jaw".to_string(), 1.0)]);
    let posed = evaluate_pose(&rig, &library, &body, &face).unwrap();
    assert!(posed.face.mask.contains(&(UAL1_JOINT_COUNT as u32)));
    assert!(
        posed.local[3]
            .rotation
            .angle_between(rig.bones[3].rest_local.rotation)
            > 0.1
    );
    assert!(
        posed.local[UAL1_JOINT_COUNT]
            .rotation
            .angle_between(rig.bones[UAL1_JOINT_COUNT].rest_local.rotation)
            > 0.1
    );
    let mut layer = posed.face;
    layer.set_values(BTreeMap::new());
    let restored = layer.evaluate().unwrap();
    assert!(
        restored[UAL1_JOINT_COUNT]
            .rotation
            .angle_between(rig.bones[UAL1_JOINT_COUNT].rest_local.rotation)
            < 1e-6
    );
    assert!((restored[3].rotation - posed.local[3].rotation).length() < 1e-5);
}

#[test]
fn expression_weight_layers_over_face_units() {
    let expression = PoseExpression {
        id: asset("test.core/expressions/smile"),
        name: "Smile".into(),
        description: String::new(),
        units: BTreeMap::from([("Jaw".to_string(), 0.5)]),
    };
    let base = BTreeMap::from([("Jaw".to_string(), 0.25)]);
    let layered = layered_face_values(&base, Some((&expression, 0.5)));
    assert!((layered["Jaw"] - 0.5).abs() < 1e-6);
    assert_eq!(base["Jaw"], 0.25);
}

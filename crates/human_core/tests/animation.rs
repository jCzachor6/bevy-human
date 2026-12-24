//! Focused math for native pose layering, clip adaptation, and root-motion playback.
use human_core::{
    AssetId, ContentDigest, Mat4, Quat, Vec3,
    animation::{
        AdaptedClip, ClipPlayback, ClipVariant, PoseChannel, PoseExpression, PoseLibrary, PoseUnit,
        RootMotionDelta, SourceClip, SourcePoseBone, SourceTrack, SourceTrackProperty, adapt_clip,
        clip_time, evaluate_pose, fitted_pose_channels, layered_face_values,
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
        let values = if dynamic_root && index == 0 {
            vec![0.0, 0.0, 0.0, 0.35, 0.0, 0.0]
        } else {
            vec![
                rest.translation.x,
                rest.translation.y,
                rest.translation.z,
                rest.translation.x,
                rest.translation.y,
                rest.translation.z,
            ]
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
    }
    SourceClip {
        id: asset("ual.core/animations/in_place/Test"),
        source_name: "Test".into(),
        variant: ClipVariant::InPlace,
        source_digest: profile.source_digest,
        duration: 1.0,
        tracks,
        holds: Vec::new(),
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

/// The upper and the lower bone of an arm or a leg.
fn limb(index: usize) -> bool {
    ["upperarm", "lowerarm", "thigh", "calf"]
        .iter()
        .any(|name| UAL1_JOINT_NAMES[index].starts_with(name))
}

/// The joints of the torso, the head and the feet.
fn upright(index: usize) -> bool {
    ["root", "pelvis", "spine", "neck", "Head", "foot", "ball"]
        .iter()
        .any(|name| UAL1_JOINT_NAMES[index].starts_with(name))
}

/// Different source/target rest axes expose errors hidden by an identity-axis rig.
fn oriented_rigs() -> (Ual1Profile, FittedRig) {
    let mut source = chain_profile(1.0);
    let mut target = chain_rig(0.7);
    source.source_armature_rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for index in 0..UAL1_JOINT_COUNT {
        // The bones of a limb lie along the Y axes of their frames, and only the roll differs.
        let tilt = if limb(index) { 0.0 } else { index as f32 };
        let source_rotation =
            Quat::from_rotation_z(tilt * 0.07) * Quat::from_rotation_y(index as f32 * 0.13);
        // A fit keeps the frames of the library where both rest poses are the same.
        let target_rotation = if upright(index) {
            source_rotation
        } else {
            Quat::from_rotation_x(tilt * -0.11) * Quat::from_rotation_y(index as f32 * 0.19)
        };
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
            // The arms keep their direction, so they do not ask for a turn of the shoulder.
            let end = match track.joint {
                7 | 31 => rest * delta,
                8 | 32 => delta.inverse() * rest,
                _ => rest,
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
fn arm_motion_keeps_the_way_of_each_bone_and_the_turn_of_each_hand() {
    let (source, target) = oriented_rigs();
    let globals = |rotation: &dyn Fn(usize) -> Quat, first: Quat| {
        let mut globals = vec![Quat::IDENTITY; UAL1_JOINT_COUNT];
        for index in 0..UAL1_JOINT_COUNT {
            let parent = UAL1_JOINT_PARENTS[index].map_or(first, |parent| globals[parent as usize]);
            globals[index] = (parent * rotation(index)).normalize();
        }
        globals
    };
    for driven in [8, 9, 10, 32, 33, 34] {
        let turn = Quat::from_axis_angle(Vec3::new(0.3, 0.8, -0.4).normalize(), 0.9);
        let moved = |index: usize, sample: usize| {
            let rest = source.source_rest_local[index].rotation;
            if index == driven && sample == 1 {
                rest * turn
            } else {
                rest
            }
        };
        let mut clip = clip_for(&source, false);
        for track in &mut clip.tracks {
            if track.property == SourceTrackProperty::Rotation {
                let key = |sample| moved(track.joint, sample).to_array();
                track.values = [key(0), key(1)].concat();
            }
        }
        let adapted = adapt_clip(&source, &clip, &target).unwrap();
        // An arm that turns this far within one key gets samples between both.
        let ends = [adapted.samples.first(), adapted.samples.last()];
        for (sample, local) in ends.into_iter().flatten().enumerate() {
            let expected = globals(
                &|index| moved(index, sample),
                source.source_armature_rotation,
            );
            let actual = globals(&|index| local[index].rotation, Quat::IDENTITY);
            for index in 0..UAL1_JOINT_COUNT {
                let name = UAL1_JOINT_NAMES[index];
                let [expected, actual] = [expected[index], actual[index]];
                if limb(index) {
                    // An elbow is a hinge, so the bones roll. The legs are solved for the feet.
                    let ways = [expected * Vec3::Y, actual * Vec3::Y];
                    let arm = name.contains("arm");
                    assert!(!arm || ways[0].distance(ways[1]) < 1e-3, "{name} {ways:?}");
                } else if !name.starts_with("clavicle") {
                    // The torso, the head, the hands with each finger, and the feet.
                    assert!(expected.dot(actual).abs() > 1.0 - 1e-6, "{driven} {name}");
                }
                if index != 1 {
                    let rest = target.bones[index].rest_local.translation;
                    assert!(local[index].translation.distance(rest) < 1e-5, "{name}");
                }
            }
        }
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
        holds: Vec::new(),
    }
}

#[test]
fn playback_discontinuities_exclude_loops_and_pauses() {
    let clip = playback_clip();
    let mut playback = ClipPlayback::default();
    let start = playback.discontinuity();
    playback.advance(&clip, clip.duration * 2.5);
    playback.paused = true;
    playback.advance(&clip, 0.1);
    playback.set_root_motion(RootMotion::InPlace);
    assert_eq!(playback.discontinuity(), start);
    playback.seek_in(&clip, playback.time);
    assert_eq!(playback.discontinuity(), start + 1);
    playback.set_root_motion(RootMotion::Extract);
    assert_eq!(playback.discontinuity(), start + 2);
    playback.set_clip(&clip);
    assert_eq!(playback.discontinuity(), start + 3);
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

#[test]
fn very_large_times_and_speeds_advance_without_a_loop_and_stay_finite() {
    let clip = playback_clip();
    // The recipe contract accepts each of these values.
    let cases = [
        (1e9f32, 1.0f32),
        (0.0, 1e12),
        (0.0, f32::MAX),
        (0.0, f32::INFINITY),
    ];
    for (time, speed) in cases {
        for policy in [
            RootMotion::InPlace,
            RootMotion::Preserve,
            RootMotion::Extract,
        ] {
            let mut playback = ClipPlayback::new(time, speed, true, false, policy);
            for _ in 0..200 {
                let sample = playback.advance(&clip, 1.0 / 60.0);
                assert!(
                    sample.local.iter().all(|local| local.is_valid()),
                    "time {time} speed {speed} {policy:?} gave an invalid transform"
                );
                if let Some(delta) = sample.root_motion {
                    assert!(delta.translation.is_finite() && delta.rotation.is_finite());
                }
                if speed.is_finite() {
                    assert!((0.0..clip.duration).contains(&playback.time));
                }
            }
        }
    }
    // A clip that stops at its end has the same limits.
    let mut once = ClipPlayback::new(1e9, f32::MAX, false, false, RootMotion::Preserve);
    assert!(once.advance(&clip, 1.0).local[0].is_valid());
    assert_eq!(once.time, clip.duration);
}

#[test]
fn one_long_step_accumulates_the_same_root_motion_as_single_cycles() {
    let mut clip = playback_clip();
    clip.samples[1][0].rotation = Quat::from_rotation_y(0.3);
    for policy in [RootMotion::Preserve, RootMotion::Extract] {
        let mut stepped = ClipPlayback::new(0.0, 1.0, true, false, policy);
        for _ in 0..13 {
            stepped.advance(&clip, 0.25);
        }
        let stepped = stepped.sample(&clip);
        let mut single = ClipPlayback::new(0.0, 1.0, true, false, policy);
        let single = single.advance(&clip, 3.25);
        let (a, b) = (stepped.local[0], single.local[0]);
        assert!((a.translation - b.translation).length() < 1e-4);
        assert!(a.rotation.angle_between(b.rotation) < 1e-4);
        match (stepped.root_motion, single.root_motion) {
            (Some(a), Some(b)) => {
                assert!((b.translation.x - 3.25).abs() < 1e-4);
                assert!((a.translation - b.translation).length() < 1e-4);
                assert!(a.rotation.angle_between(b.rotation) < 1e-4);
                assert!((b.rotation.angle_between(Quat::IDENTITY) - 0.975).abs() < 1e-3);
            }
            (None, None) => assert!((b.translation.x - 3.25).abs() < 1e-4),
            _ => panic!("root-motion policies disagree"),
        }
    }
}

#[test]
fn a_seek_or_start_after_the_clip_end_stays_in_the_clip_without_a_root_jump() {
    let clip = playback_clip();
    let mut looping = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    looping.seek_in(&clip, 3.25);
    assert!((looping.time - 0.25).abs() < 1e-6);
    let delta = looping.sample(&clip).root_motion.unwrap();
    assert!(delta.translation.length() < 1e-6, "seek emitted {delta:?}");
    let delta = looping.advance(&clip, 0.5).root_motion.unwrap();
    assert!((delta.translation.x - 0.5).abs() < 1e-5, "{delta:?}");

    // A recipe start time is installed through `set_clip`.
    let mut started = ClipPlayback::new(3.25, 1.0, true, false, RootMotion::Preserve);
    started.set_clip(&clip);
    let sample = started.advance(&clip, 0.25);
    assert!(
        (sample.local[0].translation.x - 0.5).abs() < 1e-5,
        "start time added whole cycles: {:?}",
        sample.local[0].translation
    );

    let mut once = ClipPlayback::new(0.0, 1.0, false, false, RootMotion::Extract);
    once.seek_in(&clip, 3.25);
    assert_eq!(once.time, clip.duration);
    assert!(once.sample(&clip).root_motion.unwrap().translation.length() < 1e-6);

    for time in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -2.0] {
        looping.seek_in(&clip, time);
        assert_eq!(looping.time, 0.0);
        looping.seek(time);
        assert_eq!(looping.time, 0.0);
    }
    assert_eq!(clip_time(1e300, 1.0, false), 1.0);
    assert!((0.0..1.0).contains(&clip_time(1e300, 1.0, true)));
    assert_eq!(clip_time(2.0, 1.0, true), 0.0);
    assert_eq!(clip_time(5.0, 0.0, true), 0.0);
}

/// The clip of `one_long_step_accumulates_the_same_root_motion_as_single_cycles`: the root
/// moves one metre in a second and turns by 0.3 rad around Y in each loop.
fn turning_clip() -> AdaptedClip {
    let mut clip = playback_clip();
    clip.samples[1][0].rotation = Quat::from_rotation_y(0.3);
    clip
}

/// The two rotations are equal, up to the sign of the quaternion. The `angle_between` of
/// a quaternion is not exact near zero, so it cannot test a tolerance of this size.
fn same_turn(a: Quat, b: Quat, tolerance: f32) -> bool {
    (a - b).length() < tolerance || (a + b).length() < tolerance
}

/// A character controller that applies each step once, as the documentation says.
struct Controller {
    translation: Vec3,
    rotation: Quat,
}

impl Controller {
    fn start() -> Self {
        Self {
            translation: Vec3::new(2.0, 0.5, -3.0),
            rotation: Quat::from_rotation_y(0.7) * Quat::from_rotation_x(0.2),
        }
    }

    fn apply(&mut self, step: RootMotionDelta) {
        self.translation += self.rotation * step.translation;
        self.rotation = (self.rotation * step.rotation).normalize();
    }

    /// The transform of the same start with an offset, as a host applies it to a stored origin.
    fn at_offset(&self, offset: RootMotionDelta) -> (Vec3, Quat) {
        (
            self.translation + self.rotation * offset.translation,
            (self.rotation * offset.rotation).normalize(),
        )
    }
}

/// Run `ticks` and compare the composed steps with the offset of each tick. Return the longest
/// step in metres and the largest turn of a step in radians.
fn assert_steps_compose(
    playback: &mut ClipPlayback,
    clip: &AdaptedClip,
    delta_seconds: &[f32],
) -> (f32, f32) {
    let start = Controller::start();
    let mut controller = Controller::start();
    let mut longest = 0.0f32;
    let mut sharpest = 0.0f32;
    // The offset before the first tick belongs to the start of the controller.
    let first = playback.sample(clip).root_motion.unwrap();
    assert!(
        first.is_identity(),
        "the offset does not start at zero: {first:?}"
    );
    for (tick, delta) in delta_seconds.iter().enumerate() {
        let sample = playback.advance(clip, *delta);
        let offset = sample.root_motion.expect("extract gives an offset");
        let step = sample.step.expect("extract gives a step");
        assert!(step.translation.is_finite() && step.rotation.is_finite());
        controller.apply(step);
        let (translation, rotation) = start.at_offset(offset);
        assert!(
            (controller.translation - translation).length() < 1e-3,
            "tick {tick}: steps give {:?}, the offset gives {translation:?}",
            controller.translation
        );
        assert!(
            same_turn(controller.rotation, rotation, 1e-4),
            "tick {tick}: the turn of the steps differs from the offset"
        );
        if *delta == 0.0 {
            assert!(step.is_identity(), "tick {tick} did not move: {step:?}");
        }
        longest = longest.max(step.translation.length());
        sharpest = sharpest.max(step.rotation.angle_between(Quat::IDENTITY));
    }
    (longest, sharpest)
}

#[test]
fn the_steps_of_consecutive_ticks_compose_to_the_offset_across_loops() {
    for clip in [playback_clip(), turning_clip()] {
        // 200 ticks are three loops and a third of a clip that lasts one second.
        let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
        let ticks = vec![1.0f32 / 60.0; 200];
        let (longest, sharpest) = assert_steps_compose(&mut playback, &clip, &ticks);
        // The clip moves 1.03 m/s and turns 0.3 rad a second, so a tick is far from a jump.
        assert!(longest < 0.03, "a step of {longest} m is a jump");
        assert!(sharpest < 0.02, "a step of {sharpest} rad is a jump");

        // The first tick of a fresh playback moves from the origin: step and offset are equal.
        let mut fresh = ClipPlayback::new(0.25, 1.0, true, false, RootMotion::Extract);
        let sample = fresh.advance(&clip, 0.1);
        let (offset, step) = (sample.root_motion.unwrap(), sample.step.unwrap());
        assert!((offset.translation - step.translation).length() < 1e-6);
        assert!(same_turn(offset.rotation, step.rotation, 1e-6));
        assert!((step.translation.x - 0.1).abs() < 1e-5);
    }
}

#[test]
fn uneven_ticks_zero_ticks_and_ticks_longer_than_the_clip_compose_to_the_offset() {
    let uneven = [
        0.0f32, 0.013, 0.4, 1.7, 0.0, 0.25, 3.0, 0.07, 0.999, 1.0, 0.001, 2.5, 0.0, 0.5, 0.5,
    ];
    for clip in [playback_clip(), turning_clip()] {
        for time in [0.0, 0.6] {
            let mut playback = ClipPlayback::new(time, 1.0, true, false, RootMotion::Extract);
            assert_steps_compose(&mut playback, &clip, &uneven);
        }
        // A faster playback and one that stops at the clip end.
        let mut fast = ClipPlayback::new(0.0, 2.5, true, false, RootMotion::Extract);
        assert_steps_compose(&mut fast, &clip, &uneven);
        let mut once = ClipPlayback::new(0.0, 1.0, false, false, RootMotion::Extract);
        assert_steps_compose(&mut once, &clip, &uneven);
        assert_eq!(once.time, clip.duration);
        // At its end the clip does not move any more.
        let sample = once.advance(&clip, 0.5);
        assert!(sample.step.unwrap().is_identity());
    }
}

#[test]
fn a_paused_advance_gives_an_identity_step_and_leaves_the_offset() {
    let clip = turning_clip();
    let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    for _ in 0..70 {
        playback.advance(&clip, 1.0 / 60.0);
    }
    let before = playback.sample(&clip).root_motion.unwrap();
    assert!(before.translation.length() > 1.0);
    playback.paused = true;
    for delta in [1.0 / 60.0, 1.0, 0.0] {
        let sample = playback.advance(&clip, delta);
        assert_eq!(sample.step, Some(RootMotionDelta::default()));
        assert_eq!(sample.root_motion, Some(before));
    }
    // A time that the host wrote while paused is no step. Nothing moved at that time.
    playback.time = 0.5;
    let sample = playback.advance(&clip, 1.0 / 60.0);
    assert_eq!(sample.step, Some(RootMotionDelta::default()));
    playback.paused = false;
    let sample = playback.advance(&clip, 1.0 / 60.0);
    let step = sample.step.unwrap();
    assert!(
        step.translation.length() < 0.03,
        "the first tick after the pause moved by {step:?}"
    );
}

#[test]
fn sample_reports_the_motion_since_the_last_advance_and_changes_nothing() {
    let clip = playback_clip();
    let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    let moved = playback.advance(&clip, 0.25).step.unwrap();
    assert!((moved.translation.x - 0.25).abs() < 1e-5);
    for _ in 0..2 {
        let sample = playback.sample(&clip);
        assert_eq!(sample.step, Some(RootMotionDelta::default()));
        assert!((sample.root_motion.unwrap().translation.x - 0.25).abs() < 1e-5);
    }
    // A time written by the host is not a reset: the next step holds the jump.
    playback.time = 0.75;
    let jump = playback.sample(&clip).step.unwrap();
    assert!((jump.translation.x - 0.5).abs() < 1e-5, "{jump:?}");
    assert!((playback.sample(&clip).step.unwrap().translation.x - 0.5).abs() < 1e-5);
    let advanced = playback.advance(&clip, 0.0).step.unwrap();
    assert!((advanced.translation.x - 0.5).abs() < 1e-5);
    assert!(playback.sample(&clip).step.unwrap().is_identity());
}

/// How the playback is reset: each kind moves the baseline.
#[derive(Clone, Copy, Debug)]
enum Reset {
    Seek,
    SeekToStart,
    SetClip,
    SwitchPolicy,
    RootMotion,
}

fn reset(playback: &mut ClipPlayback, kind: Reset, clip: &AdaptedClip, other: &AdaptedClip) {
    match kind {
        Reset::Seek => playback.seek_in(clip, 0.8),
        Reset::SeekToStart => playback.seek(0.0),
        Reset::SetClip => playback.set_clip(other),
        Reset::SwitchPolicy => {
            playback.set_root_motion(RootMotion::Preserve);
            playback.set_root_motion(RootMotion::Extract);
        }
        Reset::RootMotion => playback.reset_root_motion(),
    }
}

#[test]
fn a_reset_restarts_the_offset_and_never_puts_the_old_offset_into_a_step() {
    let clip = turning_clip();
    let mut other = turning_clip();
    other.id = asset("ual.core/animations/root_motion/Other");
    for sample in &mut other.samples {
        sample[0].translation += Vec3::new(5.0, 0.0, 0.0);
    }
    other.samples[1][0].translation.x += 1.0;
    for kind in [
        Reset::Seek,
        Reset::SeekToStart,
        Reset::SetClip,
        Reset::SwitchPolicy,
        Reset::RootMotion,
    ] {
        let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
        // The offset has three loops and more than three metres before the reset.
        for _ in 0..200 {
            playback.advance(&clip, 1.0 / 60.0);
        }
        assert!(playback.sample(&clip).root_motion.unwrap().translation.x > 3.0);
        reset(&mut playback, kind, &clip, &other);
        let clip_now = if matches!(kind, Reset::SetClip) {
            &other
        } else {
            &clip
        };

        let sample = playback.sample(clip_now);
        assert!(sample.step.unwrap().is_identity(), "{kind:?}: {sample:?}");
        assert!(sample.root_motion.unwrap().is_identity(), "{kind:?}");
        // A reset never emits a step, also not on a paused advance.
        playback.paused = true;
        let paused = playback.advance(clip_now, 1.0 / 60.0);
        assert_eq!(paused.step, Some(RootMotionDelta::default()), "{kind:?}");
        playback.paused = false;

        // From here the steps are measured from the new baseline, and no tick is a jump.
        let ticks = vec![1.0f32 / 60.0; 150];
        let (longest, sharpest) = assert_steps_compose(&mut playback, clip_now, &ticks);
        let speed = if matches!(kind, Reset::SetClip) {
            2.1
        } else {
            1.03
        };
        assert!(
            longest < speed / 60.0 * 1.5,
            "{kind:?}: a step of {longest} m after the reset"
        );
        assert!(sharpest < 0.02, "{kind:?}: a turn of {sharpest} rad");
    }
}

#[test]
fn a_reset_before_any_clip_time_passed_gives_no_motion_in_the_next_tick() {
    let clip = playback_clip();
    let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    playback.advance(&clip, 0.4);
    playback.reset_root_motion();
    for delta in [0.0f32, 0.0] {
        let sample = playback.advance(&clip, delta);
        assert!(sample.step.unwrap().is_identity());
        assert!(sample.root_motion.unwrap().is_identity());
    }
    let sample = playback.advance(&clip, 0.1);
    assert!((sample.step.unwrap().translation.x - 0.1).abs() < 1e-5);
    // The clip time stays: a reset is not a seek.
    assert!((playback.time - 0.5).abs() < 1e-6);
}

#[test]
fn reset_root_motion_restarts_the_offset_and_keeps_the_pose_of_the_rig_root() {
    let clip = playback_clip();
    let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    playback.advance(&clip, 0.6);
    let pose = playback.sample(&clip).local[0];
    let marks = playback.discontinuity();
    playback.reset_root_motion();
    assert_eq!(playback.discontinuity(), marks + 1);
    assert!((playback.time - 0.6).abs() < 1e-6);
    let sample = playback.sample(&clip);
    assert_eq!(sample.local[0].translation, pose.translation);
    assert!(sample.root_motion.unwrap().is_identity());
    // The walk goes on from the same pose, and the offset counts from the reset.
    let sample = playback.advance(&clip, 0.3);
    assert_eq!(sample.local[0].translation, pose.translation);
    assert!((sample.root_motion.unwrap().translation.x - 0.3).abs() < 1e-5);
    // A loop after the reset adds only the motion since the reset.
    let sample = playback.advance(&clip, 0.5);
    assert!((sample.root_motion.unwrap().translation.x - 0.8).abs() < 1e-5);
    assert!((sample.step.unwrap().translation.x - 0.5).abs() < 1e-5);
    assert_eq!(sample.local[0].translation, pose.translation);
    // A seek is different: the rig root goes to the clip root of the new time.
    playback.seek(0.6);
    assert!((playback.sample(&clip).local[0].translation.x - 0.6).abs() < 1e-5);

    // Without an offset there is nothing to restart, so the pose cannot move.
    for policy in [RootMotion::InPlace, RootMotion::Preserve] {
        let mut playback = ClipPlayback::new(0.0, 1.0, true, false, policy);
        playback.advance(&clip, 1.3);
        let pose = playback.sample(&clip).local[0];
        playback.reset_root_motion();
        let after = playback.sample(&clip).local[0];
        assert_eq!(after.translation, pose.translation, "{policy:?}");
        assert_eq!(after.rotation, pose.rotation, "{policy:?}");
    }
}

#[test]
fn in_place_and_preserve_give_no_step() {
    let clip = turning_clip();
    for policy in [RootMotion::InPlace, RootMotion::Preserve] {
        let mut playback = ClipPlayback::new(0.0, 1.0, true, false, policy);
        for _ in 0..150 {
            let sample = playback.advance(&clip, 1.0 / 60.0);
            assert!(sample.root_motion.is_none() && sample.step.is_none());
        }
        let sample = playback.sample(&clip);
        assert!(sample.root_motion.is_none() && sample.step.is_none());
        playback.reset_root_motion();
        assert!(playback.advance(&clip, 0.1).step.is_none());
    }
    // The step exists exactly when the offset exists, also for extreme values.
    for (time, speed) in [
        (1e9f32, 1.0f32),
        (0.0, 1e12),
        (0.0, f32::MAX),
        (0.0, f32::INFINITY),
    ] {
        for policy in [
            RootMotion::InPlace,
            RootMotion::Preserve,
            RootMotion::Extract,
        ] {
            let mut playback = ClipPlayback::new(time, speed, true, false, policy);
            for _ in 0..50 {
                let sample = playback.advance(&clip, 1.0 / 60.0);
                assert_eq!(sample.step.is_some(), sample.root_motion.is_some());
                if let Some(step) = sample.step {
                    assert!(step.translation.is_finite() && step.rotation.is_finite());
                    assert!(step.rotation.is_normalized());
                }
            }
        }
    }
}

#[test]
fn steps_stay_smooth_after_a_million_loops() {
    // The offset is a million metres here, where a single-precision value moves in steps of
    // 6 cm. A step of a tick is 1.7 cm, so it must not come from that value.
    let clip = playback_clip();
    let mut playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    let jump = playback.advance(&clip, 1.0e6);
    assert!(jump.root_motion.unwrap().translation.x > 9.0e5);
    let expected = 1.0f32 / 60.0;
    for tick in 0..120 {
        let step = playback.advance(&clip, 1.0 / 60.0).step.unwrap();
        // A tick that wraps the loop adds a whole cycle to a number of a million metres.
        let wraps = (tick + 1) % 60 == 0;
        if !wraps {
            assert!(
                (step.translation.x - expected).abs() < 1e-3,
                "tick {tick}: the step is {}",
                step.translation.x
            );
        }
    }
}

#[test]
fn a_static_source_offset_from_the_rest_pose_moves_the_joint_by_its_scaled_difference() {
    let source = chain_profile(1.0);
    let target = chain_rig(0.7);
    let mut clip = clip_for(&source, false);
    let offset = Vec3::new(0.02, -0.3, 0.05);
    let seated = source.source_rest_local[1].translation + offset;
    for track in &mut clip.tracks {
        if track.joint == 1 && track.property == SourceTrackProperty::Translation {
            track.values = [seated.to_array(), seated.to_array()].concat();
        }
    }
    let adapted = adapt_clip(&source, &clip, &target).unwrap();
    for sample in &adapted.samples {
        let moved = sample[1].translation - target.bones[1].rest_local.translation;
        assert!(
            (moved - offset * 0.7).length() < 1e-5,
            "the constant pelvis offset was not transferred: {moved:?}"
        );
        for index in (0..UAL1_JOINT_COUNT).filter(|index| *index != 1) {
            assert!(
                (sample[index].translation - target.bones[index].rest_local.translation).length()
                    < 1e-5,
                "joint {index} changed its fitted length"
            );
        }
    }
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
            translation: Vec3::ZERO,
            scale: Vec3::ONE,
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
        half: BTreeMap::new(),
    };
    let base = BTreeMap::from([("Jaw".to_string(), 0.25)]);
    let layered = layered_face_values(&base, Some((&expression, 0.5)));
    assert!((layered["Jaw"] - 0.5).abs() < 1e-6);
    assert_eq!(base["Jaw"], 0.25);
}

#[test]
fn an_expression_passes_through_its_own_half() {
    let units = |list: &[(&str, f32)]| list.iter().map(|(id, v)| (id.to_string(), *v)).collect();
    let smile = PoseExpression {
        id: asset("test.core/expressions/smile"),
        name: "Smile".into(),
        description: String::new(),
        units: units(&[("Corners", 1.0), ("Lips", 0.8)]),
        half: units(&[("Corners", 0.6)]),
    };
    for (weight, corners, lips) in [
        (0.0, 0.0, 0.0),
        (0.25, 0.3, 0.0),
        (0.5, 0.6, 0.0),
        (0.75, 0.8, 0.4),
        (1.0, 1.0, 0.8),
    ] {
        let values = smile.at(weight);
        assert!((values["Corners"] - corners).abs() < 1e-6, "{weight}");
        assert!((values["Lips"] - lips).abs() < 1e-6, "{weight}");
    }
}

/// A joint of the face moves along the axes of the model, in any frame of its parent, and gets longer
/// along them. The joints of two units add up.
#[test]
fn a_face_unit_moves_and_stretches_its_joint_in_model_space() {
    let rig = pose_rig();
    let jaw = UAL1_JOINT_COUNT;
    let way = Vec3::new(0.004, -0.002, 0.001);
    let mut pull = unit("Pull", "jaw", Quat::IDENTITY);
    pull.positive[0].translation = way;
    pull.positive[0].scale = Vec3::new(1.2, 0.8, 1.0);
    let mut lift = unit("Lift", "jaw", Quat::IDENTITY);
    lift.positive[0].translation = Vec3::Y * 0.003;
    let library = PoseLibrary {
        body: Vec::new(),
        face: vec![pull, lift],
    };
    let at = |pull: f32, lift: f32| {
        let values = BTreeMap::from([("Pull".into(), pull), ("Lift".into(), lift)]);
        let pose = evaluate_pose(&rig, &library, &BTreeMap::new(), &values).unwrap();
        let globals = rig.globals(&pose.local);
        assert!(pose.local[jaw].is_valid());
        let own = globals[jaw] * rig.inverse_binds[jaw];
        let rest = rig.rest_globals[jaw].transform_point3(Vec3::ZERO);
        (own.transform_point3(rest) - rest, own)
    };
    let close = |a: Vec3, b: Vec3| a.distance(b) < 1e-6;
    assert!(close(at(1.0, 0.0).0, way));
    assert!(close(at(0.5, 1.0).0, way * 0.5 + Vec3::Y * 0.003));
    // A negative value has channels of its own, and this unit has none.
    assert!(close(at(-1.0, 0.0).0, Vec3::ZERO));
    let (_, own) = at(1.0, 0.0);
    for (axis, size) in [(Vec3::X, 1.2), (Vec3::Y, 0.8), (Vec3::Z, 1.0)] {
        assert!(close(own.transform_vector3(axis), axis * size));
    }
}

/// Equal within single precision. An angle from `acos` is too coarse near zero.
fn same_rotation(a: Quat, b: Quat) -> bool {
    a.dot(b).abs() > 1.0 - 1e-5
}

/// Global rotation of each bone for a set of local transforms.
fn global_rotations(rig: &FittedRig, local: &[LocalTransform]) -> Vec<Quat> {
    let mut global: Vec<Quat> = Vec::with_capacity(local.len());
    for (index, bone) in rig.bones.iter().enumerate() {
        let parent = bone
            .parent
            .map(|parent| global[parent as usize])
            .unwrap_or(Quat::IDENTITY);
        global.push((parent * local[index].rotation).normalize());
    }
    global
}

#[test]
fn a_pose_channel_turns_its_bone_in_model_space_for_any_fitted_rest_frame() {
    // The fitted rest frames are not aligned with the model axes.
    let (_, rig) = oriented_rigs();
    let rest = global_rotations(
        &rig,
        &rig.bones
            .iter()
            .map(|bone| bone.rest_local)
            .collect::<Vec<_>>(),
    );
    let bend = Quat::from_axis_angle(Vec3::new(0.2, -0.3, 0.9).normalize(), 0.8);
    let curl = Quat::from_rotation_x(0.5);
    let library = PoseLibrary {
        body: vec![
            unit("Bend", "lowerarm_l", bend),
            unit("Curl", "hand_l", curl),
        ],
        face: Vec::new(),
    };
    let lower = UAL1_JOINT_NAMES
        .iter()
        .position(|name| *name == "lowerarm_l")
        .unwrap();
    let hand = UAL1_JOINT_NAMES
        .iter()
        .position(|name| *name == "hand_l")
        .unwrap();
    assert_eq!(UAL1_JOINT_PARENTS[hand], Some(lower as u32));

    let values = BTreeMap::from([("Bend".to_string(), 1.0), ("Curl".to_string(), 1.0)]);
    let posed = evaluate_pose(&rig, &library, &values, &BTreeMap::new()).unwrap();
    let global = global_rotations(&rig, &posed.local);
    assert!(
        same_rotation(global[lower], bend * rest[lower]),
        "the channel was not applied in model space"
    );
    // A child channel is relative to the fitted parent, also in model space.
    assert!(same_rotation(global[hand], bend * curl * rest[hand]));
    // A bone above the posed bone does not move.
    assert!(same_rotation(global[lower - 1], rest[lower - 1]));

    // A partial value turns the bone about the same model axis.
    let half = BTreeMap::from([("Bend".to_string(), 0.5)]);
    let posed = evaluate_pose(&rig, &library, &half, &BTreeMap::new()).unwrap();
    let global = global_rotations(&rig, &posed.local);
    let expected = Quat::from_axis_angle(Vec3::new(0.2, -0.3, 0.9).normalize(), 0.4);
    assert!(same_rotation(global[lower], expected * rest[lower]));
    // The test must be able to fail: the frames differ from the model axes.
    assert!(!same_rotation(rest[lower] * bend, bend * rest[lower]));
}

fn pose_skeleton() -> Vec<SourcePoseBone> {
    let rows = [
        ("root", None),
        ("spine05", Some("root")),
        ("spine04", Some("spine05")),
        ("spine03", Some("spine04")),
        ("spine02", Some("spine03")),
        ("spine01", Some("spine02")),
        ("neck01", Some("spine01")),
        ("neck02", Some("neck01")),
        ("neck03", Some("neck02")),
        ("head", Some("neck03")),
        ("jaw", Some("head")),
        ("breast.L", Some("spine01")),
        ("clavicle.L", Some("spine01")),
        ("shoulder01.L", Some("clavicle.L")),
        ("upperarm01.L", Some("shoulder01.L")),
        ("upperarm02.L", Some("upperarm01.L")),
        ("lowerarm01.L", Some("upperarm02.L")),
        ("lowerarm02.L", Some("lowerarm01.L")),
        ("wrist.L", Some("lowerarm02.L")),
        ("metacarpal1.L", Some("wrist.L")),
        ("finger2-1.L", Some("metacarpal1.L")),
        ("finger2-2.L", Some("finger2-1.L")),
    ];
    rows.iter()
        .map(|(name, parent)| SourcePoseBone {
            name: (*name).into(),
            parent: parent
                .map(|parent| rows.iter().position(|(other, _)| *other == parent).unwrap() as u32),
        })
        .collect()
}

fn channels_for(rotations: &[(&str, Quat)]) -> BTreeMap<String, Quat> {
    let rotations = rotations
        .iter()
        .map(|(name, rotation)| ((*name).to_string(), *rotation))
        .collect();
    fitted_pose_channels(&pose_skeleton(), &rotations)
        .unwrap()
        .into_iter()
        .map(|channel| (channel.bone, channel.rotation))
        .collect()
}

fn assert_channels(actual: &BTreeMap<String, Quat>, expected: &[(&str, Quat)]) {
    assert_eq!(
        actual.keys().map(String::as_str).collect::<Vec<_>>(),
        expected.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    for (name, rotation) in expected {
        assert!(
            same_rotation(actual[*name], *rotation),
            "{name}: {:?} != {rotation:?}",
            actual[*name]
        );
    }
}

#[test]
fn source_rotations_without_their_own_fitted_bone_go_to_the_next_fitted_bone() {
    let a = Quat::from_rotation_z(0.6);
    let b = Quat::from_rotation_x(-0.4);
    let c = Quat::from_rotation_y(0.3);

    // The shoulder segment has no fitted bone. The upper arm takes both rotations.
    let channels = channels_for(&[("shoulder01.L", a), ("upperarm01.L", b)]);
    assert_channels(&channels, &[("upperarm_l", a * b)]);

    // A twist segment turns the next fitted bone, not the bone it belongs to.
    let channels = channels_for(&[("upperarm02.L", c)]);
    assert_channels(&channels, &[("lowerarm_l", c)]);

    // A metacarpal turns its finger. The hand and the other bones stay at rest.
    let channels = channels_for(&[("metacarpal1.L", a), ("finger2-1.L", b)]);
    assert_channels(&channels, &[("index_01_l", a * b)]);

    // Each neck segment counts: the head keeps the full source turn.
    let channels = channels_for(&[("neck01", a), ("neck02", b), ("head", c)]);
    assert_channels(&channels, &[("Head", b * c), ("neck_01", a)]);

    // A supplementary bone keeps its own rotation below a posed fitted bone.
    let channels = channels_for(&[("head", a), ("jaw", b)]);
    assert_channels(&channels, &[("Head", a), ("jaw", b)]);

    // The top spine segment has no fitted bone. Each bone below it takes its rotation.
    let channels = channels_for(&[("spine01", c)]);
    assert_channels(
        &channels,
        &[("breast.L", c), ("clavicle_l", c), ("neck_01", c)],
    );

    // The source root is the pelvis. The UAL motion root stays at rest.
    let channels = channels_for(&[("root", a), ("spine05", b)]);
    assert_channels(&channels, &[("pelvis", a), ("spine_01", b)]);

    assert!(
        fitted_pose_channels(
            &pose_skeleton(),
            &BTreeMap::from([("absent".to_string(), a)])
        )
        .is_err()
    );
}

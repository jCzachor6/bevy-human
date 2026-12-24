//! The gait speed of an adapted root-motion clip and the blend of two poses.
use human_core::{
    AssetId, ContentDigest, Quat, Vec3,
    animation::{AdaptedClip, ClipVariant, blend_poses},
    rig::{LocalTransform, UAL1_JOINT_COUNT},
};

/// A clip whose root joint moves by `offsets` at the times `0, duration / n, .. duration`.
fn clip(duration: f32, offsets: &[Vec3]) -> AdaptedClip {
    let last = (offsets.len() - 1).max(1) as f32;
    let times: Vec<f32> = (0..offsets.len())
        .map(|index| duration * index as f32 / last)
        .collect();
    let samples = offsets
        .iter()
        .map(|offset| {
            let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
            local[0].translation = *offset;
            local
        })
        .collect();
    AdaptedClip {
        id: AssetId::new("ual.core/animations/root_motion/Test").unwrap(),
        source_name: "Test".into(),
        variant: ClipVariant::RootMotion,
        source_digest: ContentDigest::of(b"source"),
        rig_signature: ContentDigest::of(b"rig"),
        adapter_version: 1,
        duration,
        times,
        samples,
        rest_root: LocalTransform::default(),
        holds: Vec::new(),
    }
}

#[test]
fn the_gait_speed_is_the_distance_of_a_cycle_over_its_duration() {
    // 1.5 m in 2 s on the ground; the rise of the root is not part of the distance.
    let walk = clip(
        2.0,
        &[
            Vec3::new(0.0, 0.9, 0.0),
            Vec3::new(0.0, 1.0, 0.8),
            Vec3::new(0.0, 0.9, 1.5),
        ],
    );
    assert!((walk.cycle_distance() - 1.5).abs() < 1e-5);
    assert!((walk.gait_speed().unwrap() - 0.75).abs() < 1e-5);
}

#[test]
fn the_gait_speed_counts_a_sideways_cycle_and_ignores_the_start() {
    // The distance is the offset between the ends, wherever the root starts.
    let strafe = clip(
        0.5,
        &[
            Vec3::new(1.0, 0.0, 4.0),
            Vec3::new(0.0, 0.0, 4.0),
            Vec3::new(-2.0, 0.0, 4.0),
        ],
    );
    assert!((strafe.gait_speed().unwrap() - 6.0).abs() < 1e-5);
}

#[test]
fn a_clip_that_stays_has_no_gait_speed() {
    let idle = clip(2.0, &[Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)]);
    assert_eq!(idle.gait_speed(), None);
    let empty = clip(0.0, &[Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)]);
    assert_eq!(empty.gait_speed(), None);
}

#[test]
fn a_blend_follows_the_weight_and_takes_the_short_arc() {
    let mut a = vec![LocalTransform::default(); 3];
    let mut b = a.clone();
    a[0].translation = Vec3::ZERO;
    b[0].translation = Vec3::new(2.0, 0.0, 0.0);
    a[1].rotation = Quat::from_rotation_y(0.0);
    b[1].rotation = Quat::from_rotation_y(1.0);
    // The same turn as `b[1]`, with the other sign.
    b[2].rotation = -Quat::from_rotation_y(0.2);
    let half = blend_poses(&a, &b, 0.5);
    assert_eq!(half.len(), 3);
    assert!((half[0].translation.x - 1.0).abs() < 1e-6);
    assert!((half[1].rotation.angle_between(Quat::from_rotation_y(0.5))).abs() < 1e-5);
    assert!(half[2].rotation.angle_between(Quat::from_rotation_y(0.1)) < 1e-5);
    assert_eq!(blend_poses(&a, &b, 0.0)[1].rotation, a[1].rotation);
    assert!(
        blend_poses(&a, &b, 1.0)[1]
            .rotation
            .angle_between(b[1].rotation)
            < 1e-6
    );
    // The weight is limited, and fewer joints in one pose give fewer joints.
    assert_eq!(blend_poses(&a, &b, 7.0)[0].translation, b[0].translation);
    assert_eq!(blend_poses(&a, &b[..2], f32::NAN).len(), 2);
}

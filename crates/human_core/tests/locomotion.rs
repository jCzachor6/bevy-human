//! The math of blended locomotion: the blend of many poses, the weights of the gaits and the
//! ways, the shared phase and the lead of a clip from its foot contacts. The clips are
//! synthetic, so the tests need no package.
use human_core::{
    AssetId, ContentDigest, Quat, Vec3,
    animation::{AdaptedClip, ClipVariant, blend_weighted},
    locomotion::{
        CourseShares, MIN_WEIGHT, MovingGait, QUICKEST_CYCLES, advance_phase, approach_weights,
        phase_rate, phase_time, speed_weights,
    },
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES},
};

fn index_of(name: &str) -> usize {
    UAL1_JOINT_NAMES
        .iter()
        .position(|candidate| *candidate == name)
        .unwrap()
}

/// A looping clip of `duration` seconds in which the feet rise and fall: `left(phase)` and
/// `right(phase)` give the height of each foot. The other joints stay at the identity, so the
/// height of a foot in the space of the clip root is its own translation.
fn stepping(duration: f32, left: impl Fn(f32) -> f32, right: impl Fn(f32) -> f32) -> AdaptedClip {
    let (left_foot, right_foot) = (index_of("foot_l"), index_of("foot_r"));
    let count = 200;
    let times: Vec<f32> = (0..=count)
        .map(|index| duration * index as f32 / count as f32)
        .collect();
    let samples = times
        .iter()
        .map(|time| {
            let phase = time / duration;
            let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
            local[left_foot].translation = Vec3::new(0.1, left(phase), 0.0);
            local[right_foot].translation = Vec3::new(-0.1, right(phase), 0.0);
            local
        })
        .collect();
    AdaptedClip {
        id: AssetId::new("test.core/animations/in_place/Step").unwrap(),
        source_name: "Step".into(),
        variant: ClipVariant::InPlace,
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

/// The distance of two phases on the circle.
fn apart(a: f32, b: f32) -> f32 {
    let difference = (a - b).rem_euclid(1.0);
    difference.min(1.0 - difference)
}

fn pose(translation: Vec3, rotation: Quat) -> Vec<LocalTransform> {
    vec![
        LocalTransform {
            translation,
            rotation,
            scale: Vec3::ONE,
        };
        2
    ]
}

#[test]
fn many_poses_blend_by_their_normalized_weights() {
    let a = pose(Vec3::ZERO, Quat::from_rotation_y(0.0));
    let b = pose(Vec3::new(3.0, 0.0, 0.0), Quat::from_rotation_y(0.6));
    let c = pose(Vec3::new(0.0, 6.0, 0.0), Quat::from_rotation_y(1.2));
    // Weights of 1, 1 and 1 are thirds; a zero, a negative and a NaN weight are left out.
    let blended = blend_weighted(&[
        (&a[..], 2.0),
        (&b[..], 2.0),
        (&c[..], 2.0),
        (&a[..], 0.0),
        (&c[..], -1.0),
        (&b[..], f32::NAN),
    ]);
    assert_eq!(blended.len(), 2);
    assert!((blended[0].translation - Vec3::new(1.0, 2.0, 0.0)).length() < 1e-5);
    assert!((blended[0].scale - Vec3::ONE).length() < 1e-5);
    // Three evenly spread turns about one axis blend to the middle one.
    // `angle_between` takes an arc cosine, which is coarse near the identity.
    assert!(
        blended[1]
            .rotation
            .angle_between(Quat::from_rotation_y(0.6))
            < 1e-3
    );
    assert!((blended[1].rotation.length() - 1.0).abs() < 1e-5);
    // One pose alone is itself, whatever its weight.
    let alone = blend_weighted(&[(&b[..], 0.3)]);
    assert!((alone[0].translation - b[0].translation).length() < 1e-6);
    assert!(alone[0].rotation.dot(b[0].rotation) > 1.0 - 1e-6);
    // A pose with no weight at all gives nothing, and fewer joints give fewer joints.
    assert!(blend_weighted(&[(&a[..], 0.0)]).is_empty());
    assert!(blend_weighted(&[]).is_empty());
    assert_eq!(blend_weighted(&[(&a[..], 1.0), (&b[..1], 1.0)]).len(), 1);
}

#[test]
fn rotations_of_the_other_sign_blend_along_the_short_way() {
    let a = pose(Vec3::ZERO, Quat::from_rotation_x(0.2));
    // The same turn as 0.4 about x, with the other sign of the quaternion.
    let b = pose(Vec3::ZERO, -Quat::from_rotation_x(0.4));
    let c = pose(Vec3::ZERO, Quat::from_rotation_x(0.6));
    let blended = blend_weighted(&[(&a[..], 1.0), (&b[..], 1.0), (&c[..], 1.0)]);
    assert!(
        blended[0]
            .rotation
            .angle_between(Quat::from_rotation_x(0.4))
            < 1e-3,
        "{:?}",
        blended[0].rotation
    );
    // A weight of 3 to 1 between two poses lies a quarter of the way.
    let blended = blend_weighted(&[(&a[..], 3.0), (&c[..], 1.0)]);
    assert!(
        blended[0]
            .rotation
            .angle_between(Quat::from_rotation_x(0.3))
            < 1e-3
    );
}

#[test]
fn the_speed_shares_the_two_gaits_around_it() {
    let speeds = [0.0, 1.0, 5.0, 8.0];
    let at = |speed| speed_weights(&speeds, speed);
    assert_eq!(at(0.0), vec![1.0, 0.0, 0.0, 0.0]);
    assert_eq!(at(1.0), vec![0.0, 1.0, 0.0, 0.0]);
    assert_eq!(at(5.0), vec![0.0, 0.0, 1.0, 0.0]);
    assert_eq!(at(12.0), vec![0.0, 0.0, 0.0, 1.0]);
    let between = at(3.0);
    assert!((between[1] - 0.5).abs() < 1e-6 && (between[2] - 0.5).abs() < 1e-6);
    let slow = at(0.25);
    assert!((slow[0] - 0.75).abs() < 1e-6 && (slow[1] - 0.25).abs() < 1e-6);
    // A negative or broken speed stands; every result sums to 1.
    assert_eq!(at(-2.0), vec![1.0, 0.0, 0.0, 0.0]);
    assert_eq!(at(f32::NAN), vec![1.0, 0.0, 0.0, 0.0]);
    for step in 0..200 {
        let weights = at(step as f32 * 0.05);
        assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(weights.iter().filter(|weight| **weight > 0.0).count() <= 2);
    }
    // Without an idle the slowest gait stands; without gaits there are no weights.
    assert_eq!(speed_weights(&[1.0, 5.0], 0.0), vec![1.0, 0.0]);
    assert!(speed_weights(&[], 3.0).is_empty());
    // Two gaits of the same speed do not divide by zero.
    assert_eq!(speed_weights(&[0.0, 2.0, 2.0], 2.0), vec![0.0, 0.0, 1.0]);
}

#[test]
fn the_course_shares_the_two_ways_around_it() {
    let check = |course: f32, expected: [f32; 4]| {
        let shares = CourseShares::of(course);
        let got = [shares.forward, shares.left, shares.back, shares.right];
        for (got, expected) in got.iter().zip(expected) {
            assert!((got - expected).abs() < 1e-5, "{course}: {got:?}");
        }
        assert!((shares.sum() - 1.0).abs() < 1e-5);
    };
    check(0.0, [1.0, 0.0, 0.0, 0.0]);
    check(90.0, [0.0, 1.0, 0.0, 0.0]);
    check(-90.0, [0.0, 0.0, 0.0, 1.0]);
    check(180.0, [0.0, 0.0, 1.0, 0.0]);
    check(-180.0, [0.0, 0.0, 1.0, 0.0]);
    check(45.0, [0.5, 0.5, 0.0, 0.0]);
    check(-45.0, [0.5, 0.0, 0.0, 0.5]);
    check(135.0, [0.0, 0.5, 0.5, 0.0]);
    check(-135.0, [0.0, 0.0, 0.5, 0.5]);
    check(360.0 + 30.0, [2.0 / 3.0, 1.0 / 3.0, 0.0, 0.0]);
    check(f32::NAN, [1.0, 0.0, 0.0, 0.0]);
    // The shares change smoothly across the back.
    let before = CourseShares::of(179.9);
    let after = CourseShares::of(-179.9);
    assert!((before.back - after.back).abs() < 1e-2);
}

#[test]
fn the_phase_is_the_same_after_one_step_or_many() {
    let gaits = [
        MovingGait {
            weight: 0.4,
            speed: 1.0,
            duration: 1.1,
        },
        MovingGait {
            weight: 0.6,
            speed: 5.0,
            duration: 0.7,
        },
    ];
    let rate = phase_rate(3.2, &gaits);
    // 3.2 m/s over a stride of 0.4 * 1.1 + 0.6 * 3.5 = 2.54 m.
    assert!((rate - 3.2 / 2.54).abs() < 1e-5);
    let once = advance_phase(0.3, rate, 2.0);
    let mut many = 0.3;
    for _ in 0..120 {
        many = advance_phase(many, rate, 2.0 / 120.0);
    }
    assert!(apart(once, many) < 1e-5, "{once} {many}");
    let mut uneven = 0.3;
    for dt in [0.5, 0.01, 0.49, 0.3, 0.7] {
        uneven = advance_phase(uneven, rate, dt);
    }
    assert!(apart(once, uneven) < 1e-5);
    assert!((0.0..1.0).contains(&once));
    // A step of nothing leaves the phase exactly where it is.
    assert_eq!(advance_phase(0.37, rate, 0.0), 0.37);
    assert_eq!(advance_phase(0.37, 0.0, 1.0), 0.37);
}

#[test]
fn a_gait_plays_at_its_own_pace_at_its_own_speed_and_slower_when_slower() {
    let strafe = |weight| MovingGait {
        weight,
        speed: 3.05,
        duration: 0.8,
    };
    // At its measured speed a gait makes one cycle per duration.
    assert!((phase_rate(3.05, &[strafe(1.0)]) - 1.0 / 0.8).abs() < 1e-5);
    // At a walking speed the same clip plays at the share of its speed.
    let slow = phase_rate(0.93, &[strafe(1.0)]);
    assert!((slow - 0.93 / 3.05 / 0.8).abs() < 1e-5);
    // The rate has a ceiling, and moving gaits without weight do not move the phase.
    assert_eq!(phase_rate(40.0, &[strafe(1.0)]), QUICKEST_CYCLES);
    assert_eq!(phase_rate(1.0, &[strafe(MIN_WEIGHT * 0.5)]), 0.0);
    assert_eq!(phase_rate(0.0, &[strafe(1.0)]), 0.0);
    assert_eq!(phase_rate(1.0, &[]), 0.0);
}

#[test]
fn a_change_of_speed_keeps_the_phase_continuous() {
    // From a walk at 1 m/s to a run at 5 m/s and back over three seconds, in frames of 1/60 s.
    let walk = (1.0, 1.1);
    let run = (5.0, 0.7);
    let dt = 1.0 / 60.0;
    let mut phase = 0.8;
    let mut cycles = 0.0f64;
    for frame in 0..180 {
        let t = frame as f32 * dt;
        let speed = 1.0 + 4.0 * (1.0 - (t / 1.5 - 1.0).abs()).clamp(0.0, 1.0);
        let weights = speed_weights(&[walk.0, run.0], speed);
        let gaits = [walk, run]
            .iter()
            .zip(&weights)
            .map(|((speed, duration), weight)| MovingGait {
                weight: *weight,
                speed: *speed,
                duration: *duration,
            })
            .collect::<Vec<_>>();
        let rate = phase_rate(speed, &gaits);
        let next = advance_phase(phase, rate, dt);
        // Each frame moves the phase forward by the rate, never back and never by a jump.
        let moved = (next - phase).rem_euclid(1.0);
        assert!((moved - rate * dt).abs() < 1e-5, "frame {frame}: {moved}");
        assert!(moved <= QUICKEST_CYCLES * dt + 1e-6);
        cycles += f64::from(moved);
        phase = next;
    }
    // The walk alone would make 3 / 1.1 cycles; the run, with its longer stride per second,
    // makes more cycles in the same time, but less than its own pace.
    assert!(cycles > 3.0 / 1.1 && cycles < 3.0 / 0.7, "{cycles}");
}

#[test]
fn a_clip_time_follows_the_phase_and_the_lead() {
    assert!((phase_time(0.25, 0.0, 2.0) - 0.5).abs() < 1e-6);
    assert!((phase_time(0.75, 0.5, 2.0) - 0.5).abs() < 1e-6);
    assert!((phase_time(0.9, 0.3, 1.0) - 0.2).abs() < 1e-6);
    assert!(phase_time(0.999_999_9, 0.0, 1.0) < 1.0);
    assert_eq!(phase_time(0.5, f32::NAN, 2.0), 1.0);
    assert_eq!(phase_time(0.5, 0.0, 0.0), 0.0);
}

#[test]
fn weights_approach_their_target_by_a_limited_step() {
    let mut weights = [1.0, 0.0, 0.0];
    let target = [0.0, 0.25, 0.75];
    assert!(!approach_weights(&mut weights, &target, 0.5));
    assert!((weights[0] - 0.5).abs() < 1e-6);
    assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    assert!(approach_weights(&mut weights, &target, 0.5));
    assert_eq!(weights, target);
    // Two half steps are one whole step.
    let mut halves = [1.0, 0.0];
    approach_weights(&mut halves, &[0.0, 1.0], 0.2);
    approach_weights(&mut halves, &[0.0, 1.0], 0.2);
    let mut whole = [1.0, 0.0];
    approach_weights(&mut whole, &[0.0, 1.0], 0.4);
    assert!((halves[0] - whole[0]).abs() < 1e-6);
    // No step moves nothing.
    let mut still = [0.3, 0.7];
    assert!(!approach_weights(&mut still, &[1.0, 0.0], 0.0));
    assert_eq!(still, [0.3, 0.7]);
}

/// The height of a foot that comes down at `contact` and stands for `stance` of the cycle. In the
/// swing it rises 12 cm and comes down in the last tenth of the swing, as a real foot does.
fn step(contact: f32, stance: f32) -> impl Fn(f32) -> f32 {
    move |phase: f32| {
        let into = (phase - contact).rem_euclid(1.0);
        if into < stance {
            return 0.05;
        }
        let swing = (into - stance) / (1.0 - stance);
        0.05 + 0.12 * (swing / 0.2).min((1.0 - swing) / 0.1).min(1.0)
    }
}

#[test]
fn the_lead_of_a_clip_is_where_the_left_foot_comes_down() {
    let left = index_of("foot_l");
    // A walk stands on each foot for 60 percent of its cycle and a run for 30 percent. Both come
    // down at 0.3 of their cycle, so both have that lead, though the middle of their stance differs.
    let walk = stepping(1.3, step(0.3, 0.6), step(0.8, 0.6));
    let run = stepping(0.7, step(0.3, 0.3), step(0.8, 0.3));
    for clip in [&walk, &run] {
        let found = clip.contact_phase(left).unwrap();
        assert!(apart(found, 0.3) < 0.02, "{found}");
    }
    // A backward step comes down at another phase; the right foot comes down half a cycle later.
    let back = stepping(0.9, step(0.85, 0.4), step(0.35, 0.4));
    assert!(apart(back.contact_phase(left).unwrap(), 0.85) < 0.02);
    assert!(apart(back.contact_phase(index_of("foot_r")).unwrap(), 0.35) < 0.02);
    // A short dip in the swing is not the contact: the longest stretch on the ground is.
    let dipping = stepping(
        1.0,
        |phase: f32| {
            let height = step(0.3, 0.5)(phase);
            if apart(phase, 0.95) < 0.03 {
                0.05
            } else {
                height
            }
        },
        step(0.8, 0.5),
    );
    assert!(apart(dipping.contact_phase(left).unwrap(), 0.3) < 0.02);
    // With the lead, the left foot of each clip comes down at the phase 0: it is in the air just
    // before and on the ground just after.
    for clip in [&walk, &run, &back] {
        let lead = clip.contact_phase(left).unwrap();
        let height = |phase: f32| {
            clip.sample(phase_time(phase, lead, clip.duration)).local[left]
                .translation
                .y
        };
        assert!(height(-0.05) > 0.07, "{}", height(-0.05));
        assert!(height(0.05) < 0.06, "{}", height(0.05));
    }
    // An idle does not lift its feet, and a clip without the joint or a duration has no contact.
    let idle = stepping(2.0, |_| 0.1, |_| 0.1);
    assert_eq!(idle.contact_phase(left), None);
    assert_eq!(walk.contact_phase(UAL1_JOINT_COUNT + 3), None);
    let empty = AdaptedClip {
        duration: 0.0,
        ..walk.clone()
    };
    assert_eq!(empty.contact_phase(left), None);
}

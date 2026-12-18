//! The mask of the upper body from the hierarchy and the roles, and the layer of a pose on
//! another one by a mask.
use human_core::{
    Quat, Vec3,
    animation::layer_masked,
    rig::{
        JointRole, JointRoleMap, LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES,
        UAL1_JOINT_PARENTS, UAL1_ROLES,
    },
};

fn index_of(name: &str) -> usize {
    UAL1_JOINT_NAMES
        .iter()
        .position(|candidate| *candidate == name)
        .unwrap()
}

fn ual1_mask() -> Vec<f32> {
    UAL1_ROLES
        .upper_body_mask(&UAL1_JOINT_NAMES, &UAL1_JOINT_PARENTS)
        .unwrap()
}

#[test]
fn the_upper_body_is_the_spine_from_its_first_joint_and_everything_on_it() {
    let mask = ual1_mask();
    assert_eq!(mask.len(), UAL1_JOINT_COUNT);
    let upper = |name: &str| mask[index_of(name)] == 1.0;
    for name in [
        "spine_01",
        "spine_02",
        "spine_03",
        "neck_01",
        "Head",
        "clavicle_l",
        "upperarm_l",
        "lowerarm_l",
        "hand_l",
        "index_01_l",
        "thumb_04_leaf_l",
        "clavicle_r",
        "upperarm_r",
        "hand_r",
        "pinky_03_r",
    ] {
        assert!(upper(name), "{name} belongs to the upper body");
    }
    for name in [
        "root", "pelvis", "thigh_l", "calf_l", "foot_l", "ball_l", "thigh_r", "foot_r",
    ] {
        assert!(!upper(name), "{name} belongs to the lower body");
        assert_eq!(mask[index_of(name)], 0.0);
    }
    // Every joint has 0 or 1, and the two parts together are the whole body.
    assert!(mask.iter().all(|weight| *weight == 0.0 || *weight == 1.0));
    let count = mask.iter().filter(|weight| **weight == 1.0).count();
    assert!(count > 40 && count < UAL1_JOINT_COUNT - 10, "{count}");
}

#[test]
fn the_mask_follows_the_hierarchy_and_not_the_names() {
    // A small rig with other names: the pelvis has two spines and two legs.
    //   0 hips -> 1 belly -> 2 ribs -> 3 skull, 4 arm
    //   0 hips -> 5 leg -> 6 shoe
    //   0 hips -> 7 tail
    let names = [
        "hips", "belly", "ribs", "skull", "arm", "leg", "shoe", "tail",
    ];
    let parents = [
        None,
        Some(0),
        Some(1),
        Some(2),
        Some(2),
        Some(0),
        Some(5),
        Some(0),
    ];
    const ROLES: &[(JointRole, &str)] = &[(JointRole::Pelvis, "hips"), (JointRole::Chest, "ribs")];
    let map = JointRoleMap {
        id: "test",
        roles: ROLES,
        eyes: None,
    };
    let mask = map.upper_body_mask(&names, &parents).unwrap();
    assert_eq!(mask, [0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);

    // The chest may be the child of the pelvis itself.
    const DIRECT: &[(JointRole, &str)] =
        &[(JointRole::Pelvis, "hips"), (JointRole::Chest, "belly")];
    let direct = JointRoleMap {
        id: "direct",
        roles: DIRECT,
        eyes: None,
    };
    let mask = direct.upper_body_mask(&names, &parents).unwrap();
    assert_eq!(mask, [0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);

    // A rig without a pelvis or chest role, a chest outside the pelvis and a chest that is the
    // pelvis give no mask.
    const NO_CHEST: &[(JointRole, &str)] = &[(JointRole::Pelvis, "hips")];
    let missing = JointRoleMap {
        id: "missing",
        roles: NO_CHEST,
        eyes: None,
    };
    assert!(missing.upper_body_mask(&names, &parents).is_none());
    const OUTSIDE: &[(JointRole, &str)] = &[(JointRole::Pelvis, "leg"), (JointRole::Chest, "ribs")];
    let outside = JointRoleMap {
        id: "outside",
        roles: OUTSIDE,
        eyes: None,
    };
    assert!(outside.upper_body_mask(&names, &parents).is_none());
    const SAME: &[(JointRole, &str)] = &[(JointRole::Pelvis, "hips"), (JointRole::Chest, "hips")];
    let same = JointRoleMap {
        id: "same",
        roles: SAME,
        eyes: None,
    };
    assert!(same.upper_body_mask(&names, &parents).is_none());
}

fn pose(x: f32, turn: f32) -> Vec<LocalTransform> {
    (0..UAL1_JOINT_COUNT)
        .map(|joint| LocalTransform {
            translation: Vec3::new(x + joint as f32, 0.0, 0.0),
            rotation: Quat::from_rotation_y(turn),
            scale: Vec3::ONE,
        })
        .collect()
}

#[test]
fn a_masked_layer_leaves_the_joints_outside_the_mask_bit_for_bit() {
    let base = pose(0.0, 0.3);
    let over = pose(10.0, -0.8);
    let mask = ual1_mask();
    for weight in [0.2, 0.5, 1.0] {
        let mut layered = base.clone();
        layer_masked(&mut layered, &over, &mask, weight);
        for joint in 0..UAL1_JOINT_COUNT {
            if mask[joint] == 0.0 {
                assert_eq!(layered[joint], base[joint], "{joint}");
            } else if weight == 1.0 {
                assert_eq!(layered[joint], over[joint], "{joint}");
            } else {
                let rotation = layered[joint].rotation;
                assert!(rotation.angle_between(base[joint].rotation) > 1e-3);
                assert!(rotation.angle_between(over[joint].rotation) > 1e-3);
                assert!(layered[joint].translation.x > base[joint].translation.x);
                assert!(layered[joint].translation.x < over[joint].translation.x);
            }
        }
    }
    // A weight of 0, or a weight that is not a number, changes nothing at all.
    for weight in [0.0, -1.0, f32::NAN] {
        let mut layered = base.clone();
        layer_masked(&mut layered, &over, &mask, weight);
        assert_eq!(layered, base);
    }
}

#[test]
fn a_layer_with_a_short_pose_or_mask_touches_only_what_both_have() {
    let base = pose(0.0, 0.0);
    let over = pose(10.0, 0.5);
    let mut layered = base.clone();
    layer_masked(&mut layered, &over[..4], &[1.0; 10], 1.0);
    assert_eq!(layered[..4], over[..4]);
    assert_eq!(layered[4..], base[4..]);
    // A weight of the mask over 1 counts as 1, and under 0 as 0.
    let mut layered = base.clone();
    layer_masked(&mut layered, &over, &[7.0, -3.0, f32::NAN], 1.0);
    assert_eq!(layered[0], over[0]);
    assert_eq!(layered[1], base[1]);
    assert_eq!(layered[2], base[2]);
}

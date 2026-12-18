//! Joint roles and the dimensions of a fitted body, on small synthetic data.
use human_core::{
    Vec3,
    deform::{
        BodyLandmarks, EYE_HEIGHT_PER_STATURE, EyeSource, VertexRange, body_dimensions,
        visible_body_minimum_y,
    },
    rig::{JointRole, JointRoleMap, UAL1_JOINT_NAMES, UAL1_ROLES},
};

#[test]
fn every_role_maps_to_a_canonical_ual1_joint() {
    for role in JointRole::ALL {
        let name = UAL1_ROLES
            .joint_name(role)
            .unwrap_or_else(|| panic!("{role:?} has no joint"));
        assert!(
            UAL1_JOINT_NAMES.contains(&name),
            "{role:?} maps to {name}, which is not a canonical joint"
        );
        assert_eq!(
            UAL1_ROLES.joint_index(role, &UAL1_JOINT_NAMES),
            UAL1_JOINT_NAMES
                .iter()
                .position(|candidate| *candidate == name)
        );
    }
    assert_eq!(UAL1_ROLES.joint_name(JointRole::Chest), Some("spine_03"));
    assert_eq!(UAL1_ROLES.joint_name(JointRole::RightHand), Some("hand_r"));
    assert_eq!(UAL1_ROLES.joint_name(JointRole::LeftHand), Some("hand_l"));
}

#[test]
fn role_indices_follow_the_list_and_roles_map_to_distinct_joints() {
    for (index, role) in JointRole::ALL.into_iter().enumerate() {
        assert_eq!(role.index(), index);
    }
    let mut names: Vec<_> = JointRole::ALL
        .into_iter()
        .map(|role| UAL1_ROLES.joint_name(role).unwrap())
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), JointRole::ALL.len());
}

#[test]
fn another_rig_can_leave_a_role_out_and_rename_joints() {
    const SMALL: JointRoleMap = JointRoleMap {
        id: "small",
        roles: &[
            (JointRole::RightHand, "wrist.R"),
            (JointRole::Head, "skull"),
        ],
        eyes: None,
    };
    let names = ["skull", "wrist.R"];
    assert_eq!(SMALL.joint_index(JointRole::RightHand, &names), Some(1));
    assert_eq!(SMALL.joint_index(JointRole::Head, &names), Some(0));
    // The role has no joint in the map, and another role has a joint that the rig lacks.
    assert_eq!(SMALL.joint_name(JointRole::LeftFoot), None);
    assert_eq!(SMALL.joint_index(JointRole::LeftFoot, &names), None);
    assert_eq!(SMALL.joint_index(JointRole::RightHand, &["skull"]), None);
}

fn range(name: &str, start: u32, end: u32) -> VertexRange {
    VertexRange {
        name: name.into(),
        start,
        end,
    }
}

/// A body of eight vertices: four at the feet, four at the head, with a helper vertex
/// below the feet, a shoe vertex under them and a hair vertex above the head. The helper and
/// the hair are in ranges that do not define the body.
fn body() -> (Vec<Vec3>, Vec<u32>, Vec<VertexRange>) {
    let positions = vec![
        Vec3::new(-0.15, 0.10, -0.10),
        Vec3::new(0.15, 0.10, -0.10),
        Vec3::new(-0.15, 0.10, 0.20),
        Vec3::new(0.15, 0.10, 0.20),
        Vec3::new(-0.10, 1.80, 0.0),
        Vec3::new(0.10, 1.80, 0.0),
        Vec3::new(-0.10, 1.60, 0.1),
        Vec3::new(0.10, 1.60, 0.1),
        // A helper below the ground, a shoe sole, and a hair tuft.
        Vec3::new(0.0, -5.0, 0.0),
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.0, 2.30, 0.0),
    ];
    let visible: Vec<u32> = (0..11).collect();
    let ranges = vec![
        range("body", 0, 7),
        range("helper-ground", 8, 8),
        range("shoes", 9, 9),
        range("hair", 10, 10),
    ];
    (positions, visible, ranges)
}

fn landmarks() -> BodyLandmarks {
    BodyLandmarks {
        left_foot: Some(Vec3::new(0.10, 0.1, 0.0)),
        right_foot: Some(Vec3::new(-0.10, 0.1, 0.0)),
        left_shoulder: Some(Vec3::new(0.20, 1.45, 0.0)),
        right_shoulder: Some(Vec3::new(-0.20, 1.45, 0.0)),
        eye_joints: Some([Vec3::new(0.03, 1.66, 0.1), Vec3::new(-0.03, 1.66, 0.1)]),
        eye_anchors: Some([Vec3::new(0.03, 1.70, 0.1), Vec3::new(-0.03, 1.70, 0.1)]),
    }
}

#[test]
fn the_dimensions_measure_the_visible_body_only() {
    let (positions, visible, ranges) = body();
    let dimensions = body_dimensions(&positions, &visible, &ranges, &landmarks()).unwrap();
    // The helper, the shoe and the hair do not count, and the foot reference is the
    // lowest vertex that `visible_body_minimum_y` finds.
    let minimum = visible_body_minimum_y(&positions, &visible, &ranges).unwrap();
    assert_eq!(dimensions.foot.y, minimum);
    assert_eq!(dimensions.foot, Vec3::new(0.0, 0.10, 0.0));
    assert_eq!(dimensions.bounds.min, Vec3::new(-0.15, 0.10, -0.10));
    assert_eq!(dimensions.bounds.max, Vec3::new(0.15, 1.80, 0.20));
    assert!((dimensions.stature() - 1.70).abs() < 1e-6);
    // The eye anchors win over the eye joints. The height is above the foot reference.
    assert_eq!(dimensions.eye_source, EyeSource::Anchors);
    assert!((dimensions.eye_height - 1.60).abs() < 1e-6);
    // The capsule is half the shoulder width wide and stands on the foot.
    let capsule = dimensions.capsule.expect("capsule");
    assert!((capsule.radius - 0.20).abs() < 1e-6);
    assert!((capsule.height - 1.70).abs() < 1e-6);
    assert!((capsule.center - Vec3::new(0.0, 0.95, 0.0)).length() < 1e-6);
    assert!((capsule.cylinder_length() - 1.30).abs() < 1e-6);
}

#[test]
fn the_eye_height_falls_back_from_anchors_to_joints_to_the_stature() {
    let (positions, visible, ranges) = body();
    let mut landmarks = landmarks();
    landmarks.eye_anchors = None;
    let joints = body_dimensions(&positions, &visible, &ranges, &landmarks).unwrap();
    assert_eq!(joints.eye_source, EyeSource::Joints);
    assert!((joints.eye_height - 1.56).abs() < 1e-6);
    landmarks.eye_joints = None;
    let stature = body_dimensions(&positions, &visible, &ranges, &landmarks).unwrap();
    assert_eq!(stature.eye_source, EyeSource::Stature);
    assert!((stature.eye_height - 1.70 * EYE_HEIGHT_PER_STATURE).abs() < 1e-5);
}

#[test]
fn a_body_without_landmarks_still_has_a_foot_and_a_box_but_no_capsule() {
    let (positions, visible, ranges) = body();
    let dimensions =
        body_dimensions(&positions, &visible, &ranges, &BodyLandmarks::default()).unwrap();
    assert_eq!(dimensions.eye_source, EyeSource::Stature);
    assert!(dimensions.capsule.is_none());
    // The foot is under the middle of the box when there are no feet.
    assert!((dimensions.foot - Vec3::new(0.0, 0.10, 0.05)).length() < 1e-6);
}

#[test]
fn a_capsule_that_would_be_flatter_than_a_sphere_is_left_out() {
    let (positions, visible, ranges) = body();
    let mut landmarks = landmarks();
    landmarks.left_shoulder = Some(Vec3::new(2.0, 1.0, 0.0));
    landmarks.right_shoulder = Some(Vec3::new(-2.0, 1.0, 0.0));
    let dimensions = body_dimensions(&positions, &visible, &ranges, &landmarks).unwrap();
    assert!(dimensions.capsule.is_none());
}

#[test]
fn an_empty_visible_body_and_a_bad_index_are_errors() {
    let (positions, _, ranges) = body();
    let no_body = body_dimensions(&positions, &[8, 9, 10], &ranges, &landmarks());
    assert!(no_body.is_err());
    let outside = body_dimensions(&positions, &[99], &ranges, &landmarks());
    assert!(outside.is_err());
}

#[test]
fn dimensions_do_not_change_when_vertices_outside_the_visible_body_move() {
    // A garment or hair adds geometry elsewhere, and it changes no input of the measure.
    let (mut positions, visible, ranges) = body();
    let before = body_dimensions(&positions, &visible[..8], &ranges, &landmarks()).unwrap();
    positions[10] = Vec3::new(0.0, 9.0, 0.0);
    positions[9] = Vec3::new(0.0, -9.0, 0.0);
    let after = body_dimensions(&positions, &visible[..8], &ranges, &landmarks()).unwrap();
    assert_eq!(before, after);
}

//! Focused native checks for fitting, bind identity, weights, and both skinning modes.
use human_core::{
    AssetId, ContentDigest, Mat4, Quat, Vec3,
    attachment::AffineBinding,
    geometry::RenderGeometry,
    rig::{
        BoneDefinition, FittedRig, Influence, LocalTransform, UAL1_JOINT_NAMES,
        bind_pose_max_error_for, canonical_pose_source, gpu4_weights, source_bone_target,
        transfer_weights, validate_gpu_capacity,
    },
};

fn asset(id: &str) -> AssetId {
    AssetId::new(id).unwrap()
}

fn two_bone_rig() -> FittedRig {
    let root = BoneDefinition {
        name: "root".into(),
        parent: None,
        rest_local: LocalTransform::default(),
        landmark_vertices: Vec::new(),
    };
    let child = BoneDefinition {
        name: "child".into(),
        parent: Some(0),
        rest_local: LocalTransform {
            translation: Vec3::X,
            ..LocalTransform::default()
        },
        landmark_vertices: Vec::new(),
    };
    let rest_globals = vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::X)];
    let inverse_binds = vec![Mat4::IDENTITY, Mat4::from_translation(-Vec3::X)];
    FittedRig {
        id: asset("test.core/rigs/two"),
        signature: ContentDigest::of(b"two"),
        bones: vec![root, child],
        rest_globals,
        inverse_binds,
        weights: vec![
            vec![Influence {
                bone: 0,
                weight: 1.0,
            }],
            vec![Influence {
                bone: 1,
                weight: 1.0,
            }],
        ],
        canonical_joints: 2,
        source_to_target: vec![0, 1],
    }
}

#[test]
fn source_map_covers_fingers_toes_and_keeps_facial_bones_supplementary() {
    assert_eq!(
        source_bone_target("finger1-1.L").as_deref(),
        Some("thumb_01_l")
    );
    assert_eq!(
        source_bone_target("finger2-3.R").as_deref(),
        Some("index_03_r")
    );
    assert_eq!(
        source_bone_target("finger3-2.L").as_deref(),
        Some("middle_02_l")
    );
    assert_eq!(
        source_bone_target("finger4-1.R").as_deref(),
        Some("ring_01_r")
    );
    assert_eq!(
        source_bone_target("finger5-3.L").as_deref(),
        Some("pinky_03_l")
    );
    assert_eq!(source_bone_target("toe1-1.L").as_deref(), Some("ball_l"));
    assert_eq!(source_bone_target("toe5-3.R").as_deref(), Some("ball_r"));
    assert_eq!(
        source_bone_target("upperarm02.L").as_deref(),
        Some("upperarm_l")
    );
    assert_eq!(
        source_bone_target("metacarpal4.R").as_deref(),
        Some("hand_r")
    );
    assert_eq!(source_bone_target("jaw"), None);
    assert_eq!(source_bone_target("eye.L"), None);
    assert_eq!(source_bone_target("tongue03"), None);
}

#[test]
fn gpu4_keeps_four_largest_weights_and_breaks_ties_by_bone_index() {
    let skin = gpu4_weights(&[vec![
        Influence {
            bone: 5,
            weight: 0.4,
        },
        Influence {
            bone: 1,
            weight: 0.3,
        },
        Influence {
            bone: 2,
            weight: 0.2,
        },
        Influence {
            bone: 4,
            weight: 0.05,
        },
        Influence {
            bone: 3,
            weight: 0.05,
        },
    ]])
    .unwrap();
    assert_eq!(skin.joints[0], [5, 1, 2, 3]);
    assert!((skin.weights[0][0] - 0.4 / 0.95).abs() < 1e-6);
    assert!((skin.weights[0][1] - 0.3 / 0.95).abs() < 1e-6);
    assert!((skin.weights[0][2] - 0.2 / 0.95).abs() < 1e-6);
    assert!((skin.weights[0][3] - 0.05 / 0.95).abs() < 1e-6);
    assert!((skin.discarded[0] - 0.05).abs() < 1e-6);
    assert!(validate_gpu_capacity(146).is_ok());
    assert!(validate_gpu_capacity(257).is_err());
}

#[test]
fn rest_pose_is_identity_and_child_rotation_deforms_only_its_region() {
    let rig = two_bone_rig();
    let rest = [Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 0.0)];
    let error = bind_pose_max_error_for(&rig, &rest).unwrap();
    assert!(error < 1e-6, "bind error {error}");

    let mut pose = rig.rest_globals.clone();
    pose[1] = Mat4::from_rotation_translation(
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        Vec3::X,
    );
    let matrices = rig.joint_matrices(&pose).unwrap();
    let root = human_core::rig::skin_position(rest[0], &rig.weights[0], &matrices).unwrap();
    let child = human_core::rig::skin_position(rest[1], &rig.weights[1], &matrices).unwrap();
    assert!((root - rest[0]).length() < 1e-6);
    assert!((child - Vec3::new(0.5, 0.0, 0.0)).length() < 1e-5);

    let geometry = RenderGeometry {
        positions: rest.to_vec(),
        normals: vec![Vec3::Z, Vec3::Z],
        uvs: vec![Default::default(); 2],
        indices: vec![0, 1, 0],
        render_to_logical: vec![0, 1],
        ..Default::default()
    };
    let posed =
        human_core::rig::skin_render_geometry_with_matrices(&geometry, &rig.weights, &matrices)
            .unwrap();
    assert!((posed.positions[0] - root).length() < 1e-6);
    assert!((posed.positions[1] - child).length() < 1e-6);
    assert!(posed.normals.iter().all(|normal| normal.is_finite()));
}

#[test]
fn attachment_transfer_drops_significant_negative_weights_and_reports_them() {
    let body = vec![
        vec![Influence {
            bone: 0,
            weight: 0.5,
        }],
        vec![Influence {
            bone: 1,
            weight: 0.5,
        }],
    ];
    // A negative affine contribution is valid for geometry fitting but cannot become a
    // negative skin weight. The reviewed policy removes it and reports the transfer.
    let bindings = vec![AffineBinding {
        vertices: [0, 1, 0],
        weights: [1.5, -0.5, 0.0],
        offset: Vec3::ZERO,
    }];
    let (weights, diagnostics) =
        transfer_weights(&body, &bindings, 2, &asset("test.core/attachments/example")).unwrap();
    assert_eq!(weights.len(), 1);
    assert_eq!(weights[0].len(), 1);
    assert_eq!(weights[0][0].bone, 0);
    assert!((weights[0][0].weight - 1.0).abs() < 1e-6);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, human_core::ErrorCode::HumanRig);
}

#[test]
fn each_canonical_pose_source_is_a_source_bone_of_the_same_joint() {
    let mut without = Vec::new();
    for name in UAL1_JOINT_NAMES {
        match canonical_pose_source(name) {
            Some(source) => assert_eq!(
                source_bone_target(&source).as_deref(),
                Some(name),
                "{source} does not belong to {name}"
            ),
            None => without.push(name),
        }
    }
    // The motion root and the leaf joints follow their parent.
    assert_eq!(without.len(), 13, "{without:?}");
    assert!(
        without
            .iter()
            .all(|name| *name == "root" || name.contains("leaf"))
    );
    assert_eq!(canonical_pose_source("pelvis").as_deref(), Some("root"));
    assert_eq!(
        canonical_pose_source("upperarm_l").as_deref(),
        Some("upperarm01.L")
    );
    assert_eq!(canonical_pose_source("hand_r").as_deref(), Some("wrist.R"));
}

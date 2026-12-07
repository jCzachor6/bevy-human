use human_core::{attachment::AffineBinding, geometry::Bounds, rig::*, *};

#[test]
fn affine_fitting_accepts_negative_weights_and_applies_scale_once() {
    let body = [Vec3::ZERO, Vec3::X, Vec3::Y];
    let binding = AffineBinding {
        vertices: [0, 1, 2],
        weights: [-1.0, 1.0, 1.0],
        offset: Vec3::Z,
    };
    assert_eq!(
        binding.evaluate(&body, Vec3::splat(2.0)).unwrap(),
        Vec3::new(1.0, 1.0, 2.0)
    );
    let one = AffineBinding {
        vertices: [1, 1, 1],
        weights: [1.0, 0.0, 0.0],
        offset: Vec3::ZERO,
    };
    assert_eq!(one.evaluate(&body, Vec3::ONE).unwrap(), Vec3::X);
    let bad = AffineBinding {
        weights: [0.2; 3],
        ..binding
    };
    assert!(bad.evaluate(&body, Vec3::ONE).is_err());
}

#[test]
fn bounds_reject_invalid_geometry_and_keep_negative_coordinates() {
    let bounds =
        Bounds::from_positions(&[Vec3::new(-1.0, -2.0, 3.0), Vec3::new(2.0, 4.0, -3.0)]).unwrap();
    assert_eq!(bounds.min, Vec3::new(-1.0, -2.0, -3.0));
    assert_eq!(bounds.max, Vec3::new(2.0, 4.0, 3.0));
    assert!(Bounds::from_positions(&[]).is_err());
    assert!(Bounds::from_positions(&[Vec3::NAN]).is_err());
}

#[test]
fn rig_hierarchy_and_skin_weights_obey_distinct_invariants() {
    let bone = |name: &str, parent| BoneDefinition {
        name: name.into(),
        parent,
        rest_local: LocalTransform::default(),
        landmark_vertices: vec![0],
    };
    let mut rig = RigDefinition {
        id: AssetId::new("test.core/rigs/test").unwrap(),
        base_digest: ContentDigest::of(b"test"),
        bones: vec![bone("root", None), bone("child", Some(0))],
        weights: vec![vec![Influence {
            bone: 1,
            weight: 1.0,
        }]],
    };
    rig.validate(1).unwrap();
    rig.bones[1].parent = Some(1);
    assert!(rig.validate(1).is_err());
    rig.bones[1].parent = Some(0);
    rig.weights[0][0].weight = -1.0;
    assert!(rig.validate(1).is_err());
    rig.weights[0][0].weight = 0.5;
    rig.weights[0].push(Influence {
        bone: 1,
        weight: 0.5,
    });
    assert!(rig.validate(1).is_err());
}

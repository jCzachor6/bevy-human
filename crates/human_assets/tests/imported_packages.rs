//! Explicit local acceptance. This test reads only native packages, without source-import.
use human_assets::{PackageLimits, ValidatedPackage, package::merge_catalogs};
use human_core::{
    HumanRecipe,
    profile::hm08::{figure, sculpt},
};

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core and ual.core packages"]
fn real_packages_resolve_the_native_body_and_all_240_ual_clips() {
    let root = std::path::PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let mh = ValidatedPackage::open(
        &root.join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let ual = ValidatedPackage::open(
        &root.join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model = mh
        .load_model(&"human.core/models/hm08".parse().unwrap())
        .unwrap();
    // The hm08 base without the genital helper: 200 vertices and 182 polygons less.
    assert_eq!(model.base.logical_positions.len(), 18958);
    assert_eq!(model.base.polygons.len(), 18304);
    // The targets of the package, and one pair for each modifier of the sculpting layer.
    let sculpted = 2 * (sculpt::CONTROLS.len() + figure::CONTROLS.len());
    assert_eq!(
        mh.load_targets(&model.base.id)
            .unwrap()
            .targets
            .targets
            .len(),
        856 + sculpted
    );
    let pose_id = "human.core/poses/hm08".parse().unwrap();
    assert!(mh.catalog.pose_sets.contains_key(&pose_id));
    let pose = mh.load_pose_set(&pose_id).unwrap();
    assert_eq!(pose.body.len(), 57);
    assert_eq!(pose.face.len(), 41);
    assert!(mh.catalog.expressions.len() >= 3);
    let expression = mh
        .load_expression(&"human.core/expressions/smile".parse().unwrap())
        .unwrap();
    assert!(!expression.units.is_empty());
    let catalog = merge_catalogs(&[mh, ual.clone()]).unwrap();
    assert_eq!(ual.catalog.animations.len(), 240);
    let normal = ual.load_ual_rig("in_place").unwrap();
    let motion = ual.load_ual_rig("root_motion").unwrap();
    assert_eq!(normal.joint_nodes.len(), 65);
    assert_eq!(motion.joint_nodes.len(), 65);
    assert_eq!(normal.nodes[normal.joint_nodes[6] as usize].name, "Head");
    let first = ual
        .catalog
        .animations
        .keys()
        .filter_map(|id| id.as_str().strip_prefix("ual.core/animations/in_place/"))
        .collect::<std::collections::BTreeSet<_>>();
    let second = ual
        .catalog
        .animations
        .keys()
        .filter_map(|id| id.as_str().strip_prefix("ual.core/animations/root_motion/"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(first, second);
    assert_eq!(first.len(), 120);
    assert!(first.contains("Walk_Loop"));
    HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json"))
        .unwrap()
        .validate_catalog(&catalog, &human_core::Capabilities::contracts_only())
        .unwrap();
}

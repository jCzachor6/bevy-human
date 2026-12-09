//! Real-package generation. Ignored unless HUMAN_TEST_PACKAGE_ROOT points at assets/packs.
use human_assets::{PackageLimits, ValidatedPackage, body_assets, package::merge_catalogs};
use human_core::{
    Capabilities, HumanRecipe,
    build::{ResolvedHuman, generate},
    catalog::ControlKind,
    deform::{bind_catalog, logical_position_digest, visible_body_minimum_y},
};
use std::sync::Arc;

fn package_root() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    )
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported mh2.core package"]
fn real_package_binds_every_control_and_deforms_from_the_base() {
    let root = package_root();
    let package = ValidatedPackage::open(
        &root.join("mh2.core/4f00e666-hm08-v2/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model_id = "mh2.core/models/hm08".parse().unwrap();
    let imported = package.load_model(&model_id).unwrap();
    let targets = package.load_targets(&model_id).unwrap();
    let base_positions = imported.base.logical_positions.clone();
    let assets = body_assets(&imported, &targets).unwrap();
    let model = &package.catalog.models[&model_id];
    let operations = bind_catalog(model, &assets.program).unwrap();
    assert_eq!(
        operations.len(),
        model.controls.len() + model.body_controls.len()
    );
    assert!(model.controls.len() > 1);
    assert!(model.body_controls.contains("age"));
    assert!(
        assets
            .program
            .groups
            .iter()
            .flat_map(|group| &group.entries)
            .any(|entry| entry.target.is_none())
    );
    let catalog = merge_catalogs(std::slice::from_ref(&package)).unwrap();
    let resolved = ResolvedHuman::with_body(
        HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json")).unwrap(),
        Arc::new(catalog.clone()),
        Arc::new(imported.base.clone()),
        assets.clone(),
        &Capabilities::body_generation(),
    )
    .unwrap();
    let generated = generate(&resolved).unwrap();
    let again = generate(&resolved).unwrap();
    assert_eq!(base_positions, imported.base.logical_positions);
    assert_eq!(generated.logical_positions.len(), 19158);
    assert_eq!(
        logical_position_digest(&generated.logical_positions),
        logical_position_digest(&again.logical_positions)
    );
    assert!(
        generated
            .logical_positions
            .iter()
            .chain(&generated.body.positions)
            .chain(&generated.body.normals)
            .all(|value| value.is_finite())
    );
    assert!(generated.rest_bounds.min.is_finite() && generated.rest_bounds.max.is_finite());
    assert!(
        generated
            .rest_bounds
            .min
            .cmplt(generated.rest_bounds.max)
            .any()
    );
    assert!(
        visible_body_minimum_y(
            &generated.logical_positions,
            &imported.base.visible_body_vertices,
            &assets.ranges,
        )
        .unwrap()
        .abs()
            <= 1e-4
    );
    for (position, logical) in generated
        .body
        .positions
        .iter()
        .zip(&generated.body.render_to_logical)
    {
        assert_eq!(*position, generated.logical_positions[*logical as usize]);
    }
    let varied = |age: f64, modifier: Option<(&str, f64)>| {
        let mut recipe =
            HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json"))
                .unwrap()
                .into_recipe();
        recipe.body.age = age;
        if let Some((id, value)) = modifier {
            recipe.modifiers.insert(id.to_string(), value);
        }
        let resolved = ResolvedHuman::with_body(
            recipe.validate().unwrap(),
            Arc::new(catalog.clone()),
            Arc::new(imported.base.clone()),
            assets.clone(),
            &Capabilities::body_generation(),
        )
        .unwrap();
        generate(&resolved).unwrap()
    };
    let young = varied(0.0, None);
    let old = varied(1.0, None);
    assert_eq!(
        young.logical_positions.len(),
        generated.logical_positions.len()
    );
    assert_eq!(young.body.indices, generated.body.indices);
    assert_eq!(old.body.render_to_logical, generated.body.render_to_logical);
    assert_ne!(
        logical_position_digest(&young.logical_positions),
        logical_position_digest(&old.logical_positions)
    );
    assert!(
        young
            .logical_positions
            .iter()
            .all(|value| value.is_finite())
    );
    assert!(old.logical_positions.iter().all(|value| value.is_finite()));
    let paired = model
        .controls
        .iter()
        .find(|(id, spec)| {
            spec.kind == ControlKind::Paired
                && assets
                    .targets
                    .targets
                    .get(&assets.program.details[*id].positive)
                    .is_some_and(|deltas| !deltas.is_empty())
        })
        .unwrap();
    let paired_result = varied(0.5, Some((paired.0.as_str(), paired.1.range.max)));
    assert_ne!(
        logical_position_digest(&paired_result.logical_positions),
        logical_position_digest(&generated.logical_positions)
    );
    assert_eq!(
        paired_result.body.indices.len(),
        generated.body.indices.len()
    );
    assert!(
        paired_result
            .logical_positions
            .iter()
            .all(|value| value.is_finite())
    );
    let single = model
        .controls
        .iter()
        .find(|(id, spec)| {
            spec.kind == ControlKind::Single
                && assets
                    .targets
                    .targets
                    .get(&assets.program.details[*id].positive)
                    .is_some_and(|deltas| !deltas.is_empty())
        })
        .unwrap();
    let single_result = varied(0.5, Some((single.0.as_str(), single.1.range.max)));
    assert_ne!(
        logical_position_digest(&single_result.logical_positions),
        logical_position_digest(&generated.logical_positions)
    );
    assert_eq!(single_result.logical_positions.len(), 19158);
    assert!(
        single_result
            .logical_positions
            .iter()
            .all(|value| value.is_finite())
    );
    let adult =
        HumanRecipe::from_json(include_str!("../../../assets/humans/adult.human.json")).unwrap();
    assert_eq!(
        adult
            .check_capabilities(&Capabilities::body_generation())
            .unwrap_err()
            .code,
        human_core::ErrorCode::HumanUnsupportedFeature
    );
}

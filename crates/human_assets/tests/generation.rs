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
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn real_package_binds_every_control_and_deforms_from_the_base() {
    let root = package_root();
    let package = ValidatedPackage::open(
        &root.join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model_id = "human.core/models/hm08".parse().unwrap();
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
    assert_eq!(generated.logical_positions.len(), 18958);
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
    assert_eq!(single_result.logical_positions.len(), 18958);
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

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn hair_keys_follow_the_shape_and_the_generator() {
    use human_assets::generate::{assemble, capabilities};
    use human_core::{ContentDigest, ErrorCode};
    use serde_json::{Value, json};
    let root = package_root();
    let package = ValidatedPackage::open(
        &root.join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model_id = "human.core/models/hm08".parse().unwrap();
    let imported = package.load_model(&model_id).unwrap();
    let targets = package.load_targets(&model_id).unwrap();
    let assets = body_assets(&imported, &targets).unwrap();
    let catalog = Arc::new(merge_catalogs(std::slice::from_ref(&package)).unwrap());
    let model = Arc::new(imported.base.clone());
    human_core::hair::check_scalp(&model).unwrap();
    let resolve = |hair: Value, capabilities: &Capabilities| {
        let mut recipe: Value =
            serde_json::from_str(include_str!("../../../assets/humans/default.human.json"))
                .unwrap();
        recipe["hair"] = hair;
        ResolvedHuman::with_body(
            HumanRecipe::from_json(&recipe.to_string()).unwrap(),
            catalog.clone(),
            model.clone(),
            assets.clone(),
            capabilities,
        )
    };
    let supplied = capabilities();
    assert_eq!(supplied.hair_generator, Some(bevy_human_hair::generator()));
    let styled = resolve(json!({"style": "loose_waves"}), &supplied).unwrap();
    assert_eq!(styled.hair_generator, supplied.hair_generator);
    let keys = styled.product_keys().unwrap();
    assert!(keys.hair.is_some());
    // Colour and gray keep the build and each product.
    let coloured = resolve(
        json!({"style": "loose_waves", "tint": "#54382b", "gray": 0.3}),
        &supplied,
    )
    .unwrap();
    assert_eq!(coloured.build_key, styled.build_key);
    assert_eq!(coloured.product_keys().unwrap(), keys);
    // Another shape keeps the body.
    let longer = resolve(json!({"style": "loose_waves", "length": 1.2}), &supplied).unwrap();
    let longer_keys = longer.product_keys().unwrap();
    assert_ne!(longer.build_key, styled.build_key);
    assert_ne!(longer_keys.hair, keys.hair);
    assert_eq!(
        (longer_keys.body, longer_keys.rig, longer_keys.coverage),
        (keys.body, keys.rig, keys.coverage)
    );
    // Another generator builds other hair on the same body.
    let next = Capabilities {
        hair_generator: Some(ContentDigest::of(b"a later hair generator")),
        ..supplied
    };
    let later = resolve(json!({"style": "loose_waves"}), &next).unwrap();
    let later_keys = later.product_keys().unwrap();
    assert_ne!(later.build_key, styled.build_key);
    assert_ne!(later_keys.hair, keys.hair);
    assert_eq!(later_keys.body, keys.body);
    // Without a generator there is no build with hair.
    let error = resolve(
        json!({"style": "loose_waves"}),
        &Capabilities::rigged_generation(),
    )
    .err()
    .unwrap();
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanUnsupportedFeature, "/hair")
    );
    // A bare scalp has no hair key and does not depend on the generator.
    let bare = resolve(Value::Null, &supplied).unwrap();
    assert_eq!(bare.product_keys().unwrap().hair, None);
    assert_eq!(
        bare.build_key,
        resolve(Value::Null, &next).unwrap().build_key
    );
    let result = assemble(&styled, None).unwrap();
    let built = &result.generated;
    #[cfg(feature = "ips")]
    {
        let hair = result.hair.as_ref().unwrap();
        assert_eq!(hair.surfaces.len(), 4);
        assert!(hair.surfaces.iter().all(|s| s.weights.is_empty()));
        assert!(built.diagnostics.iter().all(|d| d.pointer != "/hair"));
        let part = built.attachments.last().unwrap();
        assert_eq!(part.asset, bevy_human_hair::asset());
        assert_eq!(
            part.geometry.positions.len(),
            hair.surfaces
                .iter()
                .map(|s| s.positions.len())
                .sum::<usize>()
        );
        assert!(built.rest_bounds.min.cmple(hair.bounds.min).all());
        assert!(built.rest_bounds.max.cmpge(hair.bounds.max).all());
        let again = assemble(&coloured, Some(&result)).unwrap();
        assert!(Arc::ptr_eq(hair, again.hair.as_ref().unwrap()));
        // A scripted change to the wave amplitude moves the 3D lock on the same head.
        let straight = resolve(json!({"style":"loose_waves","curl":0}), &supplied).unwrap();
        let other = assemble(&straight, Some(&result)).unwrap().hair.unwrap();
        assert_eq!(hair.bindings, other.bindings);
        assert_ne!(hair.guides[0].knots, other.guides[0].knots);
        for (binding, guide) in hair.bindings.iter().zip(&hair.guides) {
            assert!((binding.barycentric.iter().sum::<f32>() - 1.).abs() < 1e-5);
            let p = binding
                .vertices
                .iter()
                .zip(binding.barycentric)
                .map(|(&i, w)| built.logical_positions[i as usize] * w)
                .sum::<human_core::Vec3>();
            assert!(
                guide.knots[0].distance(p) < 0.006,
                "guide {} lifted off scalp",
                guide.id
            );
        }
        for layer in &hair.surfaces {
            let count = layer.positions.len();
            assert!(layer.indices.iter().all(|&i| (i as usize) < count));
            for &[a, b, c] in layer.indices.as_chunks::<3>().0 {
                let [a, b, c] = [a, b, c].map(|i| i as usize);
                let p = &layer.positions;
                let n = &layer.normals;
                assert!((p[b] - p[a]).cross(p[c] - p[a]).dot(n[a] + n[b] + n[c]) > 0.);
            }
            assert_eq!(count, layer.locks.len());
            assert_eq!(count, layer.guides.len());
            assert_eq!(count, layer.arc.len());
            assert_eq!(count, layer.offsets.len());
            assert!(layer.normals.iter().all(|n| n.is_normalized()));
            assert!(layer.tangents.iter().flatten().all(|x| x.is_finite()));
            assert!(
                layer
                    .uvs
                    .iter()
                    .all(|uv| uv.min_element() >= 0. && uv.max_element() <= 1.)
            );
        }
    }
    #[cfg(not(feature = "ips"))]
    assert!(
        built
            .diagnostics
            .iter()
            .any(|d| d.pointer == "/hair" && d.code == ErrorCode::HumanUnsupportedFeature)
    );
    let plain = assemble(&bare, None).unwrap();
    let plain = &plain.generated;
    assert!(plain.diagnostics.iter().all(|d| d.pointer != "/hair"));
    assert_eq!(
        logical_position_digest(&built.logical_positions),
        logical_position_digest(&plain.logical_positions)
    );
}

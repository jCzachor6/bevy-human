//! Qualification of our native fitting rules on selected real assets. No source runtime or output oracle.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets, generate::outfit_assets, package::merge_catalogs,
};
use human_core::{
    AssetId, Capabilities, HumanRecipe,
    build::{GeneratedHuman, ResolvedHuman, generate},
    geometry::RenderGeometry,
    recipe::Origin,
};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

fn assert_surface(surface: &RenderGeometry) {
    assert_eq!(surface.positions.len(), surface.normals.len());
    assert_eq!(surface.positions.len(), surface.uvs.len());
    assert!(surface.positions.iter().all(|p| p.is_finite()));
    assert!(
        surface
            .normals
            .iter()
            .all(|n| n.is_finite() && (n.length() - 1.0).abs() < 1e-4)
    );
    assert!(surface.uvs.iter().all(|uv| uv.is_finite()));
    assert!(
        surface
            .indices
            .iter()
            .all(|i| (*i as usize) < surface.positions.len())
    );
    let mut copies = BTreeMap::new();
    for (index, logical) in surface.render_to_logical.iter().enumerate() {
        if let Some((position, normal)) =
            copies.insert(*logical, (surface.positions[index], surface.normals[index]))
        {
            assert_eq!(position, surface.positions[index], "UV seam copy detached");
            assert_eq!(
                normal, surface.normals[index],
                "smooth UV seam changed its normal"
            );
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with mh2.core and human.wardrobe"]
fn selected_real_assets_fit_the_declared_corpus_layers_and_proxy() {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let packages = vec![
        ValidatedPackage::open(
            &root.join("mh2.core/4f00e666-hm08-v1/manifest.human.pack.json"),
            &PackageLimits::default(),
        )
        .unwrap(),
        ValidatedPackage::open(
            &root.join("human.wardrobe/system-20240414-hm08-v1/manifest.human.pack.json"),
            &PackageLimits::default(),
        )
        .unwrap(),
    ];
    let catalog = Arc::new(merge_catalogs(&packages).unwrap());
    let id: AssetId = "mh2.core/models/hm08".parse().unwrap();
    let imported = packages[0].load_model(&id).unwrap();
    let base_before = imported.base.logical_positions.clone();
    let assets = body_assets(&imported, &packages[0].load_targets(&id).unwrap()).unwrap();
    let run = |recipe: HumanRecipe| -> GeneratedHuman {
        let checked = recipe.validate().unwrap();
        let outfit = outfit_assets(&packages, &checked, &imported.base).unwrap();
        let mut resolved = ResolvedHuman::with_body(
            checked,
            Arc::clone(&catalog),
            Arc::new(imported.base.clone()),
            assets.clone(),
            &Capabilities::dressed_generation(),
        )
        .unwrap();
        resolved.outfit = Some(Arc::new(outfit));
        generate(&resolved).unwrap()
    };
    let default = HumanRecipe::from_json(include_str!("../../../assets/humans/dressed.human.json"))
        .unwrap()
        .into_recipe();
    let dressed = run(default.clone());
    assert_eq!(dressed.logical_positions.len(), 19158);
    assert_eq!(dressed.attachments.len(), 7);
    assert!(!dressed.masked_body_indices.is_empty());
    // The full helper surface remains available, but its extra triangles are absent from production.
    assert!(dressed.base_surface.indices.len() > dressed.body.indices.len());
    let visible: std::collections::BTreeSet<_> = imported
        .base
        .visible_body_vertices
        .iter()
        .copied()
        .collect();
    assert!(
        dressed
            .body
            .indices
            .iter()
            .all(|i| visible.contains(&dressed.body.render_to_logical[*i as usize]))
    );
    assert_surface(&dressed.body);
    for part in &dressed.attachments {
        assert_surface(&part.geometry);
    }

    for text in [
        include_str!("../../../assets/humans/dressed-short.human.json"),
        include_str!("../../../assets/humans/dressed-tall.human.json"),
        include_str!("../../../assets/humans/dressed-heavy.human.json"),
        include_str!("../../../assets/humans/dressed-long-arms.human.json"),
    ] {
        let human = run(HumanRecipe::from_json(text).unwrap().into_recipe());
        assert_eq!(human.attachments.len(), 7);
        assert_surface(&human.body);
        for part in &human.attachments {
            assert_surface(&part.geometry);
        }
        assert!(human.rest_bounds.min.is_finite() && human.rest_bounds.max.is_finite());
    }
    // The second real eye asset uses the same slot and shared fitting path.
    let mut high_eyes = default.clone();
    high_eyes.attachments[0].asset = "mh2.core/eyes/2c12f43b-1303-432c-b7ce-d78346baf2e6"
        .parse()
        .unwrap();
    let high = run(high_eyes);
    for part in &high.attachments {
        assert_surface(&part.geometry);
    }

    let mut source_recipe = default.clone();
    source_recipe.geometry.origin = Origin::Source;
    let source = run(source_recipe);
    let shift = dressed.logical_positions[0] - source.logical_positions[0];
    assert!(shift.x.abs() < 1e-6 && shift.z.abs() < 1e-6);
    for (feet, source) in dressed.attachments.iter().zip(&source.attachments) {
        for (feet, source) in feet
            .geometry
            .positions
            .iter()
            .zip(&source.geometry.positions)
        {
            assert!((*feet - *source - shift).length() < 3e-6);
        }
    }
    let proxy = run(HumanRecipe::from_json(include_str!(
        "../../../assets/humans/dressed-proxy.human.json"
    ))
    .unwrap()
    .into_recipe());
    assert_eq!(proxy.logical_positions, dressed.logical_positions);
    assert!(proxy.body.positions.len() < dressed.body.positions.len());
    assert_surface(&proxy.body);
    for (original, replaced) in dressed.attachments.iter().zip(&proxy.attachments) {
        assert_eq!(original.geometry.positions, replaced.geometry.positions);
    }

    let layers_recipe = HumanRecipe::from_json(include_str!(
        "../../../assets/humans/dressed-layers.human.json"
    ))
    .unwrap()
    .into_recipe();
    let layers = run(layers_recipe.clone());
    let inner_id: AssetId = "human.wardrobe/clothes/casual-suit".parse().unwrap();
    let inner = layers
        .attachments
        .iter()
        .find(|p| p.asset == inner_id)
        .unwrap();
    let mut reversed = layers_recipe;
    reversed.attachments.swap(1, 2);
    let reverse = run(reversed);
    let reverse_inner = reverse
        .attachments
        .iter()
        .find(|p| p.asset == inner_id)
        .unwrap();
    assert!(
        inner.geometry.indices.len() < reverse_inner.geometry.indices.len(),
        "later equal-depth layer must mask the inner real garment"
    );
    assert_eq!(layers.logical_positions, dressed.logical_positions);
    // The upper face band is above the real garments' collar/shoulder masks.
    let head_triangles = dressed
        .body
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|tri| {
            tri.iter()
                .all(|i| dressed.body.positions[*i as usize].y > 1.45)
        })
        .copied()
        .collect::<Vec<_>>();
    assert!(!head_triangles.is_empty());
    let removed = head_triangles
        .iter()
        .find(|tri| !layers.body.indices.as_chunks::<3>().0.contains(tri));
    assert!(
        removed.is_none(),
        "clothes removed an upper triangle: {:?}",
        removed.map(|tri| tri.map(|i| (
            dressed.body.render_to_logical[i as usize],
            dressed.body.positions[i as usize]
        )))
    );

    let mut disabled = default.clone();
    disabled.attachments[1].enabled = false;
    let undressed = run(disabled);
    assert_eq!(undressed.attachments.len(), 6);
    assert!(undressed.body.indices.len() > dressed.body.indices.len());
    assert_eq!(
        base_before, imported.base.logical_positions,
        "source base mutated"
    );
    let mut missing = default;
    missing.attachments[0].asset = "mh2.core/eyes/absent".parse().unwrap();
    assert_eq!(
        missing
            .validate()
            .unwrap()
            .validate_catalog(&catalog, &Capabilities::dressed_generation())
            .unwrap_err()
            .code,
        human_core::ErrorCode::HumanMissingAsset
    );
}

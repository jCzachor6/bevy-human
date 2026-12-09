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
            &root.join("mh2.core/4f00e666-hm08-v2/manifest.human.pack.json"),
            &PackageLimits::default(),
        )
        .unwrap(),
        ValidatedPackage::open(
            &root.join("human.wardrobe/system-20240414-hm08-v2/manifest.human.pack.json"),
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
    // The face parts follow the fitted parts: eyes, lashes, eyebrows. Each has a right
    // side and a left side that is its mirror.
    let face: Vec<_> = dressed.attachments[4..]
        .iter()
        .map(|part| part.asset.as_str())
        .collect();
    assert_eq!(
        face,
        [
            "human.face/parts/eyes",
            "human.face/parts/lashes",
            "human.face/parts/eyebrows"
        ]
    );
    let [eyes, lashes, brows] = [4, 5, 6].map(|index| &dressed.attachments[index].geometry);
    // Eyes: the left ball is the right ball moved across the face, with a mirrored image.
    let half = eyes.positions.len() / 2;
    let centre = |range: std::ops::Range<usize>| {
        eyes.positions[range.clone()]
            .iter()
            .sum::<human_core::Vec3>()
            / range.len() as f32
    };
    let (right, left) = (centre(0..half), centre(half..half * 2));
    assert!(right.x < 0.0 && (right.x + left.x).abs() < 1e-4 && (right.y - left.y).abs() < 1e-4);
    for index in 0..half {
        let moved = eyes.positions[index] - right - (eyes.positions[index + half] - left);
        assert!(moved.length() < 1e-4);
        assert!((eyes.uvs[index].x + eyes.uvs[index + half].x - 1.0).abs() < 1e-6);
        assert_eq!(eyes.uvs[index].y, eyes.uvs[index + half].y);
    }
    // The gaze axis is at the image centre, and the iris keeps its radius in the image.
    assert_eq!(eyes.uvs[0], human_core::Vec2::splat(0.5));
    // Lashes: two strips of 5 by 12 and 5 by 13 vertices for each eye. Brows: a shell on
    // the skin. The left side has the mirrored positions and the same image coordinates.
    assert_eq!(lashes.positions.len(), 2 * (5 * 12 + 5 * 13));
    for part in [lashes, brows] {
        let half = part.positions.len() / 2;
        assert_eq!(half * 2, part.positions.len());
        for index in 0..half {
            let mirrored = part.positions[index] * human_core::Vec3::new(-1.0, 1.0, 1.0);
            let twin = (half..half * 2)
                .find(|other| part.positions[*other].distance(mirrored) < 2e-4)
                .unwrap_or_else(|| panic!("vertex {index} has no mirror vertex"));
            assert!(part.uvs[index].distance(part.uvs[twin]) < 1e-4);
        }
        assert!(part.uvs.iter().any(|uv| uv.x < 0.2) && part.uvs.iter().any(|uv| uv.x > 0.8));
    }
    // An image shows its part on the right side of the character, seen from the front:
    // on that side (negative X) the image runs to its right edge toward the nose.
    for part in [eyes, lashes, brows] {
        let half = part.positions.len() / 2;
        let by_x = |index: &usize| part.positions[*index].x;
        let outer = (0..half)
            .min_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        let inner = (0..half)
            .max_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        assert!(
            part.positions[inner].x < 0.0,
            "the right side is at negative X"
        );
        assert!(part.uvs[inner].x > part.uvs[outer].x + 0.5);
        // The left side is the mirror: there the image runs to its right edge toward
        // the nose too, which is the direction of negative X.
        let outer = (half..half * 2)
            .max_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        let inner = (half..half * 2)
            .min_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        assert!(part.positions[inner].x > 0.0);
        assert!(part.uvs[inner].x > part.uvs[outer].x + 0.5);
    }
    // The upper lashes use the top half of the image, the lower lashes the bottom half.
    assert!(
        lashes.uvs[..60].iter().all(|uv| uv.y < 0.5)
            || lashes.uvs[..65].iter().all(|uv| uv.y < 0.5)
    );
    // A part that the recipe disables is not built.
    let mut plain = default.clone();
    plain.face.eyes.enabled = false;
    plain.face.eyebrows.enabled = false;
    let plain = run(plain);
    assert_eq!(plain.attachments.len(), 5);
    assert_eq!(
        plain.attachments[4].asset.as_str(),
        "human.face/parts/lashes"
    );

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
    reversed.attachments.swap(0, 1);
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
    disabled.attachments[0].enabled = false;
    let undressed = run(disabled);
    assert_eq!(undressed.attachments.len(), 6);
    assert!(undressed.body.indices.len() > dressed.body.indices.len());
    assert_eq!(
        base_before, imported.base.logical_positions,
        "source base mutated"
    );
    let mut missing = default;
    missing.attachments[0].asset = "human.wardrobe/clothes/absent".parse().unwrap();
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

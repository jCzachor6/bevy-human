//! Qualification of our native fitting rules on selected real assets. No source runtime or output oracle.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    generate::{capabilities, outfit_assets},
    package::merge_catalogs,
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
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe"]
fn selected_real_assets_fit_the_declared_corpus_layers_and_proxy() {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let packages = vec![
        ValidatedPackage::open(
            &root.join("human.core/hm08-v1/manifest.human.pack.json"),
            &PackageLimits::default(),
        )
        .unwrap(),
        ValidatedPackage::open(
            &root.join("human.wardrobe/generated-hm08-v3/manifest.human.pack.json"),
            &PackageLimits::default(),
        )
        .unwrap(),
    ];
    let catalog = Arc::new(merge_catalogs(&packages).unwrap());
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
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
            &capabilities(),
        )
        .unwrap();
        resolved.outfit = Some(Arc::new(outfit));
        generate(&resolved).unwrap()
    };
    let default = HumanRecipe::from_json(include_str!("../../../assets/humans/dressed.human.json"))
        .unwrap()
        .into_recipe();
    let dressed = run(default.clone());
    assert_eq!(dressed.logical_positions.len(), 18958);
    // Five generated garments and the five face parts.
    assert_eq!(dressed.attachments.len(), 10);
    assert!(!dressed.masked_body_indices.is_empty());
    // The full helper surface remains available, but its extra triangles are absent from production.
    assert!(dressed.base_surface.indices.len() > dressed.body.coarse.len());
    let logical = dressed.logical_positions.len() as u32;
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
            .map(|i| dressed.body.render_to_logical[*i as usize])
            .all(|vertex| vertex >= logical || visible.contains(&vertex))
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
        assert_eq!(human.attachments.len(), 10);
        assert_surface(&human.body);
        for part in &human.attachments {
            assert_surface(&part.geometry);
        }
        assert!(human.rest_bounds.min.is_finite() && human.rest_bounds.max.is_finite());
    }
    // The face parts follow the fitted parts: eyes, lashes, eyebrows, teeth, tongue.
    // Both sides use one atlas. The brow hairs have small differences.
    let face: Vec<_> = dressed.attachments[5..]
        .iter()
        .map(|part| part.asset.as_str())
        .collect();
    assert_eq!(
        face,
        [
            "human.face/parts/eyes",
            "human.face/parts/lashes",
            "human.face/parts/eyebrows",
            "human.face/parts/teeth",
            "human.face/parts/tongue"
        ]
    );
    let [eyes, lashes, brows, teeth, tongue] =
        [5, 6, 7, 8, 9].map(|index| &dressed.attachments[index].geometry);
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
    let fitted = human_core::face::fitted_eyes(&dressed.attachments).unwrap();
    let anchors =
        human_core::face::eye_anchors(&imported.base, &dressed.logical_positions).unwrap();
    for (eye, center) in fitted.into_iter().zip(anchors) {
        assert!(eye.center.distance(center) < 1e-6);
        assert!((0.2..0.9).contains(&eye.opening.unwrap()));
    }
    // Both eyes share the two root strips and atlas tiles. Only the raised
    // fans and fine hairs have independent lean, length and root jitter.
    const BEDS: usize = 5 * (12 + 13);
    let reflect = human_core::Vec3::new(-1.0, 1.0, 1.0);
    let half = lashes.positions.len() / 2;
    assert!((half - BEDS).is_multiple_of(10));
    assert!((47..=78).contains(&((half - BEDS) / 10)));
    assert_eq!(lashes.uvs[..half], lashes.uvs[half..]);
    let distance = |i: usize| (lashes.positions[i] * reflect).distance(lashes.positions[half + i]);
    assert!((0..BEDS).all(|i| distance(i) < 2e-4));
    assert!((BEDS..half).any(|i| distance(i) > 2e-4));
    // The brow mesh has the same triangle layout as the mesh for the painter.
    // The roots follow the same arch. The hairs on each side vary independently.
    let atlas = human_core::face::eyebrows::BrowShape::from_face(&default.face).region_mesh();
    let half = brows.positions.len() / 2;
    assert_eq!(brows.uvs[..half], brows.uvs[half..]);
    assert_eq!(brows.indices.len(), 2 * atlas.corners.len());
    for (&index, &uv) in brows.indices.iter().zip(&atlas.corners) {
        assert_eq!(brows.uvs[index as usize].to_array(), uv);
    }
    let mirror_distance =
        |i: usize| (brows.positions[i] * reflect).distance(brows.positions[i + half]);
    let roots = &atlas.regions[0];
    assert_eq!(roots.name, "roots");
    for &(triangle, _) in &roots.triangles {
        let start = triangle as usize * 3;
        for &i in &brows.indices[start..start + 3] {
            assert!(mirror_distance(i as usize) < 2e-4);
        }
    }
    assert!((0..half).any(|i| mirror_distance(i) > 2e-4));
    assert!(
        brows
            .uvs
            .iter()
            .all(|uv| uv.min_element() >= 0.0 && uv.max_element() <= 1.0)
    );
    // An image shows its part on the right side of the character, seen from the front:
    // on that side (negative X) the image runs to its right edge toward the nose.
    for (part, count) in [(eyes, eyes.positions.len() / 2), (lashes, BEDS)] {
        let half = part.positions.len() / 2;
        let by_x = |index: &usize| part.positions[*index].x;
        let outer = (0..count)
            .min_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        let inner = (0..count)
            .max_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        assert!(
            part.positions[inner].x < 0.0,
            "the right side is at negative X"
        );
        assert!(part.uvs[inner].x > part.uvs[outer].x + 0.5);
        // The left side is the mirror: there the image runs to its right edge toward
        // the nose too, which is the direction of negative X.
        let outer = (half..half + count)
            .max_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        let inner = (half..half + count)
            .min_by(|a, b| by_x(a).total_cmp(&by_x(b)))
            .unwrap();
        assert!(part.positions[inner].x > 0.0);
        assert!(part.uvs[inner].x > part.uvs[outer].x + 0.5);
    }
    // The contact shade lies between the two beds. Raised strands start
    // below both beds and must never sample the shade.
    for eye in lashes.uvs.chunks_exact(lashes.uvs.len() / 2) {
        let columns = eye.iter().position(|uv| uv.x == 0.).unwrap() + 1;
        assert!(matches!(columns, 12 | 13));
        let (upper, lower) = eye[..BEDS].split_at(columns * 5);
        assert!(upper[..columns].iter().all(|uv| uv.y == 107.5 / 512.));
        assert!(
            upper[columns..2 * columns]
                .iter()
                .all(|uv| uv.y == 76.5 / 512.)
        );
        assert!(upper[columns..].iter().all(|uv| uv.y <= 76.5 / 512.));
        let columns = lower.len() / 5;
        assert!(lower[..columns].iter().all(|uv| uv.y == 109.5 / 512.));
        assert!(
            lower[columns..2 * columns]
                .iter()
                .all(|uv| uv.y == 117.5 / 512.)
        );
        assert!(
            lower[columns..]
                .iter()
                .all(|uv| (117.5 / 512. ..=187.5 / 512.).contains(&uv.y))
        );
        assert!(
            eye[BEDS..]
                .iter()
                .all(|uv| (192. / 512. ..=1.).contains(&uv.y))
        );
    }
    // At L1 there are still separate fans. At L2 only the root strips
    // remain. Each triangle must stay in one of these two atlas areas.
    use human_core::{
        face::FaceKind,
        lod::{DetailLevel, SurfaceKind, reduce},
    };
    let mut previous = lashes.indices.len();
    for level in [DetailLevel::L1, DetailLevel::L2] {
        let part = reduce(lashes, &[], SurfaceKind::Face(FaceKind::Lashes), level)
            .unwrap()
            .geometry;
        assert_surface(&part);
        assert!(part.indices.len() < previous);
        previous = part.indices.len();
        let raised = |i: u32| part.uvs[i as usize].y >= 192. / 512.;
        assert_eq!(
            part.indices.iter().copied().any(raised),
            level == DetailLevel::L1
        );
        for &[a, b, c] in part.indices.as_chunks::<3>().0 {
            assert!(raised(a) == raised(b) && raised(a) == raised(c));
        }
    }
    // Teeth: seven rows of 17 vertices for each arch: three rows of the wall, two of the
    // biting face, two of the inner face. The upper arch is first and uses the top half
    // of the image, up to the row of the biting edge; the lower arch uses the bottom half.
    const ARCH: usize = 7 * 17;
    assert_eq!(teeth.positions.len(), 2 * ARCH);
    assert_eq!(teeth.indices.len(), 2 * 4 * 16 * 6);
    let (upper, lower) = teeth.uvs.split_at(ARCH);
    assert!(upper.iter().all(|uv| uv.y > 0.0 && uv.y <= 59.0 / 128.0));
    assert!(lower.iter().all(|uv| uv.y < 1.0 && uv.y >= 69.0 / 128.0));
    let height = |range: std::ops::Range<usize>| {
        teeth.positions[range.clone()]
            .iter()
            .map(|position| position.y)
            .sum::<f32>()
            / range.len() as f32
    };
    assert!(height(0..ARCH) > height(ARCH..2 * ARCH));
    for arch in 0..2 {
        let row = |row: usize| {
            let first = arch * ARCH + row * 17;
            height(first..first + 17)
        };
        // Each gum row is the row farthest from the biting edge, in space and in the image.
        let gum = (row(0) - row(2)).abs();
        assert!(gum > 0.008 && gum > (row(1) - row(2)).abs());
        let from_middle = |row: usize| (teeth.uvs[arch * ARCH + row * 17].y - 0.5).abs();
        assert!(from_middle(0) > from_middle(1) && from_middle(1) > from_middle(2));
        // The biting face starts at the biting edge and the inner face at the rim of
        // the biting face, each with normals of its own. The biting face is level.
        for column in 0..17 {
            let at = |row: usize| arch * ARCH + row * 17 + column;
            for (one, other) in [(at(2), at(3)), (at(4), at(5))] {
                assert_eq!(teeth.positions[one], teeth.positions[other]);
                assert_eq!(teeth.uvs[one], teeth.uvs[other]);
                assert!(teeth.normals[one].dot(teeth.normals[other]) < 0.9);
            }
            let (edge, rim) = (teeth.positions[at(3)], teeth.positions[at(4)]);
            assert_eq!(edge.y, rim.y);
            // A thin edge for the incisors and a wide face for the molars.
            let depth = edge.distance(rim);
            let limits = if column == 8 {
                0.001..0.003
            } else {
                0.001..0.012
            };
            assert!(limits.contains(&depth), "column {column}: {depth}");
            let up = if arch == 0 { -1.0 } else { 1.0 };
            assert!(teeth.normals[at(3)].y * up > 0.9, "column {column}");
        }
        let depth = |column: usize| {
            teeth.positions[arch * ARCH + 3 * 17 + column]
                .distance(teeth.positions[arch * ARCH + 4 * 17 + column])
        };
        assert!(depth(0) > 3.0 * depth(8) && depth(16) > 3.0 * depth(8));
    }
    // Tongue: the closed helper volume, 224 quads. The tip is at the top of the image
    // and the root at the bottom.
    assert_eq!(tongue.positions.len(), 226);
    assert_eq!(tongue.indices.len(), 224 * 6);
    let by_z = |a: &usize, b: &usize| tongue.positions[*a].z.total_cmp(&tongue.positions[*b].z);
    let tip = (0..226).max_by(by_z).unwrap();
    let root = (0..226).min_by(by_z).unwrap();
    assert!(tongue.uvs[tip].y < 0.05 && tongue.uvs[root].y > 0.95);
    // For both parts the centre line of the mouth is at the right edge of the image and
    // the far side at the left edge, on the right side and on the left side: a vertex
    // and its mirror vertex show the same place of the image.
    for part in [teeth, tongue] {
        assert!(part.uvs.iter().all(|uv| (0.0..=1.0).contains(&uv.x)));
        let mut on_centre = 0;
        for (index, position) in part.positions.iter().enumerate() {
            if position.x.abs() < 1e-5 {
                on_centre += 1;
                assert!(part.uvs[index].x > 0.999, "vertex {index}");
                continue;
            }
            let mirrored = *position * human_core::Vec3::new(-1.0, 1.0, 1.0);
            let twin = (0..part.positions.len())
                .find(|other| part.positions[*other].distance(mirrored) < 2e-4)
                .unwrap_or_else(|| panic!("vertex {index} has no mirror vertex"));
            assert!(part.uvs[index].distance(part.uvs[twin]) < 1e-4);
        }
        assert!(on_centre >= 8);
        // The left edge of the image is at the side of the part. The arch of the teeth
        // turns in a little at the last molar, so that is not its widest place.
        let widest = part
            .positions
            .iter()
            .map(|position| position.x.abs())
            .fold(0.0, f32::max);
        let far = (0..part.positions.len())
            .min_by(|a, b| part.uvs[*a].x.total_cmp(&part.uvs[*b].x))
            .unwrap();
        assert!(part.uvs[far].x < 1e-4 && part.positions[far].x.abs() > 0.95 * widest);
        for triangle in part.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| part.positions[index as usize]);
            assert!((b - a).cross(c - a).length() > 0.0, "an empty triangle");
        }
    }
    // The lower incisors pass behind the upper incisors: their edge is higher and
    // nearer to the tongue. The last molars of the two arches meet edge to edge.
    let (upper_edge, lower_edge) = (34, ARCH + 34);
    let centre = |first: usize| teeth.positions[first + 8];
    assert!(centre(lower_edge).y > centre(upper_edge).y + 0.0015);
    assert!(centre(lower_edge).z < centre(upper_edge).z - 0.0008);
    for end in [0, 16] {
        let gap = teeth.positions[upper_edge + end].y - teeth.positions[lower_edge + end].y;
        assert!((0.0..0.002).contains(&gap), "{gap}");
    }
    // The tongue faces out: its signed volume is positive.
    let middle = tongue.positions.iter().sum::<human_core::Vec3>() / 226.0;
    let volume: f32 = tongue
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|index| tongue.positions[index as usize] - middle);
            a.dot(b.cross(c))
        })
        .sum();
    assert!(volume > 0.0);
    // The front of the upper teeth faces the front of the character.
    let front = (0..51)
        .max_by(|a, b| teeth.positions[*a].z.total_cmp(&teeth.positions[*b].z))
        .unwrap();
    assert!(teeth.normals[front].z > 0.9);
    // A part that the recipe disables is not built.
    let mut plain = default.clone();
    plain.face.eyes.enabled = false;
    plain.face.eyebrows.enabled = false;
    plain.face.tongue.enabled = false;
    let plain = run(plain);
    assert_eq!(plain.attachments.len(), 7);
    assert_eq!(
        [5, 6].map(|index| plain.attachments[index].asset.as_str()),
        ["human.face/parts/lashes", "human.face/parts/teeth"]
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
    // The tunic masks the waistband and the boots mask the cuffs. Only
    // their declared helper masks can remove triangles from the trousers.
    let outfit = outfit_assets(
        &packages,
        &layers_recipe.clone().validate().unwrap(),
        &imported.base,
    )
    .unwrap();
    let inner_id: AssetId = "human.wardrobe/clothes/trousers".parse().unwrap();
    let mut trousers_only = layers_recipe.clone();
    trousers_only
        .attachments
        .retain(|attachment| attachment.asset == inner_id);
    let single = run(trousers_only);
    let inner = layers
        .attachments
        .iter()
        .find(|p| p.asset == inner_id)
        .unwrap();
    let reverse_inner = single
        .attachments
        .iter()
        .find(|p| p.asset == inner_id)
        .unwrap();
    let mut mask = vec![false; base_before.len()];
    for garment in [
        "human.wardrobe/clothes/tunic",
        "human.wardrobe/clothes/shoes",
    ] {
        let id: AssetId = garment.parse().unwrap();
        for &vertex in &outfit.attachments[&id].delete_vertices {
            mask[vertex as usize] = true;
        }
    }
    let mut expected = reverse_inner.geometry.clone();
    human_core::attachment::mask_fitted(
        &mut expected,
        &outfit.attachments[&inner_id].bindings,
        &mask,
        None,
    )
    .unwrap();
    assert!(
        !expected.indices.is_empty()
            && expected.indices.len() < reverse_inner.geometry.indices.len()
    );
    assert_eq!(inner.geometry.indices, expected.indices);
    assert_eq!(inner.geometry.positions, reverse_inner.geometry.positions);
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
    assert_eq!(undressed.attachments.len(), 9);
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

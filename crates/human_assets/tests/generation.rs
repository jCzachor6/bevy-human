//! Real-package generation. Ignored unless HUMAN_TEST_PACKAGE_ROOT points at assets/packs.
use bevy_human_hair::{HairKind, HairStyle};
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
    // The drawn surface has four quads for each polygon and still meets the logical vertices:
    // what is built on them sits on it. The rings of the eyelids need a tenth of a millimetre.
    let body = &generated.body;
    assert_eq!(body.indices.len(), 13_378 * 4 * 6);
    assert_eq!(body.coarse.len(), 13_378 * 6);
    let eyes = human_core::face::eye_anchors(&imported.base, &generated.logical_positions).unwrap();
    let mut errors = Vec::new();
    for (position, vertex) in body.positions.iter().zip(&body.render_to_logical) {
        let Some(own) = generated.logical_positions.get(*vertex as usize) else {
            continue;
        };
        let error = own.distance(*position);
        let lid = eyes.iter().any(|eye| eye.distance(*own) < 0.021);
        assert!(error < if lid { 1.2e-4 } else { 6e-4 }, "{vertex}: {error}");
        errors.push(error);
    }
    errors.sort_by(f32::total_cmp);
    assert!(errors.len() > 14_000 && errors[errors.len() * 9 / 10] < 1.2e-4);
    assert!(
        body.normals
            .iter()
            .all(|normal| (normal.length() - 1.0).abs() < 1e-4)
    );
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
    let young = varied(0.5, None);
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

/// The sizes of a default body come from a survey of people, see `docs/bodies.md`.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn an_average_adult_has_the_sizes_of_people() {
    use human_core::Vec3;
    let package = ValidatedPackage::open(
        &package_root().join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model_id = "human.core/models/hm08".parse().unwrap();
    let imported = package.load_model(&model_id).unwrap();
    let targets = package.load_targets(&model_id).unwrap();
    let assets = body_assets(&imported, &targets).unwrap();
    let catalog = Arc::new(merge_catalogs(std::slice::from_ref(&package)).unwrap());
    let controls = &catalog.models[&model_id].controls;
    for (control, _) in human_core::profile::hm08::calibration::shares(&Default::default()) {
        assert!(controls.contains_key(control), "{control} is no control");
        assert!(!control.starts_with("head/"), "the head stays as it is");
    }
    let model = Arc::new(imported.base.clone());
    // The means of ANSUR II for its lean people: the stature, and as parts of it the crotch, the hip
    // bone, the lowest rib and the foot.
    for (gender, [stature, crotch, hip, rib, foot]) in [
        (1.0, [1.758, 0.485, 0.606, 0.637, 0.154]),
        (0.0, [1.625, 0.481, 0.610, 0.647, 0.150]),
    ] {
        let mut recipe =
            HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json"))
                .unwrap()
                .into_recipe();
        recipe.body.gender = gender;
        let resolved = ResolvedHuman::with_body(
            recipe.validate().unwrap(),
            catalog.clone(),
            model.clone(),
            assets.clone(),
            &Capabilities::body_generation(),
        )
        .unwrap();
        let points = generate(&resolved).unwrap().logical_positions;
        let floor = points[..13380].iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let tall = points[..13380].iter().map(|p| p.y).fold(f32::MIN, f32::max) - floor;
        assert!((tall - stature).abs() < 0.02, "a stature of {tall} m");
        let body: Vec<Vec3> = points[..13380]
            .iter()
            .map(|point| (*point - Vec3::Y * floor) / tall)
            .collect();
        // The extent of the points in a layer, away from the arms.
        let extent = |low: f32, high: f32| {
            let layer = body
                .iter()
                .filter(|p| p.y > low && p.y < high && p.x.abs() < 0.14);
            layer.fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(*p), b.max(*p)])
        };
        let middle = body
            .iter()
            .filter(|p| p.x.abs() < 0.0025 && p.y > 0.3 && p.y < 0.6);
        let between = middle.map(|p| p.y).fold(f32::MAX, f32::min);
        assert!(
            (between - crotch).abs() < 0.01,
            "the crotch is at {between}"
        );
        // The waist is the narrowest place between the hip bones and the ribs.
        let breadth = |part: &f32| {
            let [a, b] = extent(part - 0.007, part + 0.007);
            b.x - a.x
        };
        let waist = (57..70).map(|part| part as f32 / 100.0);
        let waist = waist
            .min_by(|a, b| breadth(a).total_cmp(&breadth(b)))
            .unwrap();
        assert!(
            waist > hip + 0.01 && waist < rib + 0.01,
            "the waist is at {waist}"
        );
        let sole = body.iter().filter(|p| p.y < 0.023 && p.x > 0.0);
        let [heel, toes] = sole.fold([f32::MAX, f32::MIN], |[a, b], p| [a.min(p.z), b.max(p.z)]);
        assert!(
            (toes - heel - foot).abs() < 0.006,
            "a foot of {}",
            toes - heel
        );
    }
}

/// The upper back of a standing adult bends by 20 to 45 degrees, and that of an old one by some
/// more. A measure of the chest can push out the back behind it, and then it looks like a hump.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn no_ready_body_has_a_hump() {
    use human_core::Vec3;
    let package = ValidatedPackage::open(
        &package_root().join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model_id = "human.core/models/hm08".parse().unwrap();
    let imported = package.load_model(&model_id).unwrap();
    let targets = package.load_targets(&model_id).unwrap();
    let assets = body_assets(&imported, &targets).unwrap();
    let catalog = Arc::new(merge_catalogs(std::slice::from_ref(&package)).unwrap());
    let model = Arc::new(imported.base.clone());
    let joint = |name: &str| {
        let ids = &model.groups[&format!("joint-{name}")];
        let places = ids.iter().map(|id| model.logical_positions[*id as usize]);
        places.sum::<Vec3>() / ids.len() as f32
    };
    // The middle line of the back, from the neck down to the pelvis.
    let (top, low) = (joint("neck").y + 0.045, joint("pelvis").y - 0.02);
    let front = joint("spine-2").z - 0.025;
    let mut line: Vec<usize> = (0..13380)
        .filter(|id| {
            let p = model.logical_positions[*id];
            p.x.abs() < 1e-4 && p.y > low && p.y < top && p.z < front
        })
        .collect();
    let height = |id: &usize| model.logical_positions[*id].y;
    line.sort_by(|a, b| height(b).total_cmp(&height(a)));
    let person =
        HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json")).unwrap();
    for folder in ["bodies", "cast"] {
        let folder = format!(
            "{}/../../assets/humans/{folder}",
            env!("CARGO_MANIFEST_DIR")
        );
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let whole: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let figure =
                serde_json::json!({ "body": whole["body"], "modifiers": whole["modifiers"] });
            let recipe = person
                .recipe()
                .clone()
                .with_fragment(&figure.to_string())
                .unwrap();
            let old = recipe.recipe().body.age > 0.8;
            let resolved = ResolvedHuman::with_body(
                recipe,
                catalog.clone(),
                model.clone(),
                assets.clone(),
                &Capabilities::body_generation(),
            )
            .unwrap();
            let points = generate(&resolved).unwrap().logical_positions;
            let back: Vec<Vec3> = line.iter().map(|id| points[*id]).collect();
            let mut way = vec![0.0];
            for pair in back.windows(2) {
                way.push(way[way.len() - 1] + pair[0].distance(pair[1]));
            }
            let length = way[way.len() - 1];
            let at = |place: f32| {
                let k = way.partition_point(|w| *w < place).clamp(1, way.len() - 1);
                let share = (place - way[k - 1]) / (way[k] - way[k - 1]);
                back[k - 1].lerp(back[k], share.clamp(0.0, 1.0))
            };
            // How steeply the line goes to the back on the way down, over 5 cm.
            let slope = |part: i32| {
                let middle = part as f32 / 100.0 * length;
                let (a, b) = (at(middle - 0.025), at(middle + 0.025));
                (a.z - b.z).atan2(a.y - b.y).to_degrees()
            };
            let out = (5..45).map(slope).fold(f32::MIN, f32::max);
            let back_in = (30..90).map(slope).fold(f32::MAX, f32::min);
            let bend = out - back_in;
            let most = if old { 55.0 } else { 45.0 };
            assert!(
                (20.0..most).contains(&bend),
                "{name}: the back bends by {bend} degrees"
            );
        }
    }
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
    assert!(keys.hair.contains_key(&HairKind::Scalp));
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
    assert!(bare.product_keys().unwrap().hair.is_empty());
    assert_eq!(
        bare.build_key,
        resolve(Value::Null, &next).unwrap().build_key
    );
    let result = assemble(&styled, None).unwrap();
    let built = &result.generated;
    #[cfg(feature = "ips")]
    {
        let hair = &result.hair[&HairKind::Scalp];
        let layers = hair.strips.iter().map(|s| s.layer);
        assert_eq!(layers.collect::<std::collections::BTreeSet<_>>().len(), 4);
        assert!(built.diagnostics.iter().all(|d| d.pointer != "/hair"));
        let part = built.attachments.last().unwrap();
        assert_eq!(part.asset, HairKind::Scalp.part());
        assert!(part.skin_weights.is_empty());
        assert_eq!(part.geometry.positions.len(), hair.vertices());
        // The guides are small beside the surface.
        assert!(hair.bytes() < 1_000_000, "{} bytes", hair.bytes());
        assert!(built.rest_bounds.min.cmple(hair.bounds.min).all());
        assert!(built.rest_bounds.max.cmpge(hair.bounds.max).all());
        let again = assemble(&coloured, Some(&result)).unwrap();
        assert!(Arc::ptr_eq(hair, &again.hair[&HairKind::Scalp]));
        // The curl of a style moves the locks on the same head.
        let straight = resolve(json!({"style":"loose_waves","curl":0}), &supplied).unwrap();
        let other = assemble(&straight, Some(&result)).unwrap();
        let other = &other.hair[&HairKind::Scalp];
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
                guide.knots[0].distance(p) < 0.002,
                "guide {} lifted off scalp",
                guide.id
            );
        }
        let g = &part.geometry;
        let count = g.positions.len();
        assert!(g.indices.iter().all(|&i| (i as usize) < count));
        for &[a, b, c] in g.indices.as_chunks::<3>().0 {
            let [a, b, c] = [a, b, c].map(|i| i as usize);
            let (p, n) = (&g.positions, &g.normals);
            assert!((p[b] - p[a]).cross(p[c] - p[a]).dot(n[a] + n[b] + n[c]) > 0.);
        }
        assert!(g.normals.iter().all(|n| n.is_normalized()));
        let inside = |uv: &human_core::Vec2| uv.min_element() >= 0. && uv.max_element() <= 1.;
        assert!(g.uvs.iter().all(inside));
        // Each row lies beside the curve of its guide, never nearer to the root than the last
        // one. A strip that turns back over a tie has the same row twice.
        let mut last = None;
        for (k, row) in hair.rows().enumerate() {
            let middle = (g.positions[2 * k] + g.positions[2 * k + 1]) * 0.5;
            assert!(middle.distance(row.point) < 0.03, "row {k}");
            if let Some((strip, arc)) = last
                && strip == row.strip
            {
                assert!(row.arc >= arc, "row {k}");
            }
            last = Some((row.strip, row.arc));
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

/// The largest patch of the scalp inside the outline of the hair that no strip closes, seen from
/// outside: its area in square millimeters, and its place as the angle around the head from the
/// forehead and the angle from the top. The fibers of a strip thin out at its sides, so only the
/// middle four fifths of its width count.
#[cfg(feature = "ips")]
fn bare_patch(
    hair: &bevy_human_hair::HairBuild,
    surface: &bevy_human_hair::HairSurface,
) -> (f32, i32, i32) {
    use bevy_human_hair::HairLayer;
    use human_core::Vec3;
    const AROUND: i32 = 360;
    // Below this angle is the hollow of the nape, which hair that is pulled up leaves free.
    const DOWN: i32 = 106;
    let roots = hair.guides.iter().map(|g| (g.id, g.knots[0]));
    let roots = roots.collect::<std::collections::BTreeMap<_, _>>();
    let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
    for root in roots.values() {
        (low, high) = (low.min(*root), high.max(*root));
    }
    // About the middle of the head. The roots reach lower at the back than its widest place.
    let radius = 0.5 * (high.z - low.z);
    let center = Vec3::new(
        0.5 * (low.x + high.x),
        high.y - radius,
        0.5 * (low.z + high.z),
    );
    let place = |p: Vec3| {
        let way = (p - center).normalize();
        [way.x.atan2(way.z).to_degrees(), way.y.acos().to_degrees()]
    };
    let mut covered = vec![false; (AROUND * DOWN) as usize];
    let at = |x: i32, y: i32| (y * AROUND + x.rem_euclid(AROUND)) as usize;
    let g = &surface.geometry;
    let layers = hair.strips.iter();
    let layers = layers.flat_map(|s| std::iter::repeat_n(s.layer, s.rows as usize));
    let layers = layers.collect::<Vec<_>>();
    for corners in g.indices.as_chunks::<3>().0 {
        if layers[corners[0] as usize / 2] == HairLayer::Strands {
            continue;
        }
        // The two ends of a row stand side by side.
        let core = |i: usize| g.positions[i].lerp(g.positions[i ^ 1], 0.1);
        let mut c = corners.map(|i| place(core(i as usize)));
        let first = c[0][0];
        // A triangle beside the seam goes on past it. Around the top it covers little.
        for corner in &mut c {
            corner[0] += 360.0 * ((first - corner[0]) / 360.0).round();
        }
        let range = |axis: usize| {
            let values = c.map(|corner| corner[axis]);
            let low = values.iter().copied().fold(f32::MAX, f32::min);
            let high = values.iter().copied().fold(f32::MIN, f32::max);
            (low.floor() as i32, high.ceil() as i32)
        };
        let ((x0, x1), (y0, y1)) = (range(0), range(1));
        if x1 - x0 > 90 {
            continue;
        }
        for y in y0.max(0)..=y1.min(DOWN - 1) {
            for x in x0..=x1 {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let side = |a: [f32; 2], b: [f32; 2]| {
                    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
                };
                let sides = [side(c[0], c[1]), side(c[1], c[2]), side(c[2], c[0])];
                if sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0) {
                    covered[at(x, y)] = true;
                }
            }
        }
    }
    // The outline: the lowest root of the closed layers near each direction.
    let mut outline = vec![0i32; AROUND as usize];
    for strip in hair.strips.iter().filter(|s| s.layer <= HairLayer::Strips) {
        if let Some(root) = roots.get(&strip.guide) {
            let [x, y] = place(*root);
            for near in x as i32 - 5..=x as i32 + 5 {
                let line = &mut outline[near.rem_euclid(AROUND) as usize];
                *line = (*line).max(y as i32);
            }
        }
    }
    // The hair gets thin over the last centimeter before its outline.
    let inside = |x: i32, y: i32| y >= 8 && y < outline[x.rem_euclid(AROUND) as usize] - 8;
    let mut most = (0.0f32, 0, 0);
    for y0 in 0..DOWN {
        for x0 in 0..AROUND {
            if covered[at(x0, y0)] || !inside(x0, y0) {
                continue;
            }
            covered[at(x0, y0)] = true;
            let (mut open, mut area) = (vec![(x0, y0)], 0.0f32);
            while let Some((x, y)) = open.pop() {
                area += (y as f32 + 0.5).to_radians().sin();
                for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                    if (0..DOWN).contains(&y) && inside(x, y) && !covered[at(x, y)] {
                        covered[at(x, y)] = true;
                        open.push((x, y));
                    }
                }
            }
            let area = area * (1f32.to_radians() * radius * 1e3).powi(2);
            // The part in the front shows the scalp.
            let turn = (x0 + AROUND / 2) % AROUND - AROUND / 2;
            if area > most.0 && turn.abs() > 30 {
                most = (area, turn, y0);
            }
        }
    }
    most
}

/// Every detail level fits its budget, draws a part of the locks of the level before it and
/// keeps their outline.
#[cfg(feature = "ips")]
fn check_levels(
    hair: &bevy_human_hair::HairBuild,
    surface: &bevy_human_hair::HairSurface,
    seed: u32,
    style: &str,
) {
    use bevy_human_hair::{FiberImages, levels};
    use human_core::{geometry::Bounds, lod::DetailLevel};
    let images = FiberImages::shared(&bevy_human_hair::ips::atlas(seed).unwrap());
    let mut before: Option<(usize, std::collections::BTreeSet<u32>)> = None;
    for level in DetailLevel::ALL {
        let what = format!("{style} {seed} {level:?}");
        // The images of a level have another size and the same tiles.
        let images = images.smaller(level as u32);
        let drawn = levels::reduce(hair, surface, &images, level);
        let g = &drawn.surface.geometry;
        let count = g.indices.len() / 3;
        assert!(
            count <= levels::budgets(hair.kind)[level as usize],
            "{what}: {count}"
        );
        assert_eq!(
            drawn.surface.weights.len(),
            surface.skin_weights.len().min(1) * g.positions.len()
        );
        if let Some((more, locks)) = &before {
            assert!(count < *more, "{what}: {count} of {more}");
            assert!(drawn.locks.is_subset(locks), "{what}");
        }
        let bounds = Bounds::from_positions(&g.positions).unwrap();
        let far = (bounds.min - hair.bounds.min)
            .abs()
            .max((bounds.max - hair.bounds.max).abs());
        let most = if level == DetailLevel::L3 { 0.05 } else { 0.02 };
        assert!(far.max_element() < most, "{what}: {far}");
        // No strip crosses two tiles of the atlas.
        for corners in g.indices.as_chunks::<3>().0 {
            let tiles = corners.map(|i| images.tile_at(g.uvs[i as usize]));
            assert_eq!(tiles, [tiles[0]; 3], "{what}");
        }
        // A braid has its three strands at every level, and a tail its locks.
        let bound = hair.guides.iter().filter(|g| g.bundle.is_some());
        let long = bound.filter(|g| g.knots.len() > 12).map(|g| g.lock);
        for lock in long.collect::<std::collections::BTreeSet<_>>() {
            assert!(drawn.locks.contains(&lock), "{what}: lock {lock}");
        }
        before = Some((count, drawn.locks));
    }
}

/// Every style on one head. A style changes nothing but the hair.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn every_style_fits_the_head_and_leaves_the_rest_of_the_human() {
    use human_assets::generate::{assemble, capabilities};
    use human_core::Vec3;
    use serde_json::{Value, json};
    let package = ValidatedPackage::open(
        &package_root().join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let model_id = "human.core/models/hm08".parse().unwrap();
    let imported = package.load_model(&model_id).unwrap();
    let targets = package.load_targets(&model_id).unwrap();
    let assets = body_assets(&imported, &targets).unwrap();
    let catalog = Arc::new(merge_catalogs(std::slice::from_ref(&package)).unwrap());
    let model = Arc::new(imported.base.clone());
    let build = |hair: Value| {
        let mut recipe: Value =
            serde_json::from_str(include_str!("../../../assets/humans/default.human.json"))
                .unwrap();
        recipe["hair"] = hair;
        let resolved = ResolvedHuman::with_body(
            HumanRecipe::from_json(&recipe.to_string()).unwrap(),
            catalog.clone(),
            model.clone(),
            assets.clone(),
            &capabilities(),
        )
        .unwrap();
        assemble(&resolved, None).unwrap()
    };
    let same = |a: &human_core::geometry::RenderGeometry,
                b: &human_core::geometry::RenderGeometry| {
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.normals, b.normals);
        assert_eq!(a.uvs, b.uvs);
        assert_eq!(a.indices, b.indices);
    };
    let bare = build(Value::Null);
    for style in HairStyle::ALL.map(|style| style.name()) {
        for seed in [1289981416_u32, 295046640, 1037, 1333, 1851] {
            let built = build(json!({"style": style, "seed": seed}));
            let hair = &built.hair[&HairKind::Scalp];
            // The body, the face and their normals and texture coordinates stay the same.
            let (with, without) = (&built.generated, &bare.generated);
            assert_eq!(with.logical_positions, without.logical_positions, "{style}");
            same(&with.body, &without.body);
            let (last, others) = with.attachments.split_last().unwrap();
            assert_eq!(last.asset, HairKind::Scalp.part());
            assert_eq!(others.len(), without.attachments.len());
            for (a, b) in others.iter().zip(&without.attachments) {
                assert_eq!(a.asset, b.asset);
                same(&a.geometry, &b.geometry);
            }
            assert!(with.diagnostics.iter().all(|d| d.pointer != "/hair"));
            // One surface of at most 55,000 triangles, with both sides of the head covered. A
            // tail can hang to one side.
            let geometry = &last.geometry;
            let triangles = geometry.indices.len() / 3;
            assert!(
                (9_000..=bevy_human_hair::levels::budgets(HairKind::Scalp)[0]).contains(&triangles),
                "{style}: {triangles}"
            );
            let count = |side: f32| {
                let knots = hair.guides.iter().flat_map(|g| g.knots.iter().zip(&g.tied));
                let on = |(p, tied): &(&Vec3, &f32)| **tied < 0.5 && p.x * side > 0.02;
                knots.filter(on).count() as f32
            };
            let balance = count(1.0) / count(-1.0);
            assert!((0.6..1.7).contains(&balance), "{style} {seed}: {balance}");
            // Roots stay on the scalp. A tail and a braid have one tie behind the head.
            for (binding, guide) in hair.bindings.iter().zip(&hair.guides) {
                let on = |(&i, w): (&u32, f32)| with.logical_positions[i as usize] * w;
                let root = binding.vertices.iter().zip(binding.barycentric);
                let root = root.map(on).sum::<Vec3>();
                let lift = guide.knots[0].distance(root);
                assert!(lift < 0.002, "{style}: guide {} at {lift}", guide.id);
            }
            let tied = ["tied_tail", "woven_braid", "low_knot", "half_tail"].contains(&style);
            assert_eq!(hair.bundles.len(), usize::from(tied), "{style}");
            check_levels(hair, last, seed, style);
            let (bare, turn, down) = bare_patch(hair, last);
            assert!(
                bare < 25.0,
                "{style} {seed}: {bare:.0} mm2 of bare scalp at {turn}, {down} degrees"
            );
            // A strip has no gap: each row joins the one before it, or repeats it.
            let joined = geometry.indices.as_chunks::<6>().0.iter();
            let joined = joined.map(|quad| quad.iter().max().unwrap() / 2);
            let joined = joined.collect::<std::collections::BTreeSet<_>>();
            let mut before: Option<(usize, f32)> = None;
            for (k, row) in hair.rows().enumerate() {
                if let Some((strip, arc)) = before
                    && strip == row.strip
                {
                    let closed = joined.contains(&(k as u32)) || row.arc == arc;
                    assert!(closed, "{style} {seed}: strip {strip} is open at {arc} m");
                }
                before = Some((row.strip, row.arc));
            }
            let head = hair.guides.iter().map(|g| g.knots[0]).sum::<Vec3>();
            let head = head / hair.guides.len() as f32;
            for bundle in &hair.bundles {
                assert!(bundle.knots[0].z < head.z - 0.05, "{style}");
                assert!(bundle.knots.last().unwrap().y < head.y - 0.2, "{style}");
            }
            // The hair leaves the eyes free.
            let eyes = without.attachments.iter().find(|part| {
                part.asset.to_string().contains("eye") && !part.asset.to_string().contains("brow")
            });
            let eyes = &eyes.expect("eyes").geometry.positions;
            for side in [1.0_f32, -1.0] {
                let own = eyes.iter().filter(|p| p.x * side > 0.0).collect::<Vec<_>>();
                let front = own.iter().map(|p| p.z).fold(f32::MIN, f32::max);
                let pupil = own.iter().filter(|p| p.z > front - 0.0005);
                let (sum, n) = pupil.fold((Vec3::ZERO, 0.0), |(s, n), p| (s + **p, n + 1.0));
                let pupil = sum / n;
                let near = |p: &Vec3| {
                    p.z > pupil.z - 0.01 && (p.truncate() - pupil.truncate()).length() < 0.006
                };
                assert!(
                    !geometry.positions.iter().any(near),
                    "{style} {seed}: {pupil}"
                );
            }
        }
    }
}

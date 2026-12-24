//! The layout of the painted skin on the real base model.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    generate::{capabilities, outfit_assets},
    package::merge_catalogs,
};
use human_core::{
    AssetId, HumanRecipe, Vec2,
    build::{ResolvedHuman, generate},
    skin::{
        Layout, NO_OWNER, PLACEMENTS, Region, SIZE, guide_triangles, island_boxes, layout,
        paint::{CHART, Side},
    },
};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

fn packages() -> Vec<ValidatedPackage> {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    ["human.core/hm08-v1", "human.wardrobe/generated-hm08-v3"]
        .into_iter()
        .map(|package| {
            ValidatedPackage::open(
                &root.join(package).join("manifest.human.pack.json"),
                &PackageLimits::default(),
            )
            .unwrap()
        })
        .collect()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn the_layout_owns_each_pixel_of_the_real_body_and_both_sides_agree() {
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found
        .as_ref()
        .as_ref()
        .expect("the body has the skin layout");

    // The islands cover 65% of the image; the bleed adds a border of 8 pixels.
    let owned =
        layout.owners().iter().filter(|o| **o != NO_OWNER).count() as f32 / (SIZE * SIZE) as f32;
    assert!((0.66..0.73).contains(&owned), "{owned}");
    // Each program of the base gets a mesh with the chart of its triangles, and the
    // features of its region: two lips and two eyelids on each side, each a strip of
    // quads along the rings around its opening.
    let parts = |program| {
        layout.paint(program, Side::Both).map(|paint| {
            let mut parts = paint
                .mesh
                .regions
                .iter()
                .map(|part| (part.name, part.triangles.len()))
                .collect::<Vec<_>>();
            let chart = parts.pop().expect("a chart");
            assert_eq!(chart.0, CHART);
            assert!(parts.iter().map(|part| part.1).sum::<usize>() <= chart.1);
            parts
        })
    };
    for program in human_core::skin::LAYERS[0].programs {
        assert!(parts(program.name).is_some(), "{}", program.name);
    }
    assert_eq!(
        parts("lids"),
        Some(vec![("upper_lid", 640), ("lower_lid", 480)])
    );
    assert!(parts("lips").is_some_and(|lips| {
        lips.iter()
            .map(|(name, _)| *name)
            .eq(["upper_lip", "lower_lip"])
    }));
    let mut by_placement = [0usize; PLACEMENTS.len()];
    for owner in layout.owners().iter().filter(|o| **o != NO_OWNER) {
        by_placement[*owner as usize] += 1;
    }
    // The right and left placements of each region have nearly the same size.
    for pair in by_placement.as_chunks::<2>().0 {
        let difference = pair[0].abs_diff(pair[1]) as f32 / pair[0] as f32;
        assert!(pair[0] > 10_000 && difference < 0.01, "{by_placement:?}");
    }

    // Each corner of each body polygon is on a pixel of its region, away from the edge
    // of the canvas.
    let position_of = |polygon: &human_core::geometry::Polygon| -> human_core::Vec3 {
        polygon
            .corners
            .iter()
            .map(|corner| base.logical_positions[corner.logical_vertex as usize])
            .sum::<human_core::Vec3>()
            / polygon.corners.len() as f32
    };
    let body: Vec<_> = base
        .polygons
        .iter()
        .filter(|polygon| polygon.group == "body")
        .collect();
    assert_eq!(body.len(), 13_378);
    let pixel = |uv: u32| base.uvs[uv as usize] * SIZE as f32;
    let middle_of = |polygon: &human_core::geometry::Polygon| {
        polygon.corners.iter().map(|c| pixel(c.uv)).sum::<Vec2>() / polygon.corners.len() as f32
    };
    let placement_of = |polygon: &human_core::geometry::Polygon| {
        let middle = middle_of(polygon);
        layout
            .placement(middle.x as u32, middle.y as u32)
            .expect("the middle of a body polygon has an owner")
    };
    for polygon in &body {
        let placement = placement_of(polygon);
        // The right side of the human is the side of negative X.
        let side = position_of(polygon).x;
        assert_eq!(placement.left, side > 0.0, "{side}");
        let (width, height) = placement.region.size();
        for corner in &polygon.corners {
            let point = placement.canvas_point(pixel(corner.uv));
            assert!(
                point.x > 3.0
                    && point.y > 3.0
                    && point.x < width as f32 + 0.5
                    && point.y < height as f32 - 3.0,
                "{:?} {point}",
                placement.region
            );
        }
    }

    // A polygon and its mirror polygon show the same place of the canvas. The texture
    // layout of the model is not exactly symmetric: the largest difference is 4.5 pixels,
    // at one place of the lower belly, and 99% of the corners differ by less than one pixel.
    let key = |position: human_core::Vec3| {
        (
            (position.x * 1e4).round() as i32,
            (position.y * 1e4).round() as i32,
            (position.z * 1e4).round() as i32,
        )
    };
    let by_position: BTreeMap<_, u32> = base
        .logical_positions
        .iter()
        .enumerate()
        .map(|(index, position)| (key(*position), index as u32))
        .collect();
    let mirror = |vertex: u32| {
        let position = base.logical_positions[vertex as usize];
        by_position[&key(position * human_core::Vec3::new(-1.0, 1.0, 1.0))]
    };
    let by_vertices: BTreeMap<Vec<u32>, usize> = body
        .iter()
        .enumerate()
        .map(|(index, polygon)| {
            let mut vertices: Vec<u32> = polygon.corners.iter().map(|c| c.logical_vertex).collect();
            vertices.sort_unstable();
            (vertices, index)
        })
        .collect();
    let mut differences: BTreeMap<Region, Vec<f32>> = BTreeMap::new();
    for polygon in &body {
        let placement = placement_of(polygon);
        if placement.left {
            continue;
        }
        let mut mirrored: Vec<u32> = polygon
            .corners
            .iter()
            .map(|c| mirror(c.logical_vertex))
            .collect();
        mirrored.sort_unstable();
        let twin = body[by_vertices[&mirrored]];
        let twin_placement = placement_of(twin);
        assert_eq!(twin_placement.region, placement.region);
        assert!(twin_placement.left);
        for corner in &polygon.corners {
            let other = twin
                .corners
                .iter()
                .find(|c| c.logical_vertex == mirror(corner.logical_vertex))
                .unwrap();
            let difference = placement
                .canvas_point(pixel(corner.uv))
                .distance(twin_placement.canvas_point(pixel(other.uv)));
            differences
                .entry(placement.region)
                .or_default()
                .push(difference);
        }
    }
    assert_eq!(differences.len(), Region::ALL.len());
    for (region, mut values) in differences {
        values.sort_by(f32::total_cmp);
        let (most, largest) = (values[values.len() * 99 / 100], values[values.len() - 1]);
        let limits = match region {
            Region::Body => (1.0, 4.9),
            Region::Head => (1.4, 2.0),
            _ => (0.9, 0.9),
        };
        assert!(
            most < limits.0 && largest < limits.1,
            "{region:?}: 99% {most}, largest {largest}"
        );
    }

    // The shape guide of each region has its triangles on its canvas.
    for region in Region::ALL {
        let triangles = guide_triangles(&base, region).expect("guide");
        let (width, height) = region.size();
        assert!(triangles.len() > 300, "{region:?}");
        for point in triangles.iter().flat_map(|triangle| triangle.canvas) {
            assert!(point.x > 3.0 && point.x < width as f32 + 0.5, "{region:?}");
            assert!(point.y > 3.0 && point.y < height as f32 - 3.0, "{region:?}");
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe"]
fn the_proxy_body_has_its_texture_coordinates_on_the_islands() {
    let packages = packages();
    let catalog = Arc::new(merge_catalogs(&packages).unwrap());
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let imported = packages[0].load_model(&id).unwrap();
    let assets = body_assets(&imported, &packages[0].load_targets(&id).unwrap()).unwrap();
    let found = layout(&imported.base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    for recipe in [
        include_str!("../../../assets/humans/dressed.human.json"),
        include_str!("../../../assets/humans/dressed-proxy.human.json"),
    ] {
        let mut recipe = HumanRecipe::from_json(recipe).unwrap().into_recipe();
        // Without clothes, no part of the body is masked.
        recipe.attachments.clear();
        let proxy = recipe.geometry.proxy.is_some();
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
        let human = generate(&resolved).unwrap();
        // Each vertex of the body is on a pixel that an island owns, and each triangle
        // is in one region.
        let owner = |index: u32| {
            let point = human.body.uvs[index as usize] * SIZE as f32;
            layout.placement(point.x as u32, point.y as u32)
        };
        // The vertex list of the base body has the helper vertices too; only the
        // vertices of a triangle count.
        let used: std::collections::BTreeSet<u32> = human.body.indices.iter().copied().collect();
        assert!(used.len() > 10_000);
        let outside = used.iter().filter(|index| owner(**index).is_none()).count();
        assert_eq!(outside, 0, "proxy {proxy}: {} vertices", used.len());
        let mut regions = std::collections::BTreeSet::new();
        for triangle in human.body.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| owner(index).unwrap().region);
            assert!(a == b && b == c, "proxy {proxy}: {a:?} {b:?} {c:?}");
            regions.insert(a);
        }
        // The proxy has each region too: its mouth cavity and eye sockets are there. Its
        // lips and eyelids are on the head: only the base body has their islands.
        assert_eq!(regions.contains(&Region::Lips), !proxy);
        assert_eq!(regions.contains(&Region::Lids), !proxy);
        assert_eq!(
            regions.len(),
            Region::ALL.len() - 2 * usize::from(proxy),
            "proxy {proxy}: {regions:?}"
        );
    }
}

/// The seams of the real body: each pixel near a seam has a point at each side, the two
/// points are in other islands or in the two halves of one island, and each seam that
/// joins two regions of the canvas is there.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn the_seams_of_the_real_body_join_the_regions() {
    use human_core::skin::STITCH;
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let seams = layout.seams();
    let owner = |point: Vec2| {
        let (x, y) = (point.x.floor() as u32, point.y.floor() as u32);
        layout.owners()[(y.min(SIZE - 1) * SIZE + x.min(SIZE - 1)) as usize]
    };
    // The pairs of regions that a seam joins, with the number of their pixels.
    let mut joins: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for seam in seams {
        let own = layout.owners()[seam.pixel as usize];
        assert_ne!(own, NO_OWNER);
        let (x, y) = (seam.pixel % SIZE, seam.pixel / SIZE);
        let centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        assert!(centre.distance(seam.own) <= f32::from(STITCH) + 0.01);
        assert!(seam.weight > 0);
        // The point at the other side is on a pixel of a placement: a seam is between
        // two islands, or between the two halves of one island.
        let twin = owner(seam.twin);
        assert_ne!(twin, NO_OWNER, "{seam:?}");
        let mut pair = [
            PLACEMENTS[own as usize].region.name(),
            PLACEMENTS[twin as usize].region.name(),
        ];
        pair.sort();
        *joins.entry((pair[0], pair[1])).or_default() += 1;
    }
    for pair in [
        ("body", "head"),
        ("body", "hand"),
        ("body", "foot"),
        // The lips are an island of their own, between the head and the mouth cavity, and
        // the eyelids between the head and the eye sockets.
        ("head", "lips"),
        ("lips", "mouth"),
        ("head", "lids"),
        ("lids", "socket"),
        ("body", "body"),
        ("hand", "hand"),
        ("foot", "foot"),
    ] {
        assert!(
            joins.get(&pair).is_some_and(|count| *count > 200),
            "{pair:?}: {joins:?}"
        );
    }
    // A pixel with full weight is at a seam, or in the margin around its island.
    let full = seams.iter().filter(|seam| seam.weight == 255).count();
    assert!(full * 3 > seams.len() / 4, "{full} of {}", seams.len());
    eprintln!("seam pixels: {} {joins:?}", seams.len());
}

/// The painted skin of the real body with each layer: the same bytes with one thread and
/// with four, the two sides of each seam meet, the lips are redder than the tone, the
/// line of the upper lashes darker and the nails lighter, on both sides.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn the_painted_skin_of_the_real_body_is_whole_and_the_same_with_each_number_of_threads() {
    use human_core::recipe::Skin;
    use human_face::skin::{SkinRequest, paint};
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let skin: Skin = serde_json::from_str(
        r##"{
            "seed": 3,
            "inputs": { "tone": "#c58c6a", "subsurface": 0.55, "thickness": 0.5 },
            "layers": {
                "complexion": { "seed": 12, "inputs": { "pores": 0.7, "fine_wrinkles": 0.55 } },
                "blush": { "inputs": { "strength": 0.6 } },
                "age": { "inputs": { "strength": 0.8 } },
                "freckles": { "inputs": { "amount": 0.8 } },
                "moles": { "inputs": { "amount": 0.5 } },
                "scalp": {}
            }
        }"##,
    )
    .unwrap();
    let request = |threads| SkinRequest {
        skin: &skin,
        face_seed: 0,
        age: 0.5,
        gender: 0.5,
        layout,
        eyes: None,
        fine: false,
        threads,
    };
    let image = paint(&request(4)).unwrap();
    assert_eq!(paint(&request(1)).unwrap(), image);

    // Sample the channels used by Bevy and glTF on the head and both
    // enlarged charts. The ear rim transmits more light than the cheek.
    let scatter = image.maps.coat.as_ref().unwrap();
    let depth = image.maps.thickness.as_ref().unwrap();
    let tissue = |x: usize, y: usize| {
        let i = (y * SIZE as usize + x) * 4;
        (scatter[i + 3], depth[i + 1])
    };
    let ear = tissue(1710, 1351);
    let cheek = tissue(1771, 1135);
    assert!(ear.0 > cheek.0 && ear.1 < cheek.1 && cheek.0 > 0);
    for (x, y) in [(1780, 1064), (178, 80), (1755, 112)] {
        let (light, path) = tissue(x, y);
        assert!(
            light > cheek.0 && path < cheek.1,
            "({x},{y}) {light} {path}"
        );
    }

    let pixel = |x: u32, y: u32| -> [i32; 3] {
        let at = ((y * SIZE + x) * 4) as usize;
        [0, 1, 2].map(|channel| i32::from(image.color[at + channel]))
    };
    let tone = [0xc5, 0x8c, 0x6a];
    // The same place of the lips on the right side and on the left side of the head,
    // and the same place of the nail of the index finger on each hand.
    for [x, y] in [[1849, 1072], [1849, 1044]] {
        let lip = pixel(x, y);
        // Red to green, in percent: the lips are redder than the tone, and darker.
        assert!(
            lip[0] * 100 / lip[1] > tone[0] * 100 / tone[1] + 20,
            "{lip:?}"
        );
    }
    // The same place of the line of the upper lashes on the island of each eye.
    for [x, y] in [[177, 60], [1373, 59]] {
        let lash = pixel(x, y);
        assert!(
            lash.iter().sum::<i32>() < tone.iter().sum::<i32>() - 90,
            "{lash:?}"
        );
    }
    // Ring 1 has a narrow tear film. Ring 2 is the smoother, pink
    // margin between it and the dry skin. Sample both mirrored islands
    // in the actual packed material that the renderer and GLB use.
    let surface = image.maps.surface.as_ref().unwrap();
    let at = |x: usize, y: usize| (y * SIZE as usize + x) * 4;
    for [film, margin, dry] in [
        [at(176, 76), at(177, 70), at(176, 49)],
        [at(1374, 75), at(1373, 69), at(1374, 48)],
        [at(188, 105), at(188, 112), at(188, 130)],
        [at(1362, 104), at(1362, 111), at(1362, 129)],
    ] {
        assert!(surface[film + 1] < surface[margin + 1] && surface[margin + 1] < surface[dry + 1]);
        assert!(surface[film + 3] > surface[margin + 3] && surface[margin + 3] > surface[dry + 3]);
        assert!(scatter[film] > scatter[margin] && scatter[margin] > scatter[dry]);
        assert!(scatter[film + 1] < scatter[margin + 1]);
        for i in [film, margin] {
            assert!(image.normal[i].abs_diff(128) <= 2 && image.normal[i + 1].abs_diff(128) <= 2);
            assert!(i32::from(image.color[i]) * tone[1] > i32::from(image.color[i + 1]) * tone[0]);
        }
    }
    // The mound beside the tear duct is moist. It has less of a film than the margin, or each lamp
    // would leave a white spark there.
    let [duct, margin, dry] = [at(246, 96), at(188, 112), at(188, 130)];
    assert!(scatter[dry] < scatter[duct] && scatter[duct] < scatter[margin]);
    assert!(surface[duct + 1] < surface[dry + 1]);

    for [x, y] in [[1023, 2005], [1279, 2006]] {
        let nail = pixel(x, y);
        assert!(
            nail.iter().sum::<i32>() > tone.iter().sum::<i32>() + 30,
            "{nail:?}"
        );
    }
    // At each seam the colours of both sides meet: a renderer that reads between the
    // pixels of one side sees about the colour of the other side.
    let sample = |point: Vec2| -> [f32; 3] {
        let (x, y) = ((point.x - 0.5).floor(), (point.y - 0.5).floor());
        let (fx, fy) = (point.x - 0.5 - x, point.y - 0.5 - y);
        let get = |dx: f32, dy: f32| {
            pixel(
                (x + dx).clamp(0.0, (SIZE - 1) as f32) as u32,
                (y + dy).clamp(0.0, (SIZE - 1) as f32) as u32,
            )
        };
        let corners = [get(0.0, 0.0), get(1.0, 0.0), get(0.0, 1.0), get(1.0, 1.0)];
        let weights = [
            (1.0 - fx) * (1.0 - fy),
            fx * (1.0 - fy),
            (1.0 - fx) * fy,
            fx * fy,
        ];
        [0, 1, 2].map(|channel| {
            corners
                .iter()
                .zip(weights)
                .map(|(corner, weight)| corner[channel] as f32 * weight)
                .sum()
        })
    };
    let mut differences: Vec<f32> = layout
        .seams()
        .iter()
        .filter(|seam| seam.weight == 255)
        .map(|seam| {
            let (own, twin) = (sample(seam.own), sample(seam.twin));
            (0..3).map(|c| (own[c] - twin[c]).abs()).fold(0.0, f32::max)
        })
        .collect();
    differences.sort_by(f32::total_cmp);
    let mean = differences.iter().sum::<f32>() / differences.len() as f32;
    let high = differences[differences.len() * 99 / 100];
    assert!(
        mean < 3.0 && high < 14.0,
        "mean {mean}, 99th percentile {high}"
    );
}

/// The makeup around the eyes belongs to the lids of one body. It covers the islands of the lids
/// and the head around them, and goes on over their border without a step, also in the fine colour
/// of a human near the camera.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn makeup_goes_on_over_the_border_of_the_lids_of_each_body() {
    use human_face::skin::{SkinRequest, paint};
    use serde_json::json;
    let packages = packages();
    let catalog = Arc::new(merge_catalogs(&packages[..1]).unwrap());
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let imported = packages[0].load_model(&id).unwrap();
    let assets = body_assets(&imported, &packages[0].load_targets(&id).unwrap()).unwrap();
    let base = Arc::new(imported.base.clone());
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let full = json!({
        "eyeshadow": {"inputs": {"strength": 1.0, "height": 1.0, "outer": 1.0, "lower": 1.0}},
        "eyeliner": {},
    });
    let mut keys = Vec::new();
    for people in ["caucasian", "asian", "african"] {
        let painted = |makeup: Option<&serde_json::Value>| {
            let mut recipe = json!({
                "format": "bevy-human", "id": people, "model": id,
                "packages": [{"id": "human.core", "revision": "hm08-v1"}],
                "body": {"gender": 0.0, "phenotype": {"caucasian": 0.0, "asian": 0.0, "african": 0.0}},
                "skin": {"seed": 3, "inputs": {"tone": "#c58c6a"}},
            });
            recipe["body"]["phenotype"][people] = json!(1.0);
            if let Some(makeup) = makeup {
                recipe["makeup"] = makeup.clone();
            }
            let human = ResolvedHuman::with_body(
                HumanRecipe::from_json(&recipe.to_string()).unwrap(),
                Arc::clone(&catalog),
                Arc::clone(&base),
                assets.clone(),
                &capabilities(),
            )
            .unwrap();
            let eyes = human.eye_chart().unwrap();
            assert_eq!(
                eyes.as_ref().map(|eyes| eyes.key()),
                human.makeup_body().unwrap()
            );
            let recipe = human.recipe.recipe();
            let request = SkinRequest {
                skin: &human_core::skin::resolved(recipe),
                face_seed: recipe.face.seed,
                age: recipe.body.age,
                gender: recipe.body.gender,
                layout,
                eyes: eyes.as_ref(),
                fine: true,
                threads: 4,
            };
            (
                request.key().unwrap(),
                eyes.is_some(),
                paint(&request).unwrap(),
            )
        };
        let ((_, none, bare), (key, chart, worn)) = (painted(None), painted(Some(&full)));
        assert!(!none && chart, "only makeup needs the chart of the eyes");
        // The same makeup on another body has other images.
        assert!(!keys.contains(&key), "{people}");
        keys.push(key);

        let pixel = |color: &[u8], at: Vec2| -> [f32; 3] {
            // Between the four nearest pixels of the fine colour, as a renderer reads it.
            let at = at * 2.0 - 0.5;
            let (part, first) = (at.fract(), at.floor());
            let index = (first.y as usize * 2 * SIZE as usize + first.x as usize) * 4;
            let below = 2 * SIZE as usize * 4;
            [0, 1, 2].map(|channel| {
                let value = |offset: usize| f32::from(color[index + offset + channel]);
                let above = value(0) + (value(4) - value(0)) * part.x;
                let under = value(below) + (value(below + 4) - value(below)) * part.x;
                above + (under - above) * part.y
            })
        };
        let most = |a: [f32; 3], b: [f32; 3]| {
            (0..3)
                .map(|channel| (a[channel] - b[channel]).abs())
                .fold(0.0, f32::max)
        };
        // How strong the makeup is at the border of each eye, and the largest step there.
        let mut changed = [0, 0];
        let mut steps = Vec::new();
        for seam in layout.seams().iter().filter(|seam| seam.weight == 255) {
            let owner = layout.owners()[seam.pixel as usize];
            let Some(place) = PLACEMENTS.get(usize::from(owner)) else {
                continue;
            };
            // The other border of a lid goes into the socket, where nobody sees it.
            let beside = layout.placement(seam.twin.x as u32, seam.twin.y as u32);
            if place.region != Region::Lids || beside.is_none_or(|p| p.region != Region::Head) {
                continue;
            }
            let (own, twin) = (pixel(&worn.color, seam.own), pixel(&worn.color, seam.twin));
            steps.push(most(own, twin));
            if most(own, pixel(&bare.color, seam.own)) > 24.0 {
                changed[usize::from(place.left)] += 1;
            }
        }
        steps.sort_by(f32::total_cmp);
        let high = steps[steps.len() * 99 / 100];
        assert!(high < 14.0, "{people}: a step of {high} at the border");
        // The shade crosses the border on both eyes.
        assert!(
            changed.iter().all(|count| *count > steps.len() / 12),
            "{people}: {changed:?} of {}",
            steps.len()
        );
    }
}

/// A lipstick colours both lips on both sides of the face, over the centre line, and nothing else.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn a_lipstick_colours_the_lips_of_the_real_body_alone() {
    use human_core::{recipe::SkinLayer, skin::Placement};
    use human_face::skin::{SkinRequest, paint};
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let painted = |lipstick: bool| {
        let mut skin: human_core::recipe::Skin = serde_json::from_str(
            r##"{"seed": 3, "inputs": {"tone": "#c58c6a", "lips": "#b06a5c", "lip_fullness": 0.5}}"##,
        )
        .unwrap();
        if lipstick {
            let own: SkinLayer = serde_json::from_str(
                r##"{"inputs": {"tint": "#5a1030", "strength": 1.0, "fullness": 0.5}}"##,
            )
            .unwrap();
            skin.layers.insert("makeup/lipstick".into(), own);
        }
        let request = SkinRequest {
            skin: &skin,
            face_seed: 0,
            age: 0.5,
            gender: 0.0,
            layout,
            eyes: None,
            fine: false,
            threads: 4,
        };
        paint(&request).unwrap()
    };
    let (bare, worn) = (painted(false), painted(true));
    let step = |pixel: usize| {
        let at = pixel * 4;
        (at..at + 3)
            .map(|i| bare.color[i].abs_diff(worn.color[i]))
            .max()
            .unwrap()
    };
    let place = |pixel: usize| PLACEMENTS.get(usize::from(layout.owners()[pixel]));
    let changed: Vec<usize> = (0..layout.owners().len())
        .filter(|p| step(*p) > 40)
        .collect();
    let on = |test: &dyn Fn(&Placement) -> bool| {
        let own = changed.iter().filter(|p| place(**p).is_some_and(test));
        own.count()
    };
    let lips = |left: bool| on(&|p| p.region == Region::Lips && p.left == left);
    let (right, left) = (lips(false), lips(true));
    assert!(
        right > 3000 && right.abs_diff(left) < right / 20,
        "{right} {left}"
    );
    // The head has a small copy of the lips for a proxy body. It wears the same lipstick, and
    // nothing else on the head has any.
    let copies: std::collections::BTreeSet<_> = layout.reduced().iter().map(|r| r.pixel).collect();
    let copied = changed.iter().filter(|p| copies.contains(&(**p as u32)));
    let copied = copied.count();
    assert!(copied > right / 20, "{copied}");
    assert_eq!(changed.len(), right + left + copied);
    // At the centre line of the face the paint of both sides meets, without a bare pixel.
    let mut met = 0;
    for pixel in &changed {
        let side = |pixel| {
            place(pixel)
                .filter(|p| p.region == Region::Lips)
                .map(|p| p.left)
        };
        for beside in [pixel + 1, pixel + SIZE as usize] {
            if side(beside).is_some_and(|left| side(*pixel).is_some_and(|own| own != left)) {
                let (own, other) = (step(*pixel), step(beside));
                assert!(own.abs_diff(other) < 12, "{pixel}: {own} beside {other}");
                met += 1;
            }
        }
    }
    assert!(met > 40, "{met}");
}

/// The meshes of the nostril, the fingernails, the toenails, the lips and the eyelids: a
/// region for each feature, with triangles on both sides that cover each pixel once. The
/// canvas that a region paints on has no triangle turned over that is more than a sliver.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn the_features_of_the_real_body_have_meshes_with_their_regions() {
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let features: [(&str, &[&str]); 7] = [
        ("torso", &["areola", "elbow", "navel"]),
        ("legs", &["knee"]),
        ("head", &["nostril"]),
        (
            "hand",
            &[
                "little_nail",
                "ring_nail",
                "middle_nail",
                "index_nail",
                "thumb_nail",
            ],
        ),
        (
            "foot",
            &[
                "little_toe_nail",
                "fourth_toe_nail",
                "middle_toe_nail",
                "second_toe_nail",
                "big_toe_nail",
            ],
        ),
        ("lips", &["upper_lip", "lower_lip"]),
        ("lids", &["upper_lid", "lower_lid"]),
    ];
    for (program, names) in features {
        let paint = layout
            .paint(program, Side::Both)
            .expect("the program has a mesh");
        let mesh = &paint.mesh;
        let found: Vec<&str> = mesh.regions.iter().map(|known| known.name).collect();
        assert_eq!(found[..names.len()], *names, "{program}");
        assert_eq!(found[names.len()..], [CHART], "{program}");
        let size = Vec2::new(paint.size.0 as f32, paint.size.1 as f32);
        let corner = |index: usize| Vec2::from(mesh.corners[index]) * size;
        // The pixels that the triangles cover, by their middle: a pixel has one triangle.
        let mut covered: BTreeMap<(i32, i32), u32> = BTreeMap::new();
        for known in &mesh.regions[..names.len()] {
            // The navel is small: a few polygons on each side.
            let least = if known.name == "navel" { 8 } else { 40 };
            assert!(known.triangles.len() > least, "{}", known.name);
            // On the left side the image shows the mirror image of the canvas. A triangle
            // that is turned over on its canvas, and is more than a sliver, would be one
            // more on one side.
            let direction = |local: &[[f32; 2]; 3]| {
                let [la, lb, lc] = local.map(Vec2::from);
                (lb - la).perp_dot(lc - la)
            };
            let sides = known
                .triangles
                .iter()
                .filter(|(_, local)| direction(local).abs() >= 0.005)
                .fold([0usize, 0], |mut sides, (index, local)| {
                    let [a, b, c] = [0, 1, 2].map(|at| corner(*index as usize * 3 + at));
                    sides[usize::from((b - a).perp_dot(c - a) * direction(local) < 0.0)] += 1;
                    sides
                });
            // A region on a plane has the polygons that lie on its canvas: at its edge the
            // two sides can differ by some polygons.
            let slack: usize = if ["areola", "elbow", "knee", "navel"].contains(&known.name) {
                sides[0] / 8
            } else {
                0
            };
            assert!(
                sides[0].abs_diff(sides[1]) <= slack,
                "{}: a triangle is turned over: {sides:?}",
                known.name
            );
            for (index, local) in &known.triangles {
                let [a, b, c] = [0, 1, 2].map(|at| corner(*index as usize * 3 + at));
                let area = (b - a).perp_dot(c - a);
                assert!(area != 0.0, "{}", known.name);
                let [la, lb, lc] = local.map(Vec2::from);
                for point in [la, lb, lc] {
                    assert!((0.0..=1.0).contains(&point.x) && (0.0..=1.0).contains(&point.y));
                }
                let low = a.min(b).min(c).floor();
                let high = a.max(b).max(c).ceil();
                for y in low.y as i32..high.y as i32 {
                    for x in low.x as i32..high.x as i32 {
                        let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let inside = [(a, b), (b, c), (c, a)]
                            .into_iter()
                            .all(|(from, to)| (to - from).perp_dot(at - from) * area > 0.0);
                        if inside {
                            *covered.entry((x, y)).or_default() += 1;
                        }
                    }
                }
            }
        }
        assert!(covered.values().all(|count| *count == 1), "{program}");
    }
}

/// The paint of a feature on a plane ends inside the triangles of its region: a polygon
/// that reaches past the edge of the canvas, or that faces away from the plane, is not in
/// the region, and paint there would end at an edge of a polygon.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT"]
fn the_paint_of_a_feature_on_a_plane_ends_inside_its_region() {
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    // For each region: the size of its canvas, and the ovals that its programs paint, as
    // the middle and the two radii in pixels. `half` is for a feature on the centre line:
    // each side shows the half of the canvas before the middle.
    type Oval = [f32; 4];
    type Feature = (&'static str, &'static str, [f32; 2], &'static [Oval], bool);
    let features: [Feature; 4] = [
        (
            "torso",
            "areola",
            [192.0, 192.0],
            &[[96.0, 96.0, 56.0, 56.0]],
            false,
        ),
        (
            "torso",
            "elbow",
            [192.0, 192.0],
            &[[96.0, 96.0, 52.0, 30.0]],
            false,
        ),
        (
            "torso",
            "navel",
            [96.0, 96.0],
            &[[48.0, 48.0, 9.4, 18.8]],
            true,
        ),
        (
            "legs",
            "knee",
            [256.0, 256.0],
            &[[128.0, 128.0, 64.0, 56.0]],
            false,
        ),
    ];
    for (program, name, size, ovals, half) in features {
        let size = Vec2::from(size);
        for side in [Side::Right, Side::Left] {
            // A base program has one run with both sides: the triangles of one side are
            // those whose canvas is mirrored, or is not.
            let paint = layout
                .paint(program, Side::Both)
                .expect("the program has a mesh");
            let mesh = &paint.mesh;
            let region = mesh
                .regions
                .iter()
                .find(|known| known.name == name)
                .expect(name);
            let image =
                |index: u32| [0, 1, 2].map(|at| Vec2::from(mesh.corners[index as usize * 3 + at]));
            let triangles: Vec<[Vec2; 3]> = region
                .triangles
                .iter()
                .filter(|(index, local)| {
                    let [a, b, c] = image(*index);
                    let [la, lb, lc] = local.map(Vec2::from);
                    let mirrored = (b - a).perp_dot(c - a) * (lb - la).perp_dot(lc - la) < 0.0;
                    mirrored == (side == Side::Left)
                })
                .map(|(_, local)| local.map(|corner| Vec2::from(corner) * size))
                .collect();
            let (mut inside, mut outside) = (0, 0);
            for [x, y, rx, ry] in ovals {
                let (rx, ry) = (*rx as i32, *ry as i32);
                for dy in -ry..=ry {
                    for dx in -rx..=rx {
                        let unit = Vec2::new(dx as f32 / rx as f32, dy as f32 / ry as f32);
                        let at = Vec2::new(x + dx as f32, y + dy as f32);
                        if unit.length() > 1.0 || (half && at.x > size.x / 2.0) {
                            continue;
                        }
                        let covered = triangles.iter().any(|[a, b, c]| {
                            let area = (*b - *a).perp_dot(*c - *a);
                            [(a, b), (b, c), (c, a)]
                                .into_iter()
                                .all(|(from, to)| (*to - *from).perp_dot(at - *from) * area >= 0.0)
                        });
                        if covered {
                            inside += 1;
                        } else {
                            outside += 1;
                        }
                    }
                }
            }
            assert_eq!(
                outside,
                0,
                "{name}, {side:?}: of {} places of the paint",
                inside + outside
            );
        }
    }
}

/// A shaved beard on the real body goes on from the head to the neck and to the skin around the
/// lips. It is on the chin, the jaw, the throat and over the lip, not on the forehead, the
/// cheekbone or the red of the lips. With the full amount it closes the skin and makes it matt.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn a_shaved_beard_keeps_to_its_place_on_the_real_body() {
    use human_core::{hair::BeardChart, recipe::Skin, skin::paint::BEARD};
    use human_face::skin::{SkinRequest, paint};
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let mesh = &layout.paint("stubble", Side::Both).expect("a mesh").mesh;
    let regions: Vec<_> = mesh.regions.iter().map(|region| region.name).collect();
    assert_eq!(regions, [BEARD]);
    let image = |amount: f32, fine: bool| {
        let skin: Skin = serde_json::from_str(&format!(
            r##"{{ "inputs": {{ "tone": "#c58c6a" }}, "layers": {{ "stubble":
                {{ "inputs": {{ "amount": {amount}, "tint": "#1c1511" }} }} }} }}"##
        ))
        .unwrap();
        let request = SkinRequest {
            skin: &skin,
            face_seed: 3,
            age: 0.5,
            gender: 0.5,
            layout,
            eyes: None,
            fine,
            threads: 4,
        };
        paint(&request).unwrap()
    };
    let [plain, shaved, ground] = [0.0, 0.7, 1.0].map(|amount| image(amount, false));
    // The mean light at the corners of the polygons that `at` picks.
    let light = |pixels: &[u8], at: &dyn Fn(u32, Vec2) -> bool| {
        let values: Vec<f32> = base
            .polygons
            .iter()
            .flat_map(|polygon| &polygon.corners)
            .map(|corner| {
                (
                    corner.logical_vertex,
                    base.uvs[corner.uv as usize] * SIZE as f32,
                )
            })
            .filter(|(vertex, point)| at(*vertex, *point))
            .map(|(_, point)| {
                let pixel = (point.y as usize * SIZE as usize + point.x as usize) * 4;
                pixels[pixel..pixel + 3]
                    .iter()
                    .map(|c| f32::from(*c))
                    .sum::<f32>()
                    / 3.0
            })
            .collect();
        assert!(values.len() > 3, "{} places", values.len());
        values.iter().sum::<f32>() / values.len() as f32
    };
    // The chin, both sides of the jaw, the throat and the skin over the lip.
    let chart = BeardChart::hm08();
    for (x, y) in [
        (0.0, 0.2),
        (0.35, 0.32),
        (-0.35, 0.32),
        (0.2, 0.45),
        (0.12, -0.07),
    ] {
        let near = |vertex: u32, _: Vec2| {
            let place = chart.place(vertex);
            place.is_some_and(|at| at.distance(Vec2::new(x, y)) < 0.05)
        };
        let [none, some, full] = [&plain, &shaved, &ground].map(|skin| light(&skin.color, &near));
        assert!(
            some < none - 8.0 && full < 0.75 * none,
            "({x}, {y}): {none} {some} {full}"
        );
    }
    // The roughness at the corner of the jaw: the denser the beard, the duller the skin.
    let rough = |skin: &human_face::skin::SkinImage| {
        let surface = skin.maps.surface.as_ref().unwrap();
        let mut values: Vec<u8> = Vec::new();
        for corner in base.polygons.iter().flat_map(|polygon| &polygon.corners) {
            let place = chart.place(corner.logical_vertex);
            if place.is_some_and(|at| at.distance(Vec2::new(0.35, 0.32)) < 0.05) {
                let point = base.uvs[corner.uv as usize] * SIZE as f32;
                values.push(surface[(point.y as usize * SIZE as usize + point.x as usize) * 4 + 1]);
            }
        }
        values.sort_unstable();
        values[values.len() / 2]
    };
    let [none, some, full] = [&plain, &shaved, &ground].map(rough);
    assert!(some > none + 20 && full > 225, "{none} {some} {full}");
    // The forehead and the cheekbone on the head, and the red of the upper lip on its island.
    for spot in [[1580.0, 1058.0], [1790.0, 1160.0], [1788.0, 100.0]] {
        let near = |_: u32, point: Vec2| point.distance(spot.into()) < 14.0;
        assert_eq!(
            light(&plain.color, &near),
            light(&ground.color, &near),
            "{spot:?}"
        );
    }
    // The beard of the fine image is as dark on the island of the lips as on the head beside it:
    // a difference along their seam would show as a line over the lip.
    let fine = image(1.0, true).color;
    let value = |point: Vec2| -> f32 {
        let (x, y) = ((point.x * 2.0) as usize, (point.y * 2.0) as usize);
        let pixel = (y * 2 * SIZE as usize + x) * 4;
        fine[pixel..pixel + 3]
            .iter()
            .map(|c| f32::from(*c))
            .sum::<f32>()
            / 3.0
    };
    let [left, top, right, bottom] = island_boxes()[9];
    let steps: Vec<f32> = layout
        .seams()
        .iter()
        .filter(|seam| seam.weight == 255)
        .filter(|seam| (left..right).contains(&seam.own.x) && (top..bottom).contains(&seam.own.y))
        .map(|seam| value(seam.own) - value(seam.twin))
        .collect();
    let mean = steps.iter().sum::<f32>() / steps.len() as f32;
    assert!(
        steps.len() > 500 && mean.abs() < 3.0,
        "{} {mean}",
        steps.len()
    );
}

/// Dirt on the real body: the neck on both islands and both hands are darker and duller, the free
/// edge of a nail is the darkest place, and the two halves of the face differ.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core"]
fn dirt_lies_on_the_neck_and_the_hands_of_the_real_body_and_under_its_nails() {
    use human_core::recipe::Skin;
    use human_face::skin::{SkinImage, SkinRequest, paint};
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    // The run of each side has the hand and the five nails of its own side.
    let [right, left] = [Side::Right, Side::Left].map(|side| {
        let paint = layout.paint("dirt_hand", side).expect("a mesh");
        assert_eq!(paint.mesh.regions.len(), 6);
        paint.origin.0
    });
    assert_ne!(right, left);
    let [plain, dirty] = [0.0, 1.0].map(|amount| {
        let skin: Skin = serde_json::from_str(&format!(
            r##"{{ "inputs": {{ "tone": "#c58c6a" }}, "layers": {{ "dirt":
                {{ "inputs": {{ "amount": {amount} }} }} }} }}"##
        ))
        .unwrap();
        paint(&SkinRequest {
            skin: &skin,
            face_seed: 3,
            age: 0.5,
            gender: 0.5,
            layout,
            eyes: None,
            fine: false,
            threads: 4,
        })
        .unwrap()
    });
    // The mean light and the mean roughness of the islands in a box of the image.
    let look = |skin: &SkinImage, [left, top, right, bottom]: [u32; 4]| {
        let surface = skin.maps.surface.as_ref().unwrap();
        let (mut light, mut rough, mut count) = (0.0, 0.0, 0.0);
        for pixel in (top..bottom).flat_map(|y| (left..right).map(move |x| y * SIZE + x)) {
            if layout.owners()[pixel as usize] != NO_OWNER {
                let at = pixel as usize * 4;
                light += skin.color[at..at + 3]
                    .iter()
                    .map(|c| f32::from(*c))
                    .sum::<f32>()
                    / 3.0;
                rough += f32::from(surface[at + 1]);
                count += 1.0;
            }
        }
        [light / count, rough / count]
    };
    for area in [
        [740, 1645, 1135, 2024],
        [1168, 1646, 1562, 2025],
        [1985, 940, 2030, 1180],
        [330, 70, 440, 130],
    ] {
        let ([light, rough], [darker, duller]) = (look(&plain, area), look(&dirty, area));
        assert!(
            darker < 0.85 * light && duller > rough + 20.0,
            "{area:?}: {light} {darker} {rough} {duller}"
        );
    }
    // The dirt under the nail of each index finger, and the lighter plate behind it.
    let lost = |x: u32, y: u32| {
        let at = ((y * SIZE + x) * 4) as usize;
        let sum = |skin: &SkinImage| {
            skin.color[at..at + 3]
                .iter()
                .map(|c| i32::from(*c))
                .sum::<i32>()
        };
        sum(&plain) - sum(&dirty)
    };
    for x in [1023, 1279] {
        let edge = (2004..2020).map(|y| lost(x, y)).max().unwrap();
        assert!(
            edge > 200 && edge > lost(x, 2003) + 60,
            "{edge} {}",
            lost(x, 2003)
        );
    }
    // A point of the face and its mirror image: 1058 is the row of the centre line.
    let differ =
        (20..120).filter(|off| (lost(1780, 1058 + off) - lost(1780, 1058 - off)).abs() > 20);
    assert!(differ.count() > 10);
}

/// Prints how long the skin of the real body takes, for `docs/performance.md`:
/// `cargo test --release ... -- --ignored --nocapture paint_time`.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, and a quiet machine"]
fn paint_time_of_the_real_body() {
    use human_core::recipe::Skin;
    use human_face::skin::{SkinRequest, paint, relief};
    use std::time::Instant;
    let packages = packages();
    let id: AssetId = "human.core/models/hm08".parse().unwrap();
    let base = packages[0].load_model(&id).unwrap().base;
    let found = layout(&base);
    let layout: &Layout = found.as_ref().as_ref().expect("layout");
    let begin = Instant::now();
    relief().unwrap();
    println!("the relief tiles: {:.0?}", begin.elapsed());
    let skin: Skin =
        serde_json::from_str(r#"{ "layers": { "freckles": { "inputs": { "amount": 0.8 } } } }"#)
            .unwrap();
    for fine in [false, true, false, true] {
        let request = SkinRequest {
            skin: &skin,
            face_seed: 3,
            age: 0.8,
            gender: 0.5,
            layout,
            eyes: None,
            fine,
            threads: 4,
        };
        let begin = Instant::now();
        let image = paint(&request).unwrap();
        println!(
            "fine {fine}: {:.0?}, {} MiB",
            begin.elapsed(),
            image.bytes() >> 20
        );
    }
}

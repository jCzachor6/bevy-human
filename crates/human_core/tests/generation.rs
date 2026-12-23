//! Small-mesh checks of the shipped body evaluator. No package fixture and no Python.
use human_core::{
    build::{GeneratedHuman, ResolvedHuman, generate},
    catalog::*,
    deform::*,
    geometry::{BaseModel, SparseDelta, TargetSet},
    recipe::{AGE_KNOTS, HumanRecipe},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const PACKAGE: &str = "human.core";
const REVISION: &str = "hm08-v1";

fn model_id() -> AssetId {
    AssetId::new(format!("{PACKAGE}/models/hm08")).unwrap()
}

fn digest() -> ContentDigest {
    ContentDigest::of(b"model")
}

fn triangle() -> BaseModel {
    BaseModel {
        id: model_id(),
        digest: digest(),
        logical_positions: vec![Vec3::ZERO, Vec3::Y, Vec3::Z],
        uvs: vec![Vec2::ZERO, Vec2::X, Vec2::Y],
        polygons: vec![],
        groups: BTreeMap::new(),
        visible_body_vertices: vec![0, 1, 2],
    }
}

fn surface() -> RenderSurface {
    RenderSurface {
        render_to_logical: vec![0, 1, 2],
        uvs: vec![Vec2::ZERO, Vec2::X, Vec2::Y],
        indices: vec![0, 1, 2],
        ..Default::default()
    }
}

fn delta(vertex: u32, delta: Vec3) -> Vec<SparseDelta> {
    vec![SparseDelta { vertex, delta }]
}

fn targets(pairs: &[(&str, Vec3)]) -> TargetSet {
    TargetSet {
        targets: pairs
            .iter()
            .map(|(id, value)| ((*id).to_string(), delta(0, *value)))
            .collect(),
    }
}

fn catalog(
    controls: BTreeMap<String, ControlSpec>,
    body_controls: BTreeSet<String>,
) -> HumanCatalog {
    let material = AssetId::new(format!("{PACKAGE}/materials/skin-default")).unwrap();
    HumanCatalog {
        packages: BTreeMap::from([(
            PackageId::new(PACKAGE).unwrap(),
            PackageEntry {
                revision: REVISION.into(),
                digest: ContentDigest::of(b"package"),
                dependencies: BTreeMap::new(),
            },
        )]),
        models: BTreeMap::from([(
            model_id(),
            ModelEntry {
                digest: digest(),
                profiles: BTreeSet::from(["human-default".into()]),
                default_material: material.clone(),
                body_controls,
                controls,
            },
        )]),
        materials: BTreeSet::from([material]),
        ..HumanCatalog::default()
    }
}

fn range(min: f64, max: f64, default: f64) -> NumericRange {
    NumericRange { min, max, default }
}

fn paired(default: f64) -> ControlSpec {
    ControlSpec {
        kind: ControlKind::Paired,
        range: range(-1.0, 1.0, default),
    }
}

fn single(default: f64) -> ControlSpec {
    ControlSpec {
        kind: ControlKind::Single,
        range: range(0.0, 1.0, default),
    }
}

fn assets(
    controls: BTreeMap<String, ControlSpec>,
    body_controls: BTreeSet<String>,
    program: DeformationProgram,
    target_set: TargetSet,
) -> (HumanCatalog, BaseModel, BodyAssets) {
    (
        catalog(controls, body_controls),
        triangle(),
        BodyAssets {
            targets: target_set,
            program,
            render: surface(),
            ranges: Vec::new(),
            visible_indices: None,
        },
    )
}

fn recipe(extra: &str) -> ValidatedRecipe {
    HumanRecipe::from_json(&format!(
        r#"{{"format":"bevy-human","packages":[{{"id":"{PACKAGE}","revision":"{REVISION}"}}],"model":"{PACKAGE}/models/hm08"{extra}}}"#
    ))
    .unwrap()
}

fn run(extra: &str, fixture: (HumanCatalog, BaseModel, BodyAssets)) -> GeneratedHuman {
    run_recipe(recipe(extra), fixture)
}

fn run_recipe(
    checked: ValidatedRecipe,
    fixture: (HumanCatalog, BaseModel, BodyAssets),
) -> GeneratedHuman {
    let (catalog, base, body) = fixture;
    let resolved = ResolvedHuman::with_body(
        checked,
        Arc::new(catalog),
        Arc::new(base),
        body,
        &Capabilities::body_generation(),
    )
    .unwrap();
    generate(&resolved).unwrap()
}

fn with_modifier(extra: &str, id: &str, value: f64) -> ValidatedRecipe {
    let mut raw = recipe(extra).into_recipe();
    raw.modifiers.insert(id.into(), value);
    raw.validate().unwrap()
}

fn with_age(age: f64) -> ValidatedRecipe {
    let mut raw = recipe(r#","geometry":{"origin":"source"}"#).into_recipe();
    raw.body.age = age;
    raw.validate().unwrap()
}

fn bits(positions: &[Vec3]) -> Vec<[u32; 3]> {
    positions
        .iter()
        .map(|position| {
            [
                position.x.to_bits(),
                position.y.to_bits(),
                position.z.to_bits(),
            ]
        })
        .collect()
}

#[test]
fn paired_branches_use_independent_deltas_and_keep_small_weights() {
    let program = DeformationProgram {
        details: BTreeMap::from([(
            "detail/paired".into(),
            DetailBinding {
                negative: Some("branch/negative".into()),
                positive: "branch/positive".into(),
            },
        )]),
        components: BTreeMap::new(),
        groups: Vec::new(),
    };
    let target_set = targets(&[("branch/positive", Vec3::X), ("branch/negative", Vec3::Y)]);
    let controls = BTreeMap::from([("detail/paired".into(), paired(0.0))]);
    let positive = run(
        r#","geometry":{"origin":"source"},"modifiers":{"detail/paired":0.25}"#,
        assets(
            controls.clone(),
            BTreeSet::new(),
            program.clone(),
            target_set.clone(),
        ),
    );
    assert_eq!(positive.logical_positions[0], Vec3::new(0.25, 0.0, 0.0));
    let negative = run(
        r#","geometry":{"origin":"source"},"modifiers":{"detail/paired":-0.5}"#,
        assets(
            controls.clone(),
            BTreeSet::new(),
            program.clone(),
            target_set.clone(),
        ),
    );
    assert_eq!(negative.logical_positions[0], Vec3::new(0.0, 0.5, 0.0));
    assert_ne!(negative.logical_positions[0], -Vec3::X);
    let small = 1.0f32 / 4096.0;
    let tiny = run_recipe(
        with_modifier(
            r#","geometry":{"origin":"source"}"#,
            "detail/paired",
            f64::from(small),
        ),
        assets(controls, BTreeSet::new(), program, target_set),
    );
    assert!(small < 0.001);
    assert_eq!(tiny.logical_positions[0].x.to_bits(), small.to_bits());
    assert_eq!(tiny.logical_positions[0].y.to_bits(), 0.0f32.to_bits());
}

#[test]
fn single_branch_uses_its_catalog_value_and_default() {
    let program = DeformationProgram {
        details: BTreeMap::from([(
            "detail/single".into(),
            DetailBinding {
                negative: None,
                positive: "branch/only".into(),
            },
        )]),
        components: BTreeMap::new(),
        groups: Vec::new(),
    };
    let target_set = targets(&[("branch/only", Vec3::X)]);
    let controls = BTreeMap::from([("detail/single".into(), single(0.25))]);
    let explicit = run(
        r#","geometry":{"origin":"source"},"modifiers":{"detail/single":0.25}"#,
        assets(
            controls.clone(),
            BTreeSet::new(),
            program.clone(),
            target_set.clone(),
        ),
    );
    let omitted = run(
        r#","geometry":{"origin":"source"}"#,
        assets(controls, BTreeSet::new(), program, target_set),
    );
    assert_eq!(explicit.logical_positions[0], Vec3::new(0.25, 0.0, 0.0));
    assert_eq!(
        bits(&explicit.logical_positions),
        bits(&omitted.logical_positions)
    );
}

#[test]
fn null_link_adds_nothing_and_a_missing_target_is_an_asset_error() {
    let program = DeformationProgram {
        details: BTreeMap::new(),
        components: BTreeMap::from([(
            "shape".into(),
            MacroComponentSpec {
                body_field: "height".into(),
                values: vec!["off".into(), "on".into()],
                knots: vec![0.0, 1.0],
            },
        )]),
        groups: vec![MacroGroupSpec {
            name: "shape".into(),
            components: vec!["shape".into()],
            entries: vec![
                MacroLink {
                    indices: vec![0],
                    target: None,
                },
                MacroLink {
                    indices: vec![1],
                    target: Some("shape/on".into()),
                },
            ],
        }],
    };
    let body = BTreeSet::from(["height".into()]);
    let off = run(
        r#","geometry":{"origin":"source"},"body":{"height":0}"#,
        assets(
            BTreeMap::new(),
            body.clone(),
            program.clone(),
            targets(&[("shape/on", Vec3::X)]),
        ),
    );
    assert_eq!(off.logical_positions[0], Vec3::ZERO);
    let half = run(
        r#","geometry":{"origin":"source"},"body":{"height":0.5}"#,
        assets(
            BTreeMap::new(),
            body.clone(),
            program.clone(),
            targets(&[("shape/on", Vec3::X)]),
        ),
    );
    assert_eq!(half.logical_positions[0], Vec3::new(0.5, 0.0, 0.0));
    let err = ResolvedHuman::with_body(
        recipe(r#","geometry":{"origin":"source"},"body":{"height":1}"#),
        Arc::new(catalog(BTreeMap::new(), body)),
        Arc::new(triangle()),
        BodyAssets {
            targets: targets(&[]),
            program,
            render: surface(),
            ranges: Vec::new(),
            visible_indices: None,
        },
        &Capabilities::body_generation(),
    )
    .unwrap();
    assert_eq!(
        generate(&err).unwrap_err().code,
        ErrorCode::HumanMissingAsset
    );
}

#[test]
fn macro_product_aggregates_aliases_and_keeps_a_subthreshold_weight() {
    let component = |field: &str| MacroComponentSpec {
        body_field: field.into(),
        values: vec!["low".into(), "high".into()],
        knots: vec![0.0, 1.0],
    };
    let program = DeformationProgram {
        details: BTreeMap::new(),
        components: BTreeMap::from([
            ("gender".into(), component("gender")),
            ("muscle".into(), component("muscle")),
        ]),
        groups: vec![MacroGroupSpec {
            name: "blend".into(),
            components: vec!["gender".into(), "muscle".into()],
            entries: vec![
                MacroLink {
                    indices: vec![0, 0],
                    target: Some("shared".into()),
                },
                MacroLink {
                    indices: vec![1, 0],
                    target: Some("shared".into()),
                },
                MacroLink {
                    indices: vec![0, 1],
                    target: None,
                },
                MacroLink {
                    indices: vec![1, 1],
                    target: None,
                },
            ],
        }],
    };
    let body = BTreeSet::from(["gender".into(), "muscle".into()]);
    let summed = run(
        r#","geometry":{"origin":"source"},"body":{"gender":0.75,"muscle":0.5}"#,
        assets(
            BTreeMap::new(),
            body.clone(),
            program.clone(),
            targets(&[("shared", Vec3::X)]),
        ),
    );
    // Both gender rows of the low muscle column alias onto one target: 0.25 * 0.5 + 0.75 * 0.5.
    assert_eq!(summed.logical_positions[0].x.to_bits(), 0.5f32.to_bits());
    let mut small_program = program;
    small_program.groups[0].entries[0].target = None;
    let small = 1.0f32 / 4096.0;
    let mut tiny_recipe = recipe(r#","geometry":{"origin":"source"}"#).into_recipe();
    tiny_recipe.body.gender = f64::from(small);
    tiny_recipe.body.muscle = 0.0;
    let tiny = run_recipe(
        tiny_recipe.validate().unwrap(),
        assets(
            BTreeMap::new(),
            body,
            small_program,
            targets(&[("shared", Vec3::X)]),
        ),
    );
    assert!(small < 0.001);
    assert_eq!(tiny.logical_positions[0].x.to_bits(), small.to_bits());
}

#[test]
fn phenotype_sum_accepts_only_a_tiny_rounding_difference() {
    let program = DeformationProgram {
        details: BTreeMap::new(),
        components: BTreeMap::from([(
            "phenotype".into(),
            MacroComponentSpec {
                body_field: "phenotype".into(),
                values: vec!["african".into(), "asian".into(), "caucasian".into()],
                knots: Vec::new(),
            },
        )]),
        groups: vec![MacroGroupSpec {
            name: "phenotype".into(),
            components: vec!["phenotype".into()],
            entries: vec![
                MacroLink {
                    indices: vec![0],
                    target: Some("african".into()),
                },
                MacroLink {
                    indices: vec![1],
                    target: Some("asian".into()),
                },
                MacroLink {
                    indices: vec![2],
                    target: Some("caucasian".into()),
                },
            ],
        }],
    };
    let target_set = targets(&[
        ("african", Vec3::X),
        ("asian", Vec3::Y),
        ("caucasian", Vec3::Z),
    ]);
    let body = BTreeSet::from(["phenotype".into()]);
    let (catalog, base, assets) = assets(BTreeMap::new(), body, program, target_set);
    let model = catalog.models.values().next().unwrap().clone();
    let mut accepted = recipe(r#","geometry":{"origin":"source"}"#).into_recipe();
    accepted.body.phenotype.african = 0.5 + 5e-7;
    accepted.body.phenotype.asian = 0.5;
    accepted.body.phenotype.caucasian = 0.0;
    let generated = deform_recipe(
        &accepted,
        &model,
        &base.logical_positions,
        &base.visible_body_vertices,
        &assets,
        ContentDigest::of(b"phenotype"),
    )
    .unwrap();
    let sum = 1.0 + 5e-7;
    assert_eq!(
        generated.logical_positions[0].x.to_bits(),
        (((0.5 + 5e-7) / sum) as f32).to_bits()
    );
    assert_eq!(
        generated.logical_positions[0].y.to_bits(),
        ((0.5 / sum) as f32).to_bits()
    );
    assert_eq!(generated.logical_positions[0].z.to_bits(), 0.0f32.to_bits());
    let mut rejected = accepted;
    rejected.body.phenotype.caucasian = 2e-6;
    assert_eq!(
        deform_recipe(
            &rejected,
            &model,
            &base.logical_positions,
            &base.visible_body_vertices,
            &assets,
            ContentDigest::of(b"phenotype"),
        )
        .unwrap_err()
        .code,
        ErrorCode::HumanRange
    );
}

#[test]
fn age_knots_agree_across_adjacent_segments_and_apply_without_a_cutoff() {
    for (index, knot) in AGE_KNOTS.iter().enumerate() {
        if index + 1 < AGE_KNOTS.len() {
            let right = segment_weights(&AGE_KNOTS, index, f64::from(*knot)).unwrap();
            assert!((right[index] - 1.0).abs() < 1e-12);
            assert!(right.iter().filter(|weight| **weight != 0.0).count() == 1);
        }
        if index > 0 {
            let left = segment_weights(&AGE_KNOTS, index - 1, f64::from(*knot)).unwrap();
            let right = if index + 1 < AGE_KNOTS.len() {
                segment_weights(&AGE_KNOTS, index, f64::from(*knot)).unwrap()
            } else {
                segment_weights(&AGE_KNOTS, index - 1, f64::from(*knot)).unwrap()
            };
            for (left_weight, right_weight) in left.iter().zip(&right) {
                assert!((left_weight - right_weight).abs() < 1e-12);
            }
            let chosen = piecewise_linear_weights(&AGE_KNOTS, f64::from(*knot)).unwrap();
            for (chosen_weight, left_weight) in chosen.iter().zip(&left) {
                assert!((chosen_weight - left_weight).abs() < 1e-12);
            }
        }
    }
    let names = ["baby", "child", "young", "old"];
    let program = DeformationProgram {
        details: BTreeMap::new(),
        components: BTreeMap::from([(
            "age".into(),
            MacroComponentSpec {
                body_field: "age".into(),
                values: names.iter().map(|name| (*name).to_string()).collect(),
                knots: AGE_KNOTS.to_vec(),
            },
        )]),
        groups: vec![MacroGroupSpec {
            name: "age".into(),
            components: vec!["age".into()],
            entries: (0..4)
                .map(|index| MacroLink {
                    indices: vec![index],
                    target: Some(format!("age/{}", names[index as usize])),
                })
                .collect(),
        }],
    };
    let target_set = targets(&[
        ("age/baby", Vec3::new(1.0, 0.0, 0.0)),
        ("age/child", Vec3::new(2.0, 0.0, 0.0)),
        ("age/young", Vec3::new(3.0, 0.0, 0.0)),
        ("age/old", Vec3::new(4.0, 0.0, 0.0)),
    ]);
    let body = BTreeSet::from(["age".into()]);
    for (index, knot) in AGE_KNOTS.iter().enumerate() {
        let generated = run_recipe(
            with_age(f64::from(*knot)),
            assets(
                BTreeMap::new(),
                body.clone(),
                program.clone(),
                target_set.clone(),
            ),
        );
        assert_eq!(
            generated.logical_positions[0].x.to_bits(),
            (index as f32 + 1.0).to_bits()
        );
    }
    let small = 1.0f32 / 4096.0;
    let generated = run_recipe(
        with_age(f64::from(AGE_KNOTS[1]) * f64::from(small)),
        assets(BTreeMap::new(), body, program, target_set),
    );
    let expected = 1.0 + small;
    assert!(small < 0.001);
    assert_eq!(
        generated.logical_positions[0].x.to_bits(),
        expected.to_bits()
    );
}

#[test]
fn rebuilds_match_after_a_different_build_and_after_key_reordering() {
    let program = DeformationProgram {
        details: BTreeMap::from([
            (
                "detail/a".into(),
                DetailBinding {
                    negative: Some("a/negative".into()),
                    positive: "a/positive".into(),
                },
            ),
            (
                "detail/b".into(),
                DetailBinding {
                    negative: None,
                    positive: "b/only".into(),
                },
            ),
        ]),
        components: BTreeMap::new(),
        groups: Vec::new(),
    };
    let target_set = targets(&[
        ("a/positive", Vec3::X),
        ("a/negative", Vec3::Y),
        ("b/only", Vec3::Z),
    ]);
    let controls = BTreeMap::from([
        ("detail/a".into(), paired(0.0)),
        ("detail/b".into(), single(0.0)),
    ]);
    let build = |extra: &str| {
        let (catalog, base, body) = assets(
            controls.clone(),
            BTreeSet::new(),
            program.clone(),
            target_set.clone(),
        );
        ResolvedHuman::with_body(
            recipe(extra),
            Arc::new(catalog),
            Arc::new(base),
            body,
            &Capabilities::body_generation(),
        )
        .unwrap()
    };
    let first_human =
        build(r#","geometry":{"origin":"source"},"modifiers":{"detail/b":0.25,"detail/a":-0.5}"#);
    let base_before = first_human.model.logical_positions.clone();
    let first = generate(&first_human).unwrap();
    let other = generate(&build(
        r#","geometry":{"origin":"source"},"modifiers":{"detail/a":1}"#,
    ))
    .unwrap();
    let second = generate(&first_human).unwrap();
    assert_ne!(
        bits(&first.logical_positions),
        bits(&other.logical_positions)
    );
    assert_eq!(
        bits(&first.logical_positions),
        bits(&second.logical_positions)
    );
    assert_eq!(first_human.model.logical_positions, base_before);
    let reordered = generate(&build(
        r#","geometry":{"origin":"source"},"modifiers":{"detail/a":-0.5,"detail/b":0.25}"#,
    ))
    .unwrap();
    assert_eq!(
        bits(&first.logical_positions),
        bits(&reordered.logical_positions)
    );
}

#[test]
fn seam_copies_match_and_feet_origin_ignores_helper_ground_shoe_and_hair() {
    let mut base = triangle();
    base.logical_positions = vec![
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(1.0, 4.0, 0.0),
        Vec3::new(0.0, 5.0, 1.0),
        Vec3::new(0.0, -5.0, 0.0),
    ];
    base.visible_body_vertices.push(3);
    let render = RenderSurface {
        render_to_logical: vec![0, 1, 2, 0],
        uvs: vec![Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::splat(0.5)],
        indices: vec![0, 1, 2, 3, 1, 2],
        ..Default::default()
    };
    let body = BodyAssets {
        visible_indices: None,
        targets: targets(&[("shift", Vec3::X)]),
        program: DeformationProgram {
            details: BTreeMap::from([(
                "detail/single".into(),
                DetailBinding {
                    negative: None,
                    positive: "shift".into(),
                },
            )]),
            components: BTreeMap::new(),
            groups: Vec::new(),
        },
        render,
        ranges: vec![
            VertexRange {
                name: "ground".into(),
                start: 3,
                end: 3,
            },
            VertexRange {
                name: "helper-shoe".into(),
                start: 3,
                end: 3,
            },
            VertexRange {
                name: "helper-hair".into(),
                start: 3,
                end: 3,
            },
        ],
    };
    let controls = BTreeMap::from([("detail/single".into(), single(0.0))]);
    let catalog = catalog(controls, BTreeSet::new());
    let feet = ResolvedHuman::with_body(
        recipe(r#","modifiers":{"detail/single":1}"#),
        Arc::new(catalog.clone()),
        Arc::new(base.clone()),
        body.clone(),
        &Capabilities::body_generation(),
    )
    .unwrap();
    let generated = generate(&feet).unwrap();
    assert_eq!(generated.logical_positions[0], Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(
        generated.logical_positions[3].y.to_bits(),
        (-7.0f32).to_bits()
    );
    assert_eq!(generated.body.positions[0], generated.body.positions[3]);
    assert_eq!(
        generated.body.positions[0],
        generated.logical_positions[generated.body.render_to_logical[0] as usize]
    );
    assert!(
        generated
            .body
            .normals
            .iter()
            .all(|normal| normal.is_finite())
    );
    assert!(generated.rest_bounds.min.is_finite() && generated.rest_bounds.max.is_finite());
    assert_eq!(
        generated.body.indices,
        feet.body.as_ref().unwrap().render.indices
    );
    let source = ResolvedHuman::with_body(
        recipe(r#","geometry":{"origin":"source"},"modifiers":{"detail/single":1}"#),
        Arc::new(catalog),
        Arc::new(base),
        body,
        &Capabilities::body_generation(),
    )
    .unwrap();
    let untouched = generate(&source).unwrap();
    assert_eq!(untouched.logical_positions[0], Vec3::new(1.0, 2.0, 0.0));
    assert_eq!(untouched.logical_positions[3], Vec3::new(0.0, -5.0, 0.0));
    assert!(range_excluded_from_feet("helper-joints"));
    assert!(range_excluded_from_feet("ground"));
    assert!(range_excluded_from_feet("shoes"));
    assert!(range_excluded_from_feet("helper-hair"));
    assert!(!range_excluded_from_feet("body"));
}

#[test]
fn body_and_details_generate_while_later_stages_stay_unsupported() {
    let program = DeformationProgram {
        details: BTreeMap::from([(
            "detail/single".into(),
            DetailBinding {
                negative: None,
                positive: "shift".into(),
            },
        )]),
        components: BTreeMap::from([(
            "age".into(),
            MacroComponentSpec {
                body_field: "age".into(),
                values: vec!["young".into(), "old".into()],
                knots: vec![0.0, 1.0],
            },
        )]),
        groups: vec![MacroGroupSpec {
            name: "age".into(),
            components: vec!["age".into()],
            entries: vec![
                MacroLink {
                    indices: vec![0],
                    target: None,
                },
                MacroLink {
                    indices: vec![1],
                    target: Some("age/old".into()),
                },
            ],
        }],
    };
    let generated = run(
        r#","geometry":{"origin":"source"},"body":{"age":1},"modifiers":{"detail/single":1}"#,
        assets(
            BTreeMap::from([("detail/single".into(), single(0.0))]),
            BTreeSet::from(["age".into()]),
            program,
            targets(&[("shift", Vec3::X), ("age/old", Vec3::Z)]),
        ),
    );
    assert_eq!(generated.logical_positions[0], Vec3::new(1.0, 0.0, 1.0));
    assert!(generated.attachments.is_empty() && generated.rig.is_none());
    let adult =
        HumanRecipe::from_json(include_str!("../../../assets/humans/adult.human.json")).unwrap();
    assert_eq!(
        adult
            .check_capabilities(&Capabilities::body_generation())
            .unwrap_err()
            .code,
        ErrorCode::HumanUnsupportedFeature
    );
    for (extra, pointer) in [
        (r#","surface":{"roughness":0.2}"#, "/surface"),
        (
            r#","attachments":[{"slot":"clothes","asset":"human.core/clothes/example"}]"#,
            "/attachments",
        ),
        (
            r#","geometry":{"proxy":"human.core/proxies/example"}"#,
            "/geometry/proxy",
        ),
        (r#","rig":{"asset":"human.core/rigs/example"}"#, "/rig"),
        (
            r#","rig":{"asset":"human.core/rigs/example"},"pose":{"body_units":{"Head":0.1}}"#,
            "/rig",
        ),
        (
            r#","rig":{"asset":"human.core/rigs/example"},"pose":{"animation":{"asset":"human.core/animations/walk"}}"#,
            "/rig",
        ),
    ] {
        let err = recipe(extra)
            .check_capabilities(&Capabilities::body_generation())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::HumanUnsupportedFeature);
        assert_eq!(err.pointer, pointer);
    }
    let posed = Capabilities {
        rig: true,
        ..Capabilities::body_generation()
    };
    assert_eq!(
        recipe(r#","rig":{"asset":"human.core/rigs/example"},"pose":{"body_units":{"Head":0.1}}"#)
            .check_capabilities(&posed)
            .unwrap_err()
            .pointer,
        "/pose"
    );
    let animated = Capabilities {
        rig: true,
        pose: true,
        ..Capabilities::body_generation()
    };
    assert_eq!(
        recipe(r#","rig":{"asset":"human.core/rigs/example"},"pose":{"animation":{"asset":"human.core/animations/walk"}}"#)
            .check_capabilities(&animated)
            .unwrap_err()
            .pointer,
        "/pose/animation"
    );
    let mut rich = catalog(BTreeMap::new(), BTreeSet::new());
    let rig_id = AssetId::new(format!("{PACKAGE}/rigs/example")).unwrap();
    rich.rigs.insert(
        rig_id.clone(),
        RigEntry {
            compatibility: CompatibleAsset {
                models: BTreeSet::from([digest()]),
            },
            joint_count: 1,
            body_units: BTreeMap::new(),
            face_units: BTreeMap::new(),
        },
    );
    let resolved = ResolvedHuman::with_body(
        recipe(r#","rig":{"asset":"human.core/rigs/example"}"#),
        Arc::new(rich),
        Arc::new(triangle()),
        BodyAssets {
            targets: targets(&[]),
            program: DeformationProgram {
                details: BTreeMap::new(),
                components: BTreeMap::new(),
                groups: Vec::new(),
            },
            render: surface(),
            ranges: Vec::new(),
            visible_indices: None,
        },
        &Capabilities {
            rig: true,
            ..Capabilities::body_generation()
        },
    )
    .unwrap();
    // S6 accepts rigged generation, so a resolved rig without source landmarks is a missing asset.
    assert_eq!(
        generate(&resolved).unwrap_err().code,
        ErrorCode::HumanMissingAsset
    );
}

#[test]
fn catalog_controls_bind_to_one_native_operation() {
    let program = DeformationProgram {
        details: BTreeMap::from([
            (
                "detail/paired".into(),
                DetailBinding {
                    negative: Some("negative".into()),
                    positive: "positive".into(),
                },
            ),
            (
                "detail/single".into(),
                DetailBinding {
                    negative: None,
                    positive: "only".into(),
                },
            ),
        ]),
        components: BTreeMap::from([(
            "age".into(),
            MacroComponentSpec {
                body_field: "age".into(),
                values: vec!["young".into(), "old".into()],
                knots: vec![0.0, 1.0],
            },
        )]),
        groups: Vec::new(),
    };
    let model = catalog(
        BTreeMap::from([
            ("detail/paired".into(), paired(0.0)),
            ("detail/single".into(), single(0.0)),
        ]),
        BTreeSet::from(["age".into()]),
    );
    let operations = bind_catalog(model.models.values().next().unwrap(), &program).unwrap();
    assert_eq!(operations.len(), 3);
    assert!(matches!(
        operations[0],
        NativeOperation::PairedDetail { .. }
    ));
    assert!(matches!(
        operations[1],
        NativeOperation::SingleDetail { .. }
    ));
    assert!(matches!(operations[2], NativeOperation::MacroBlend { .. }));
    let mut missing = model.clone();
    missing
        .models
        .values_mut()
        .next()
        .unwrap()
        .body_controls
        .insert("weight".into());
    assert_eq!(
        bind_catalog(missing.models.values().next().unwrap(), &program)
            .unwrap_err()
            .code,
        ErrorCode::HumanIncompatibleAsset
    );
}

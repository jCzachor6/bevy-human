use human_core::{catalog::*, recipe::*, *};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MINIMAL: &str = include_str!("../../../assets/humans/default.human.json");
const FULL: &str = include_str!("../../../assets/humans/adult.human.json");
const UAL: &str = include_str!("../../../assets/humans/ual-walk.human.json");

fn altered(change: impl FnOnce(&mut Value)) -> HumanResult<ValidatedRecipe> {
    let mut value: Value = serde_json::from_str(MINIMAL).unwrap();
    change(&mut value);
    HumanRecipe::from_json(&value.to_string())
}

fn catalog() -> HumanCatalog {
    let recipe = HumanRecipe::from_json(MINIMAL).unwrap().into_recipe();
    let pin = &recipe.packages[0];
    let material = AssetId::new("human.core/materials/skin-default").unwrap();
    HumanCatalog {
        packages: BTreeMap::from([(
            pin.id.clone(),
            PackageEntry {
                revision: pin.revision.clone(),
                digest: ContentDigest::of(b"package"),
                dependencies: BTreeMap::new(),
            },
        )]),
        models: BTreeMap::from([(
            recipe.model,
            ModelEntry {
                digest: ContentDigest::of(b"model"),
                profiles: BTreeSet::from(["human-default".into()]),
                default_material: material.clone(),
                body_controls: BTreeSet::new(),
                controls: BTreeMap::from([(
                    "head/head-scale-horiz-decr|incr".into(),
                    ControlSpec {
                        kind: ControlKind::Paired,
                        range: NumericRange {
                            min: -1.0,
                            max: 1.0,
                            default: 0.0,
                        },
                    },
                )]),
            },
        )]),
        materials: BTreeSet::from([material]),
        ..HumanCatalog::default()
    }
}

#[test]
fn all_author_examples_validate_against_the_generated_schema() {
    let schema = HumanRecipe::schema().to_value();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    let validator = jsonschema::validator_for(&schema).unwrap();
    for text in [
        MINIMAL,
        FULL,
        UAL,
        include_str!("../../../assets/humans/jelly-mannequin.human.json"),
        include_str!("../../../assets/humans/jelly-tunic.human.json"),
        include_str!("../../../assets/humans/hair-long.human.json"),
        include_str!("../../../assets/humans/hair-short.human.json"),
        include_str!("../../../assets/humans/hair-ponytail.human.json"),
        include_str!("../../../assets/humans/hair-braid.human.json"),
        include_str!("../../../assets/humans/hair-afro.human.json"),
        include_str!("../../../assets/humans/dressed.human.json"),
        include_str!("../../../assets/humans/dressed-short.human.json"),
        include_str!("../../../assets/humans/dressed-tall.human.json"),
        include_str!("../../../assets/humans/dressed-heavy.human.json"),
        include_str!("../../../assets/humans/dressed-long-arms.human.json"),
        include_str!("../../../assets/humans/dressed-proxy.human.json"),
        include_str!("../../../assets/humans/dressed-layers.human.json"),
        include_str!("../../../assets/humans/rigged.human.json"),
        include_str!("../../../assets/humans/rigged-gpu4.human.json"),
        include_str!("../../../assets/humans/dressed-rigged.human.json"),
        include_str!("../../../assets/humans/dressed-walk.human.json"),
        include_str!("../../../assets/humans/posed.human.json"),
        include_str!("../../../assets/humans/ual-walk-root-motion.human.json"),
        include_str!("../../../assets/humans/ual-face-layer.human.json"),
    ] {
        let value: Value = serde_json::from_str(text).unwrap();
        validator.validate(&value).unwrap();
        let checked = HumanRecipe::from_json(text).unwrap();
        let expanded: Value = serde_json::from_str(&checked.canonical_json().unwrap()).unwrap();
        validator.validate(&expanded).unwrap();
        assert!(expanded.get("schema_version").is_none());
        assert_eq!(
            checked,
            HumanRecipe::from_json(&expanded.to_string()).unwrap()
        );
    }
    for bad in [
        json!({"schema_version": 1}),
        json!({"body": {"height": 2.0}}),
        json!({"rig": {"asset": "ual.core/rigs/ual1", "skinning": "cpu_exact"}}),
    ] {
        let mut value: Value = serde_json::from_str(MINIMAL).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(!validator.is_valid(&value));
        assert!(HumanRecipe::from_json(&value.to_string()).is_err());
    }
}

#[test]
fn installed_schema_matches_rust_types() {
    let committed: Value =
        serde_json::from_str(include_str!("../../../schemas/human.schema.json")).unwrap();
    assert_eq!(
        committed,
        HumanRecipe::schema().to_value(),
        "run human_tool schema --output schemas/human.schema.json"
    );
}

#[test]
fn duplicate_keys_and_unknown_fields_have_exact_json_pointers() {
    for (fragment, pointer) in [
        (
            r#""metadata":{"nested":{"a/b~c":1,"a/b~c":2}}"#,
            "/metadata/nested/a~1b~0c",
        ),
        (
            r#""modifiers":{"head/a":0,"head/a":1}"#,
            "/modifiers/head~1a",
        ),
        (r#""body":{"height":0.4,"height":0.5}"#, "/body/height"),
    ] {
        let text = format!("{},{} }}", MINIMAL.trim().trim_end_matches('}'), fragment);
        let error = HumanRecipe::from_json(&text).unwrap_err();
        assert_eq!(
            (error.code, error.pointer.as_str()),
            (ErrorCode::HumanDuplicateKey, pointer)
        );
    }
    let error = altered(|v| v["body"] = json!({"hieght": 0.3})).unwrap_err();
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanUnknownField, "/body/hieght")
    );
    let trailing = format!("{MINIMAL} {{}}");
    assert_eq!(
        HumanRecipe::from_json(&trailing).unwrap_err().code,
        ErrorCode::HumanSyntax
    );
}

#[test]
fn range_blend_and_pose_errors_are_not_silently_clamped() {
    for height in [-0.01, 1.01] {
        let error = altered(|v| v["body"] = json!({"height": height})).unwrap_err();
        assert_eq!(
            (error.code, error.pointer.as_str()),
            (ErrorCode::HumanRange, "/body/height")
        );
    }
    let error = altered(|v| {
        v["body"] = json!({"phenotype": {"african": 0.2, "asian": 0.2, "caucasian": 0.2}})
    })
    .unwrap_err();
    assert_eq!(error.pointer, "/body/phenotype");
    let checked = altered(|v| {
        v["body"] = json!({"phenotype": {"african": 0.2, "asian": 0.3, "caucasian": 0.5000001}})
    })
    .unwrap();
    let blend = &checked.recipe().body.phenotype;
    assert!((blend.african + blend.asian + blend.caucasian - 1.0).abs() < 1e-14);
    let canonical = checked.canonical_json().unwrap();
    assert_eq!(
        canonical,
        HumanRecipe::from_json(&canonical)
            .unwrap()
            .canonical_json()
            .unwrap()
    );
    let error = altered(|v| v["pose"] = json!({"face_units": {"JawDrop": 0.2}})).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanRigRequired);
    let mut recipe = HumanRecipe::from_json(MINIMAL).unwrap().into_recipe();
    recipe.body.height = f64::NAN;
    assert_eq!(recipe.validate().unwrap_err().code, ErrorCode::HumanRange);
}

#[test]
fn untrusted_recipes_are_bounded_and_paths_cannot_be_asset_ids() {
    let limits = RecipeLimits {
        bytes: 10,
        ..RecipeLimits::default()
    };
    assert_eq!(
        HumanRecipe::from_json_with_limits(MINIMAL, &limits)
            .unwrap_err()
            .code,
        ErrorCode::HumanResourceLimit
    );
    let limits = RecipeLimits {
        depth: 2,
        ..RecipeLimits::default()
    };
    let deep = format!(
        "{},\"metadata\":{{\"a\":{{\"b\":{{}}}}}}}}",
        MINIMAL.trim().trim_end_matches('}')
    );
    assert_eq!(
        HumanRecipe::from_json_with_limits(&deep, &limits)
            .unwrap_err()
            .code,
        ErrorCode::HumanResourceLimit
    );
    for id in [
        "../models/hm08",
        "human.core/../hm08",
        "/tmp/model",
        "https://example/model",
        "human.core/models\\hm08",
    ] {
        assert!(AssetId::new(id).is_err());
    }
    let error = altered(|v| v["metadata"] = json!({"data": "a".repeat(16_384)})).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanResourceLimit);
}

#[test]
fn face_inputs_are_checked_by_name_kind_and_range() {
    use human_core::face::{FaceKind, InputKind};
    let face = |value: Value| altered(|v| v["face"] = value);
    // Each input at both ends of its range, and a colour in each letter case.
    for kind in FaceKind::ALL {
        for (name, input) in kind.inputs() {
            let values = match input {
                InputKind::Color => vec![json!("#2f6fd0"), json!("#2F6FD0")],
                InputKind::Number { min, max } => vec![json!(min), json!(max)],
            };
            for value in values {
                face(json!({kind.name(): {"inputs": {*name: value}}})).unwrap();
            }
            if let InputKind::Number { min, max } = input {
                for outside in [min - 0.01, max + 0.01, 0.0] {
                    let error =
                        face(json!({kind.name(): {"inputs": {*name: outside}}})).unwrap_err();
                    assert_eq!(error.code, ErrorCode::HumanRange);
                    assert_eq!(
                        error.pointer,
                        format!("/face/{}/inputs/{name}", kind.name())
                    );
                }
            }
        }
    }
    // An input of another part is not an input of this part.
    let error = face(json!({"eyes": {"inputs": {"tint": "#102030"}}})).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanUnknownControl);
    assert_eq!(error.pointer, "/face/eyes/inputs/tint");
    assert!(error.message.contains("iris, pupil"), "{}", error.message);
    let error = face(json!({"lashes": {"inputs": {"a/b": 1.0}}})).unwrap_err();
    assert_eq!(error.pointer, "/face/lashes/inputs/a~1b");
    for (value, pointer) in [
        // A colour has six hexadecimal digits. Alpha and names are not accepted.
        (
            json!({"eyes": {"inputs": {"iris": "#2f6fd0ff"}}}),
            "/face/eyes/inputs/iris",
        ),
        (
            json!({"eyes": {"inputs": {"iris": "2f6fd0"}}}),
            "/face/eyes/inputs/iris",
        ),
        (
            json!({"eyes": {"inputs": {"iris": "#2f6fdg"}}}),
            "/face/eyes/inputs/iris",
        ),
        (
            json!({"eyebrows": {"inputs": {"tint": "brown"}}}),
            "/face/eyebrows/inputs/tint",
        ),
        // A number is not a colour, and a colour is not a number.
        (
            json!({"eyes": {"inputs": {"iris": 0.5}}}),
            "/face/eyes/inputs/iris",
        ),
        (
            json!({"eyes": {"inputs": {"pupil": "#000000"}}}),
            "/face/eyes/inputs/pupil",
        ),
    ] {
        let error = face(value.clone()).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanRange, "{value}");
        assert_eq!(error.pointer, pointer, "{value}");
    }
    // No package can have the name that the identifiers of the face parts use.
    let error = altered(|v| v["packages"][0]["id"] = json!("human.face")).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanInvalidId);
    assert_eq!(error.pointer, "/packages/0/id");
    // A disabled part keeps its inputs, and they are still checked.
    face(json!({"eyes": {"enabled": false, "inputs": {"pupil": 0.4}}})).unwrap();
    assert!(face(json!({"eyes": {"enabled": false, "inputs": {"pupil": 4.0}}})).is_err());
    // The inline path has the same checks.
    let mut inline = HumanRecipe::from_json(MINIMAL).unwrap().into_recipe();
    inline.face.eyebrows.inputs.insert(
        "arch".into(),
        human_core::recipe::FaceInput::Number(f64::NAN),
    );
    assert_eq!(inline.validate().unwrap_err().code, ErrorCode::HumanRange);
}

#[test]
fn skin_inputs_and_layers_are_checked_by_name_and_kind() {
    use human_core::{face::InputKind, skin};
    let with = |value: Value| altered(|v| v["skin"] = value);
    let values = |input: &InputKind| match input {
        InputKind::Color => vec![json!("#c58c6a"), json!("#C58C6A")],
        InputKind::Number { min, max } => vec![json!(min), json!(max)],
    };
    // A value of the other kind for an input.
    let wrong = |input: &InputKind| match input {
        InputKind::Color => json!(0.5),
        InputKind::Number { .. } => json!("#102030"),
    };
    // Each input of the skin and of each layer, at both ends of its range.
    for (name, input) in skin::INPUTS {
        for value in values(input) {
            with(json!({"inputs": {*name: value}})).unwrap();
        }
        let error = with(json!({"inputs": {*name: wrong(input)}})).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanRange);
        assert_eq!(error.pointer, format!("/skin/inputs/{name}"));
    }
    for layer in &skin::LAYERS[1..] {
        assert!(skin::layer(layer.name).is_some());
        for (name, input) in layer.inputs {
            for value in values(input) {
                with(json!({"layers": {layer.name: {"inputs": {*name: value}}}})).unwrap();
            }
            let pointer = format!("/skin/layers/{}/inputs/{name}", layer.name);
            let error = with(json!({"layers": {layer.name: {"inputs": {*name: wrong(input)}}}}))
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::HumanRange);
            assert_eq!(error.pointer, pointer);
            if let InputKind::Number { min, max } = input {
                for outside in [min - 0.01, max + 0.01] {
                    let error = with(json!({"layers": {layer.name: {"inputs": {*name: outside}}}}))
                        .unwrap_err();
                    assert_eq!(error.code, ErrorCode::HumanRange);
                    assert_eq!(error.pointer, pointer);
                }
            }
        }
        // A layer that is off keeps its seed and its inputs, and they are still checked.
        with(json!({"layers": {layer.name: {"enabled": false, "seed": 4}}})).unwrap();
        let error =
            with(json!({"layers": {layer.name: {"enabled": false, "inputs": {"none": 1}}}}))
                .unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanUnknownControl);
        assert_eq!(
            error.pointer,
            format!("/skin/layers/{}/inputs/none", layer.name)
        );
        assert!(error.message.contains(layer.name), "{}", error.message);
    }
    // The base is not a layer that a recipe can name: its inputs are the inputs of the skin.
    for name in ["base", "tattoo", "a/b"] {
        let error = with(json!({"layers": {name: {}}})).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanUnknownControl, "{name}");
        assert_eq!(
            error.pointer,
            format!("/skin/layers/{}", name.replace('/', "~1"))
        );
    }
    let error = with(json!({"inputs": {"freckles": 1.0}})).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanUnknownControl);
    assert_eq!(error.pointer, "/skin/inputs/freckles");
    assert!(error.message.contains("tone, lips"), "{}", error.message);
    for bad in [
        json!({"seed": -1}),
        json!({"seed": 4294967296u64}),
        json!({"enabled": false}),
        json!({"inputs": {"tone": "#c58c6aff"}}),
        json!({"inputs": {"tone": "tan"}}),
        json!({"layers": []}),
    ] {
        assert!(with(bad.clone()).is_err(), "{bad}");
    }
    // No package can have the name that the identifier of the painted skin uses.
    let error = altered(|v| v["packages"][0]["id"] = json!(skin::PACKAGE)).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanInvalidId);
    assert_eq!(error.pointer, "/packages/0/id");
    assert_eq!(skin::material().as_str(), "human.skin/materials/body");

    // The skin changes images only: the geometry digest does not follow it.
    let base = HumanRecipe::from_json(MINIMAL).unwrap();
    let painted = with(json!({"seed": 9, "inputs": {"tone": "#8a5a3c"}})).unwrap();
    assert_eq!(
        base.geometry_digest().unwrap(),
        painted.geometry_digest().unwrap()
    );
    assert_ne!(
        base.canonical_json().unwrap(),
        painted.canonical_json().unwrap()
    );
    // The seed of the skin is its own, or the seed of the face.
    assert_eq!(skin::seed(&base.recipe().skin, 7), 7);
    assert_eq!(skin::seed(&painted.recipe().skin, 7), 9);
}

#[test]
fn canonical_hash_uses_shape_and_preserves_meaningful_array_order() {
    let base = HumanRecipe::from_json(MINIMAL).unwrap();
    let mut recipe = base.recipe().clone();
    recipe.id = "another label".into();
    recipe
        .metadata
        .insert("description".into(), json!("anything"));
    recipe.surface.roughness = Some(0.9);
    let changed = recipe.validate().unwrap();
    assert_eq!(
        base.geometry_digest().unwrap(),
        changed.geometry_digest().unwrap()
    );
    let changed = altered(|v| v["body"] = json!({"height": 0.9})).unwrap();
    assert_ne!(
        base.geometry_digest().unwrap(),
        changed.geometry_digest().unwrap()
    );
    // Part seeds keep both hair meshes fixed when the face seed changes.
    let painted = altered(|v| {
        v["face"] =
            json!({"seed": 9, "eyebrows": {"seed": 0}, "lashes": {"seed": 0}, "eyes": {"seed": 4, "inputs": {"iris": "#2f6fd0", "pupil": 0.4}}})
    })
    .unwrap();
    assert_eq!(
        base.geometry_digest().unwrap(),
        painted.geometry_digest().unwrap()
    );
    assert_ne!(
        base.canonical_json().unwrap(),
        painted.canonical_json().unwrap()
    );
    let without = altered(|v| v["face"] = json!({"lashes": {"enabled": false}})).unwrap();
    assert_ne!(
        base.geometry_digest().unwrap(),
        without.geometry_digest().unwrap()
    );
    for bad in [
        json!({"seed": -1}),
        json!({"seed": 4294967296u64}),
        json!({"eyes": {"inputs": {"iris": true}}}),
        json!({"eyes": {"colour": "#102030"}}),
        json!({"hair": {}}),
    ] {
        assert!(altered(|v| v["face"] = bad.clone()).is_err(), "{bad}");
    }

    let zero = altered(|v| v["modifiers"] = json!({"head/a": 0.0})).unwrap();
    let minus_zero = altered(|v| v["modifiers"] = json!({"head/a": -0.0})).unwrap();
    assert_eq!(
        zero.canonical_json().unwrap(),
        minus_zero.canonical_json().unwrap()
    );
    let reversed = r#"{"model":"human.core/models/hm08","packages":[{"revision":"hm08-v1","id":"human.core"}],"format":"bevy-human"}"#;
    assert_eq!(
        base.canonical_json().unwrap(),
        HumanRecipe::from_json(reversed)
            .unwrap()
            .canonical_json()
            .unwrap()
    );
    let defaults = base.recipe();
    assert_eq!(defaults.profile, "human-default");
    assert_eq!(defaults.body.phenotype.african, 1.0 / 3.0);
    assert_eq!(defaults.geometry.origin, Origin::Feet);

    let mut layered = base.recipe().clone();
    layered.attachments = vec![
        Attachment {
            slot: AttachmentSlot::Clothes,
            asset: AssetId::new("human.core/clothes/outer").unwrap(),
            material: None,
            enabled: true,
        },
        Attachment {
            slot: AttachmentSlot::Clothes,
            asset: AssetId::new("human.core/clothes/inner").unwrap(),
            material: None,
            enabled: true,
        },
    ];
    let first = layered.clone().validate().unwrap();
    layered.attachments.reverse();
    assert_ne!(
        first.geometry_digest().unwrap(),
        layered.validate().unwrap().geometry_digest().unwrap()
    );
}

#[test]
fn brow_and_lash_geometry_follow_only_the_active_seed_and_shape() {
    let digest = |face: Value| {
        altered(|v| v["face"] = face)
            .unwrap()
            .geometry_digest()
            .unwrap()
    };
    let seed = digest(json!({"seed": 42}));
    assert_ne!(seed, digest(json!({})));
    assert_eq!(
        seed,
        digest(json!({"eyebrows": {"seed": 42}, "lashes": {"seed": 42}}))
    );
    assert_eq!(
        seed,
        digest(
            json!({"seed": 42, "eyebrows": {"inputs": {"tint": "#c89845"}}, "lashes": {"inputs": {"tint": "#432010"}}})
        )
    );
    for inputs in [json!({"arch": 1.5}), json!({"thickness": 0.5})] {
        assert_ne!(
            seed,
            digest(json!({"seed": 42, "eyebrows": {"inputs": inputs}}))
        );
    }
    for inputs in [json!({"length": 1.2}), json!({"fullness": 0.5})] {
        assert_ne!(
            seed,
            digest(json!({"seed": 42, "lashes": {"inputs": inputs}}))
        );
    }
    for (name, inputs) in [
        ("lashes", json!({"length": 1.2,"fullness": 1.5})),
        ("eyebrows", json!({"thickness": 1.5,"arch": 1.5})),
    ] {
        assert_ne!(seed, digest(json!({"seed": 42, (name): {"seed": 1}})));
        let off = digest(json!({"seed": 42, (name): {"enabled": false}}));
        assert_ne!(seed, off);
        assert_eq!(
            off,
            digest(json!({"seed": 42, (name): {
                "enabled": false, "seed": 12, "inputs": inputs
            }}))
        );
    }
}

#[test]
fn catalog_validation_checks_pins_controls_dependencies_and_capabilities() {
    let base = HumanRecipe::from_json(MINIMAL).unwrap();
    let capabilities = Capabilities::contracts_only();
    let mut data = catalog();
    base.validate_catalog(&data, &capabilities).unwrap();
    data.packages.values_mut().next().unwrap().revision = "changed".into();
    assert_eq!(
        base.validate_catalog(&data, &capabilities)
            .unwrap_err()
            .code,
        ErrorCode::HumanPackageRevision
    );
    let unknown = altered(|v| v["modifiers"] = json!({"head/missing": 0.2})).unwrap();
    let error = unknown
        .validate_catalog(&catalog(), &capabilities)
        .unwrap_err();
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanUnknownControl, "/modifiers/head~1missing")
    );
    let outside =
        altered(|v| v["modifiers"] = json!({"head/head-scale-horiz-decr|incr": -1.2})).unwrap();
    assert_eq!(
        outside
            .validate_catalog(&catalog(), &capabilities)
            .unwrap_err()
            .code,
        ErrorCode::HumanRange
    );
    let future_feature = HumanRecipe::from_json(UAL).unwrap();
    assert_eq!(
        future_feature
            .check_capabilities(&capabilities)
            .unwrap_err()
            .code,
        ErrorCode::HumanUnsupportedFeature
    );

    let mut dependencies = catalog();
    dependencies
        .packages
        .values_mut()
        .next()
        .unwrap()
        .dependencies
        .insert(
            PackageId::new("missing.core").unwrap(),
            "exact-revision".into(),
        );
    assert_eq!(
        base.validate_catalog(&dependencies, &capabilities)
            .unwrap_err()
            .code,
        ErrorCode::HumanPackageRevision
    );
}

#[test]
fn resolved_keys_include_content_identity_and_effective_detail_defaults() {
    use human_core::{build::ResolvedHuman, geometry::BaseModel};
    use std::sync::Arc;
    let checked = HumanRecipe::from_json(MINIMAL).unwrap();
    let catalog = catalog();
    let model = Arc::new(BaseModel {
        id: checked.recipe().model.clone(),
        digest: ContentDigest::of(b"model"),
        logical_positions: vec![Vec3::ZERO],
        uvs: vec![],
        polygons: vec![],
        groups: BTreeMap::new(),
        visible_body_vertices: vec![0],
    });
    let capabilities = Capabilities {
        modifiers: true,
        ..Capabilities::contracts_only()
    };
    let implicit = ResolvedHuman::new(
        checked.clone(),
        Arc::new(catalog.clone()),
        model.clone(),
        &capabilities,
    )
    .unwrap();
    let explicit =
        altered(|v| v["modifiers"] = json!({"head/head-scale-horiz-decr|incr": 0.0})).unwrap();
    let explicit = ResolvedHuman::new(
        explicit,
        Arc::new(catalog.clone()),
        model.clone(),
        &capabilities,
    )
    .unwrap();
    assert_eq!(implicit.build_key, explicit.build_key);
    let mut changed = catalog;
    changed.packages.values_mut().next().unwrap().digest =
        ContentDigest::of(b"different package content");
    let changed = ResolvedHuman::new(checked, Arc::new(changed), model, &capabilities).unwrap();
    assert_ne!(implicit.build_key, changed.build_key);
}

#[test]
fn physics_is_optional_bounded_and_excluded_from_rest_geometry() {
    let base = HumanRecipe::from_json(UAL).unwrap();
    assert_eq!(base.recipe().physics, Physics::default());
    let mut recipe = base.clone().into_recipe();
    recipe.physics.breasts.enabled = true;
    recipe.physics.breasts.damping = 2.;
    recipe.physics.breasts.stiffness = 0.5;
    let active = recipe.validate().unwrap();
    assert_eq!(
        base.geometry_digest().unwrap(),
        active.geometry_digest().unwrap()
    );
    assert_ne!(
        base.canonical_json().unwrap(),
        active.canonical_json().unwrap()
    );
    for name in ["damping", "stiffness"] {
        for value in [0.49, 2.01] {
            let error = altered(|v| v["physics"]["breasts"][name] = json!(value)).unwrap_err();
            assert_eq!(error.pointer, format!("/physics/breasts/{name}"));
        }
    }
    assert!(altered(|v| v["physics"]["cloth"]["enabled"] = json!(true)).is_err());
    assert!(altered(|v| v["physics"]["breasts"]["mass"] = json!(2)).is_err());
}

#[test]
fn hair_requires_a_rig_and_active_asset_and_preserves_geometry() {
    let source = include_str!("../../../assets/humans/hair-long.human.json");
    let simulated = HumanRecipe::from_json(source).unwrap();
    let mut recipe = simulated.clone().into_recipe();
    recipe.physics.hair = Default::default();
    let skinned = recipe.clone().validate().unwrap();
    assert_eq!(
        simulated.geometry_digest().unwrap(),
        skinned.geometry_digest().unwrap()
    );
    assert_ne!(
        simulated.canonical_json().unwrap(),
        skinned.canonical_json().unwrap()
    );
    recipe.physics.hair.enabled = true;
    for value in [0.5, 2.] {
        recipe.physics.hair.stiffness = value;
        recipe.physics.hair.damping = value;
        recipe.clone().validate().unwrap();
    }
    for value in [0.499, 2.01, f64::INFINITY, f64::NAN] {
        let mut a = recipe.clone();
        a.physics.hair.damping = value;
        assert_eq!(a.validate().unwrap_err().pointer, "/physics/hair/damping");
        let mut b = recipe.clone();
        b.physics.hair.stiffness = value;
        assert_eq!(b.validate().unwrap_err().pointer, "/physics/hair/stiffness");
    }
    recipe.physics.cloth.enabled = false;
    recipe.physics.breasts.enabled = false;
    let mut no_rig = recipe.clone();
    no_rig.rig = None;
    no_rig.pose = Default::default();
    assert_eq!(no_rig.validate().unwrap_err().pointer, "/physics");
    recipe
        .attachments
        .iter_mut()
        .find(|a| a.slot == AttachmentSlot::Hair)
        .unwrap()
        .enabled = false;
    assert_eq!(
        recipe.validate().unwrap_err().pointer,
        "/physics/hair/enabled"
    );
    let mut value: Value = serde_json::from_str(source).unwrap();
    value["physics"]["hair"]["mass"] = json!(0.1);
    assert!(HumanRecipe::from_json(&value.to_string()).is_err());
}

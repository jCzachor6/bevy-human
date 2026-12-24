use human_core::{catalog::*, hair::Style, recipe::*, *};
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
                for outside in [min - 0.01, max + 0.01] {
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
    assert!(error.message.contains("iris, inner"), "{}", error.message);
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

/// The examples of the guide in docs/makeup.md.
#[test]
fn the_evening_looks_are_valid_recipes_of_adults() {
    for (skin, text) in [
        (
            "light",
            include_str!("../../../assets/humans/makeup-evening-light.human.json"),
        ),
        (
            "medium",
            include_str!("../../../assets/humans/makeup-evening-medium.human.json"),
        ),
        (
            "dark",
            include_str!("../../../assets/humans/makeup-evening-dark.human.json"),
        ),
    ] {
        let recipe = HumanRecipe::from_json(text).expect(skin);
        let recipe = recipe.recipe();
        assert_eq!(recipe.id, format!("makeup-evening-{skin}"));
        assert!(recipe.body.age >= 0.5 && !recipe.attachments.is_empty());
        let makeup = recipe.makeup.as_ref().expect("makeup");
        assert_eq!(
            human_core::makeup::parts(makeup).count(),
            human_core::makeup::LAYERS.len()
        );
    }
}

/// A recipe names each part of the makeup in `makeup`. It changes the images and not the shape.
#[test]
fn makeup_is_worn_by_part_and_checked_as_the_skin_is() {
    use human_core::{face::InputKind, makeup, recipe::FaceInput, skin};
    let with = |value: Value| altered(|v| v["makeup"] = value);
    let bare = HumanRecipe::from_json(MINIMAL).unwrap();
    assert_eq!(skin::resolved(bare.recipe()), bare.recipe().skin);
    assert!(!bare.canonical_json().unwrap().contains("makeup"));
    for layer in makeup::LAYERS {
        let part = layer.name.strip_prefix("makeup/").unwrap();
        let worn = with(json!({"seed": 6, part: {}})).unwrap();
        assert_eq!(
            bare.geometry_digest().unwrap(),
            worn.geometry_digest().unwrap()
        );
        assert!(!worn.recipe().same_build_inputs(bare.recipe()));
        let layers = skin::resolved(worn.recipe()).layers;
        assert_eq!((layers.len(), layers[layer.name].seed), (1, Some(6)));
        assert!(layer.paints(layers.get(layer.name)));
        // A part that is off, and one with a seed of its own.
        let off = with(json!({part: {"enabled": false, "seed": 2}})).unwrap();
        let layers = skin::resolved(off.recipe()).layers;
        assert_eq!(layers[layer.name].seed, Some(2));
        assert!(!layer.paints(layers.get(layer.name)));
        for (name, input) in layer.inputs {
            let (good, bad) = match input {
                InputKind::Color => (json!("#5A2030"), json!(0.5)),
                InputKind::Number { max, .. } => (json!(max), json!(max + 0.01)),
            };
            let good = with(json!({part: {"inputs": {*name: good}}})).unwrap();
            let layers = skin::resolved(good.recipe()).layers;
            assert!(matches!(
                (&layers[layer.name].inputs[*name], input),
                (FaceInput::Color(_), InputKind::Color)
                    | (FaceInput::Number(_), InputKind::Number { .. })
            ));
            let error = with(json!({part: {"inputs": {*name: bad}}})).unwrap_err();
            assert_eq!(error.code, ErrorCode::HumanRange);
            assert_eq!(error.pointer, format!("/makeup/{part}/inputs/{name}"));
        }
        let error = with(json!({part: {"inputs": {"none": 1}}})).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanUnknownControl);
        assert_eq!(error.pointer, format!("/makeup/{part}/inputs/none"));
        // The layer belongs to the makeup, so the skin does not know it.
        let error = altered(|v| v["skin"] = json!({"layers": {layer.name: {}}})).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanUnknownControl);
    }
    assert!(with(json!({"moustache": {}})).is_err());
    // The colour of a lipstick goes as far as the red of the lips, or as far as the recipe says.
    let ends = |own: Value| {
        let lips = altered(|v| {
            v["skin"] = json!({"inputs": {"lip_fullness": 0.8}});
            v["makeup"] = json!({"lipstick": {"inputs": own}});
        });
        let layers = skin::resolved(lips.unwrap().recipe()).layers;
        layers["makeup/lipstick"].inputs["fullness"].clone()
    };
    assert_eq!(ends(json!({})), FaceInput::Number(0.8));
    assert_eq!(ends(json!({"fullness": 0.3})), FaceInput::Number(0.3));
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
    // Part seeds keep the hairs and the teeth fixed when the face seed changes.
    let painted = altered(|v| {
        v["face"] =
            json!({"seed": 9, "eyebrows": {"seed": 0}, "lashes": {"seed": 0}, "teeth": {"seed": 0}, "eyes": {"seed": 4, "inputs": {"iris": "#2f6fd0", "pupil": 0.4}}})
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
            inputs: Default::default(),
        },
        Attachment {
            slot: AttachmentSlot::Clothes,
            asset: AssetId::new("human.core/clothes/inner").unwrap(),
            material: None,
            enabled: true,
            inputs: Default::default(),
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
fn the_geometry_of_a_face_follows_only_the_active_seeds_and_shapes() {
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
        digest(
            json!({"eyebrows": {"seed": 42}, "lashes": {"seed": 42}, "teeth": {"seed": 42, "inputs": {"tint": "#e0d8c8"}}})
        )
    );
    assert_eq!(
        seed,
        digest(
            json!({"seed": 42, "eyebrows": {"inputs": {"tint": "#c89845", "gray": 0.4}}, "lashes": {"inputs": {"tint": "#432010"}}})
        )
    );
    for inputs in [
        json!({"arch": 1.5}),
        json!({"thickness": 0.5}),
        json!({"height": -1}),
        json!({"fullness": 1.5}),
    ] {
        assert_ne!(
            seed,
            digest(json!({"seed": 42, "eyebrows": {"inputs": inputs}}))
        );
    }
    for inputs in [
        json!({"length": 1.2}),
        json!({"fullness": 0.5}),
        json!({"lower": 0}),
    ] {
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

/// Brows and lashes follow the hair and the body until the recipe sets them.
#[test]
fn the_face_takes_its_colours_from_the_hair_and_its_brows_from_the_body() {
    use human_core::{
        face::{parse_color, resolved},
        recipe::FaceInput,
    };
    let face = |edit: fn(&mut Value)| resolved(altered(edit).unwrap().recipe());
    let light = |input: &FaceInput| match input {
        FaceInput::Color(text) => parse_color(text)
            .unwrap()
            .map(u32::from)
            .iter()
            .sum::<u32>(),
        FaceInput::Number(_) => panic!("a tint is a colour"),
    };
    let number = |input: &FaceInput| match input {
        FaceInput::Number(value) => *value,
        FaceInput::Color(_) => panic!("a shape is a number"),
    };
    let dark = face(|v| v["hair"] = json!({"style": "loose_waves", "tint": "#1c1410"}));
    let blond = face(|v| v["hair"] = json!({"style": "loose_waves", "tint": "#c8a36e"}));
    let gray =
        face(|v| v["hair"] = json!({"style": "textured_crop", "tint": "#1c1410", "gray": 1}));
    let hair = 0xc8 + 0xa3 + 0x6e;
    // Dark hair has brows of its own colour, light hair has darker ones, and the lashes are
    // darker again.
    assert_eq!(
        dark.eyebrows.inputs["tint"],
        FaceInput::Color("#1c1410".into())
    );
    let brow = light(&blond.eyebrows.inputs["tint"]);
    assert!(brow < hair && light(&blond.lashes.inputs["tint"]) < brow);
    assert_eq!(number(&dark.eyebrows.inputs["gray"]), 0.0);
    assert!(number(&gray.eyebrows.inputs["gray"]) > 0.5);
    let [woman, man] = [
        face(|v| v["body"]["gender"] = json!(0)),
        face(|v| v["body"]["gender"] = json!(1)),
    ];
    let of = |face: &human_core::recipe::Face, name: &str| number(&face.eyebrows.inputs[name]);
    assert!(of(&woman, "thickness") < of(&man, "thickness"));
    assert!(of(&woman, "height") > of(&man, "height"));
    // Men have bushy brows, women groomed ones, and a recipe can ask for the other kind. The hairs of
    // an old man are longer.
    assert_eq!([&woman, &man].map(|face| of(face, "bushy")), [0.0, 1.0]);
    let wild = face(|v| {
        v["body"]["gender"] = json!(0);
        v["face"] = json!({"eyebrows": {"inputs": {"bushy": 1}}});
    });
    assert_eq!(of(&wild, "thickness"), of(&man, "thickness"));
    let old = face(|v| {
        v["body"]["gender"] = json!(1);
        v["body"]["age"] = json!(0.8);
    });
    assert!(of(&old, "length") > 1.2 * of(&man, "length"));
    assert!(number(&woman.lashes.inputs["lower"]) > number(&man.lashes.inputs["lower"]));
    // What the recipe sets stays, and nothing changes the recipe itself. It measures the shape of
    // the brows by the usual ones of the body.
    let own = altered(|v| {
        v["hair"] = json!({"style": "loose_waves", "tint": "#c8a36e"});
        v["face"] = json!({"eyebrows": {"inputs": {"tint": "#203040", "arch": 1.2}}});
    })
    .unwrap();
    let set = resolved(own.recipe());
    assert_eq!(
        set.eyebrows.inputs["tint"],
        FaceInput::Color("#203040".into())
    );
    let usual = altered(|v| v["face"] = json!({"eyebrows": {"inputs": {"arch": 1}}})).unwrap();
    let ratio = of(&set, "arch") / of(&resolved(usual.recipe()), "arch");
    assert!((ratio - 1.2).abs() < 1e-9, "{ratio}");
    assert_eq!(own.recipe().face.eyebrows.inputs.len(), 2);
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
fn physics_is_optional_and_excluded_from_rest_geometry() {
    let base = HumanRecipe::from_json(UAL).unwrap();
    assert_eq!(base.recipe().physics, Physics::default());
    let mut recipe = base.clone().into_recipe();
    recipe.physics.cloth.enabled = true;
    recipe.physics.jelly.strength = 0.5;
    let active = recipe.validate().unwrap();
    assert_eq!(
        base.geometry_digest().unwrap(),
        active.geometry_digest().unwrap()
    );
    assert_ne!(
        base.canonical_json().unwrap(),
        active.canonical_json().unwrap()
    );
    // Moving cloth needs a rig.
    assert!(altered(|v| v["physics"]["cloth"]["enabled"] = json!(true)).is_err());
    for strength in [-0.1, 2.1] {
        let error = altered(|v| v["physics"]["jelly"]["strength"] = json!(strength)).unwrap_err();
        assert_eq!(error.pointer, "/physics/jelly/strength");
    }
    let error = altered(|v| v["physics"]["breasts"] = json!({"enabled": false})).unwrap_err();
    assert_eq!(error.pointer, "/physics/breasts");
}

#[test]
fn old_hair_inputs_are_rejected() {
    let dressed = include_str!("../../../assets/humans/dressed-walk.human.json");
    let rejected = |change: &dyn Fn(&mut Value)| {
        let mut value: Value = serde_json::from_str(dressed).unwrap();
        change(&mut value);
        HumanRecipe::from_json(&value.to_string()).unwrap_err()
    };
    HumanRecipe::from_json(dressed).unwrap();
    // The hair slot is gone, also for a disabled attachment.
    for enabled in [true, false] {
        let error = rejected(&|v| {
            v["attachments"].as_array_mut().unwrap().push(json!({
                "slot": "hair",
                "asset": "human.wardrobe/hair/short",
                "enabled": enabled
            }))
        });
        assert_eq!(error.code, ErrorCode::HumanStructure, "{error:?}");
        assert_eq!(error.pointer, "/attachments/5/slot");
    }
    // The hair physics are gone, also when disabled or empty.
    for hair in [
        json!({}),
        json!({"enabled": false}),
        json!({"enabled": true, "stiffness": 1.0, "damping": 1.0}),
    ] {
        let error = rejected(&|v| v["physics"]["hair"] = hair.clone());
        assert_eq!(error.code, ErrorCode::HumanUnknownField, "{error:?}");
        assert_eq!(error.pointer, "/physics/hair");
    }
    // The package of the old hair is reserved for the hair that the recipe makes.
    let error = rejected(&|v| {
        v["packages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "human.hair", "revision": "hm08-v1"}))
    });
    assert_eq!(error.code, ErrorCode::HumanInvalidId, "{error:?}");
    assert_eq!(error.pointer, "/packages/4/id");
    // The new object has no spelling of an old selection.
    let error = rejected(&|v| v["hair"] = json!({"asset": "human.wardrobe/hair/short"}));
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanUnknownField, "/hair/asset")
    );
}

const LOOSE: Style = Style::Hair(HairStyle::LooseWaves);

fn hair(value: Value) -> HumanResult<ValidatedRecipe> {
    altered(|v| v["hair"] = value)
}

fn beard(value: Value) -> HumanResult<ValidatedRecipe> {
    altered(|v| v["beard"] = value)
}

#[test]
fn a_beard_has_the_fields_of_the_hair_and_its_own_place() {
    let shaven = HumanRecipe::from_json(MINIMAL).unwrap();
    assert_eq!((shaven.beard(), &shaven.recipe().beard), (None, &None));
    assert!(!shaven.canonical_json().unwrap().contains("beard"));
    for style in BeardStyle::ALL {
        let checked = beard(json!({"style": style.name()})).unwrap();
        let spec = checked.beard().unwrap();
        assert_eq!(spec.style, Style::Beard(style));
        assert_eq!(spec.curl, style.default_curl() as f32);
        assert_eq!(checked.hair(), None);
        // The shape of the beard is a part of the rest geometry, its colour is not.
        let digest = |value| beard(value).unwrap().geometry_digest().unwrap();
        let plain = checked.geometry_digest().unwrap();
        assert_ne!(plain, shaven.geometry_digest().unwrap());
        assert_eq!(
            plain,
            digest(json!({"style": style.name(), "tint": "#a06030", "gray": 0.5}))
        );
        assert_ne!(plain, digest(json!({"style": style.name(), "length": 0.8})));
        let text = checked.canonical_json().unwrap();
        let again = HumanRecipe::from_json(&text).unwrap();
        assert_eq!(again.canonical_json().unwrap(), text);
        assert!(!checked.recipe().same_build_inputs(shaven.recipe()));
    }
    // It takes the colour of the hair, a little warmer, its gray, and the coils of coiled hair.
    let both = altered(|v| {
        v["hair"] = json!({"style": "tight_coils", "tint": "#201810", "gray": 0.2});
        v["beard"] = json!({"style": "goatee"});
    });
    let spec = both.unwrap().beard().unwrap();
    let own = (spec.tint, spec.gray, spec.curl);
    assert_eq!(own, ([0x2e, 0x20, 0x14], 0.2, 0.8));
    for (value, code, pointer) in [
        (
            json!({"style": "loose_waves"}),
            ErrorCode::HumanStructure,
            "/beard/style",
        ),
        (
            json!({"style": "goatee", "color": 1}),
            ErrorCode::HumanUnknownField,
            "/beard/color",
        ),
        (
            json!({"style": "goatee", "gray": 1.1}),
            ErrorCode::HumanRange,
            "/beard/gray",
        ),
        (
            json!({"style": "goatee", "tint": "brown"}),
            ErrorCode::HumanRange,
            "/beard/tint",
        ),
        (
            json!({"style": "long_beard", "motion": true}),
            ErrorCode::HumanRigRequired,
            "/beard/motion",
        ),
    ] {
        let error = beard(value).unwrap_err();
        assert_eq!((error.code, error.pointer.as_str()), (code, pointer));
    }
    let error = beard(json!({"style": "goatee"})).unwrap();
    let error = error
        .check_capabilities(&Capabilities::rigged_generation())
        .unwrap_err();
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanUnsupportedFeature, "/beard")
    );
}

fn hair_error(value: Value) -> (ErrorCode, String) {
    let error = hair(value).unwrap_err();
    (error.code, error.pointer)
}

#[test]
fn absent_hair_is_a_bare_scalp_and_keeps_the_encoding() {
    let bare = HumanRecipe::from_json(MINIMAL).unwrap();
    assert_eq!(bare.recipe().hair, None);
    assert_eq!(bare.hair(), None);
    let canonical = bare.canonical_json().unwrap();
    assert!(!canonical.contains("hair"), "{canonical}");
    let null = hair(Value::Null).unwrap();
    assert_eq!(null.canonical_json().unwrap(), canonical);
    assert_eq!(
        null.geometry_digest().unwrap(),
        bare.geometry_digest().unwrap()
    );
    assert!(null.recipe().same_build_inputs(bare.recipe()));
    bare.check_capabilities(&Capabilities::rigged_generation())
        .unwrap();
}

#[test]
fn valid_hair_takes_its_defaults_from_the_style_and_the_face() {
    let checked = altered(|v| {
        v["face"] = json!({"seed": 77});
        v["hair"] = json!({"style": "loose_waves"});
    })
    .unwrap();
    let spec = checked.hair().unwrap();
    assert_eq!(
        (spec.style, spec.seed, spec.length, spec.density, spec.curl),
        (LOOSE, 77, 1.0, 1.0, 0.35)
    );
    let brows = human_core::hair::default_tint(&checked.recipe().face);
    assert_eq!((spec.tint, spec.gray, spec.motion), (brows, 0.0, false));
    for (style, curl) in HairStyle::ALL
        .into_iter()
        .zip([0.35, 0.20, 0.25, 0.30, 0.85])
    {
        assert_eq!(style.default_curl(), curl);
        let spec = hair(json!({"style": style.name()}))
            .unwrap()
            .hair()
            .unwrap();
        assert_eq!((spec.style, spec.curl), (Style::Hair(style), curl as f32));
    }
    // The fragment of the contract works without a rig.
    let example = hair(json!({
        "style": "loose_waves",
        "seed": 1289981416,
        "length": 1.0,
        "density": 1.0,
        "curl": 0.35,
        "tint": "#54382b",
        "gray": 0.05,
        "motion": false
    }))
    .unwrap();
    let spec = example.hair().unwrap();
    assert_eq!(
        (spec.seed, spec.tint, spec.gray),
        (1289981416, [0x54, 0x38, 0x2b], 0.05)
    );
    let canonical = example.canonical_json().unwrap();
    assert_eq!(
        HumanRecipe::from_json(&canonical)
            .unwrap()
            .canonical_json()
            .unwrap(),
        canonical
    );
    // Both ends of each range, an upper case colour, and both ends of the seed.
    for (name, value) in [
        ("length", json!(0.7)),
        ("length", json!(1.3)),
        ("density", json!(0.6)),
        ("density", json!(1.4)),
        ("curl", json!(0.0)),
        ("curl", json!(1.0)),
        ("gray", json!(1.0)),
        ("tint", json!("#54382B")),
        ("seed", json!(0)),
        ("seed", json!(4294967295u32)),
    ] {
        hair(json!({"style": "tight_coils", (name): value})).unwrap();
    }
    // Motion with a rig.
    let mut moving: Value = serde_json::from_str(UAL).unwrap();
    moving["hair"] = json!({"style": "tied_tail", "motion": true});
    let moving = HumanRecipe::from_json(&moving.to_string()).unwrap();
    assert!(moving.hair().unwrap().motion);
}

#[test]
fn invalid_hair_is_rejected_at_its_field() {
    use ErrorCode::*;
    let at = |code, pointer: &str| (code, pointer.to_owned());
    assert_eq!(hair_error(json!({})), at(HumanStructure, "/hair"));
    assert_eq!(
        hair_error(json!("loose_waves")),
        at(HumanStructure, "/hair")
    );
    for style in ["afro", "short", "Loose_Waves", ""] {
        assert_eq!(
            hair_error(json!({"style": style})),
            at(HumanStructure, "/hair/style")
        );
    }
    for field in ["color", "asset", "material", "enabled", "stiffness"] {
        assert_eq!(
            hair_error(json!({"style": "loose_waves", (field): 1})),
            at(HumanUnknownField, &format!("/hair/{field}"))
        );
    }
    for (name, values) in [
        ("length", [0.69, 1.31]),
        ("density", [0.59, 1.41]),
        ("curl", [-0.01, 1.01]),
        ("gray", [-0.01, 1.01]),
    ] {
        for value in values {
            assert_eq!(
                hair_error(json!({"style": "woven_braid", (name): value})),
                at(HumanRange, &format!("/hair/{name}"))
            );
        }
    }
    for tint in ["#54382", "54382b", "#54382bff", "#gg382b", "brown"] {
        assert_eq!(
            hair_error(json!({"style": "woven_braid", "tint": tint})),
            at(HumanRange, "/hair/tint")
        );
    }
    assert_eq!(
        hair_error(json!({"style": "woven_braid", "tint": 5})),
        at(HumanStructure, "/hair/tint")
    );
    for seed in [json!(4294967296u64), json!(-1), json!(0.5)] {
        assert_eq!(
            hair_error(json!({"style": "woven_braid", "seed": seed})),
            at(HumanStructure, "/hair/seed")
        );
    }
    assert_eq!(
        hair_error(json!({"style": "woven_braid", "motion": true})),
        at(HumanRigRequired, "/hair/motion")
    );
    // A number that is not finite never reaches the encoder.
    let base = hair(json!({"style": "textured_crop"}))
        .unwrap()
        .into_recipe();
    for (name, change) in [
        (
            "length",
            (|h: &mut Hair| h.length = f64::NAN) as fn(&mut Hair),
        ),
        ("density", |h| h.density = f64::INFINITY),
        ("curl", |h| h.curl = Some(f64::NAN)),
        ("gray", |h| h.gray = f64::NEG_INFINITY),
    ] {
        let mut recipe = base.clone();
        change(recipe.hair.as_mut().unwrap());
        let error = recipe.validate().unwrap_err();
        assert_eq!(
            (error.code, error.pointer),
            at(HumanRange, &format!("/hair/{name}"))
        );
    }
}

#[test]
fn hair_geometry_follows_only_the_resolved_shape() {
    // The brows, the lashes and the teeth have their own seeds, so the seed of the face reaches only
    // the hair.
    let digest = |face_seed: u32, value: Value| {
        altered(|v| {
            v["face"] = json!({"seed": face_seed, "eyebrows": {"seed": 1}, "lashes": {"seed": 2}, "teeth": {"seed": 3}});
            v["hair"] = value;
        })
        .unwrap()
        .geometry_digest()
        .unwrap()
    };
    let base = digest(7, json!({"style": "loose_waves"}));
    assert_ne!(base, digest(7, Value::Null));
    assert_eq!(digest(7, Value::Null), digest(8, Value::Null));
    // Defaults and their explicit values have one shape.
    assert_eq!(
        base,
        digest(
            7,
            json!({"style": "loose_waves", "seed": 7, "length": 1.0, "density": 1.0, "curl": 0.35})
        )
    );
    // The seed of the face is the seed of the hair only while the hair has none.
    assert_ne!(base, digest(8, json!({"style": "loose_waves"})));
    assert_eq!(
        digest(7, json!({"style": "loose_waves", "seed": 5})),
        digest(8, json!({"style": "loose_waves", "seed": 5}))
    );
    for (name, value) in [
        ("style", json!("tight_coils")),
        ("seed", json!(9)),
        ("length", json!(1.2)),
        ("density", json!(0.8)),
        ("curl", json!(0.5)),
    ] {
        let mut changed = json!({"style": "loose_waves"});
        changed[name] = value;
        assert_ne!(base, digest(7, changed), "{name}");
    }
    // Colour does not change the shape, but it is an input of the build.
    let plain = hair(json!({"style": "loose_waves"})).unwrap();
    let coloured = hair(json!({"style": "loose_waves", "tint": "#54382b", "gray": 0.4})).unwrap();
    assert_eq!(
        plain.geometry_digest().unwrap(),
        coloured.geometry_digest().unwrap()
    );
    assert!(!plain.recipe().same_build_inputs(coloured.recipe()));
    // So does motion.
    let rigged = |motion: bool| {
        let mut value: Value = serde_json::from_str(UAL).unwrap();
        value["hair"] = json!({"style": "loose_waves", "motion": motion});
        HumanRecipe::from_json(&value.to_string()).unwrap()
    };
    let (still, moving) = (rigged(false), rigged(true));
    assert_eq!(
        still.geometry_digest().unwrap(),
        moving.geometry_digest().unwrap()
    );
    assert!(!still.recipe().same_build_inputs(moving.recipe()));
}

#[test]
fn hair_needs_a_hair_generator_and_the_scalp_of_hm08() {
    use human_core::{build::ResolvedHuman, geometry::BaseModel};
    use std::sync::Arc;
    let styled = hair(json!({"style": "loose_waves"})).unwrap();
    let error = styled
        .check_capabilities(&Capabilities::rigged_generation())
        .unwrap_err();
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanUnsupportedFeature, "/hair")
    );
    let generator = ContentDigest::of(b"hair generator");
    let capabilities = Capabilities {
        hair_generator: Some(generator),
        ..Capabilities::contracts_only()
    };
    styled.check_capabilities(&capabilities).unwrap();
    // A model with another body has no scalp for the hair.
    let model = Arc::new(BaseModel {
        id: styled.recipe().model.clone(),
        digest: ContentDigest::of(b"model"),
        logical_positions: vec![Vec3::ZERO],
        uvs: vec![],
        polygons: vec![],
        groups: BTreeMap::new(),
        visible_body_vertices: vec![0],
    });
    let resolve = |recipe: &ValidatedRecipe, capabilities: &Capabilities| {
        ResolvedHuman::new(
            recipe.clone(),
            Arc::new(catalog()),
            model.clone(),
            capabilities,
        )
    };
    let error = resolve(&styled, &capabilities).unwrap_err();
    assert_eq!(
        (error.code, error.pointer.as_str()),
        (ErrorCode::HumanIncompatibleAsset, "/hair")
    );
    assert!(error.message.contains("scalp"), "{}", error.message);
    assert_eq!(
        human_core::hair::check_scalp(&model).unwrap_err().pointer,
        "/hair"
    );
    // A bare scalp ignores the generator.
    let bare = HumanRecipe::from_json(MINIMAL).unwrap();
    let with = resolve(&bare, &capabilities).unwrap();
    let without = resolve(&bare, &Capabilities::contracts_only()).unwrap();
    assert_eq!(with.hair_generator, None);
    assert_eq!(with.build_key, without.build_key);
    assert!(with.product_keys().unwrap().hair.is_empty());
}

#[test]
fn a_fragment_changes_its_values_and_keeps_the_rest_of_the_recipe() {
    let guard = HumanRecipe::from_json(include_str!("../../../assets/humans/dressed.human.json"))
        .unwrap()
        .into_recipe();
    let fragment = r#"{"body": {"gender": 1, "weight": 0.9}, "modifiers": {"a/b": 0.5}}"#;
    let heavy = guard.with_fragment(fragment).unwrap().into_recipe();
    assert_eq!((heavy.body.gender, heavy.body.weight), (1.0, 0.9));
    assert_eq!(heavy.body.height, guard.body.height);
    assert_eq!(heavy.modifiers["a/b"], 0.5);
    assert_eq!(heavy.attachments, guard.attachments);
    // `null` takes a value away again.
    let light = heavy
        .with_fragment(r#"{"body": {"weight": null}, "modifiers": {"a/b": null}}"#)
        .unwrap()
        .into_recipe();
    assert_eq!(light.body.weight, 0.5);
    assert_eq!(light.modifiers, guard.modifiers);
    // A fragment is checked like a recipe, with the place of the error.
    for (fragment, code, pointer) in [
        (
            r#"{"body": {"weight": 2}}"#,
            ErrorCode::HumanRange,
            "/body/weight",
        ),
        (
            r#"{"body": {"size": 1}}"#,
            ErrorCode::HumanUnknownField,
            "/body/size",
        ),
        (r#"{"body": "#, ErrorCode::HumanSyntax, ""),
    ] {
        let error = guard.with_fragment(fragment).unwrap_err();
        assert_eq!((error.code, error.pointer.as_str()), (code, pointer));
    }
    // The ready bodies are fragments.
    let bodies = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/humans/bodies");
    let mut count = 0;
    for file in std::fs::read_dir(bodies).unwrap() {
        let path = file.unwrap().path();
        let body = guard
            .with_fragment(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(body.recipe().body.age >= 0.5, "{}", path.display());
        count += 1;
    }
    assert_eq!(count, 8);
}

#[test]
fn the_cast_is_adult_dressed_and_keeps_the_head_of_the_model() {
    let cast = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/humans/cast");
    let mut names = BTreeSet::new();
    for file in std::fs::read_dir(cast).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let recipe = HumanRecipe::from_json(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .into_recipe();
        let name = path.file_name().unwrap().to_str().unwrap();
        assert_eq!(name, format!("{}.human.json", recipe.id));
        assert!(recipe.body.age >= 0.5, "{name}");
        assert!(recipe.attachments.iter().any(|part| part.enabled), "{name}");
        assert!(recipe.rig.is_some(), "{name}");
        assert!(recipe.physics.cloth.enabled, "{name}");
        // The face has only the modifiers of MakeHuman. Those of the figure may shape the body.
        let figure = ["sculpt/belly", "sculpt/stoop", "sculpt/trapezius"];
        for modifier in recipe.modifiers.keys() {
            let own = modifier.starts_with("sculpt/") && !figure.contains(&modifier.as_str());
            assert!(!own, "{name}: {modifier}");
        }
        names.insert(recipe.id);
    }
    assert_eq!(names.len(), 12);
}

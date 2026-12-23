//! The modifiers that the generator sculpts itself, on the real body.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    data::{ImportedModel, ImportedTargets},
    package::merge_catalogs,
};
use human_core::{
    Capabilities, ErrorCode, HumanError, HumanRecipe, Vec3,
    build::{GeneratedHuman, ResolvedHuman, generate},
    profile::hm08::sculpt::{CONTROLS, spec},
};
use serde_json::{Map, Value, json};
use std::sync::Arc;

struct Studio {
    package: ValidatedPackage,
    model: ImportedModel,
    targets: ImportedTargets,
}

impl Studio {
    fn open() -> Self {
        let root = std::path::PathBuf::from(
            std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
        );
        let package = ValidatedPackage::open(
            &root.join("human.core/hm08-v1/manifest.human.pack.json"),
            &PackageLimits::default(),
        )
        .unwrap();
        let id = "human.core/models/hm08".parse().unwrap();
        Self {
            model: package.load_model(&id).unwrap(),
            targets: package.load_targets(&id).unwrap(),
            package,
        }
    }

    fn resolve(&self, body: &Value, modifiers: Value) -> Result<ResolvedHuman, HumanError> {
        let mut recipe: Value =
            serde_json::from_str(include_str!("../../../assets/humans/default.human.json"))
                .unwrap();
        recipe["body"] = body.clone();
        recipe["modifiers"] = modifiers;
        ResolvedHuman::with_body(
            HumanRecipe::from_json(&recipe.to_string())?,
            Arc::new(merge_catalogs(std::slice::from_ref(&self.package)).unwrap()),
            Arc::new(self.model.base.clone()),
            body_assets(&self.model, &self.targets).unwrap(),
            &Capabilities::body_generation(),
        )
    }

    fn build(&self, body: &Value, modifiers: Value) -> GeneratedHuman {
        generate(&self.resolve(body, modifiers).unwrap()).unwrap()
    }
}

/// One value for each modifier, from its index.
fn all(value: impl Fn(usize) -> f64) -> Value {
    let values = CONTROLS.iter().enumerate();
    Value::Object(Map::from_iter(
        values.map(|(i, c)| (c.id.to_owned(), json!(value(i)))),
    ))
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn a_sculpted_modifier_behaves_like_a_packaged_one() {
    let studio = Studio::open();
    let body = json!({});
    let plain = studio.build(&body, json!({}));
    // The defaults are part of the head, so naming them changes nothing.
    let defaults = studio.build(&body, all(|i| spec(&CONTROLS[i]).range.default));
    assert_eq!(plain.logical_positions, defaults.logical_positions);
    for control in CONTROLS {
        for value in [-1., 1.] {
            let one = studio.build(&body, json!({control.id: value}));
            assert_ne!(
                plain.logical_positions, one.logical_positions,
                "{}",
                control.id
            );
        }
    }
    for (modifiers, code, pointer) in [
        (
            json!({"sculpt/chin": 1.01}),
            ErrorCode::HumanRange,
            "/modifiers/sculpt~1chin",
        ),
        (
            json!({"sculpt/horns": 0.5}),
            ErrorCode::HumanUnknownControl,
            "/modifiers/sculpt~1horns",
        ),
    ] {
        let error = studio.resolve(&body, modifiers).err().unwrap();
        assert_eq!((error.code, error.pointer.as_str()), (code, pointer));
    }
}

/// Sculpted together, the modifiers fold no part of the skin over another. The upper lids are
/// apart: a hood hangs over the crease.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn sculpted_heads_have_no_folded_polygon_in_any_mix() {
    let studio = Studio::open();
    let base = &studio.model.base;
    let eyes = human_core::face::eye_anchors(base, &base.logical_positions).unwrap();
    let polygons: Vec<Vec<usize>> = base
        .polygons
        .iter()
        .filter(|p| p.group == "body")
        .map(|p| p.corners.iter().map(|c| c.logical_vertex as usize))
        .map(Vec::from_iter)
        .filter(|p| {
            let points = p.iter().map(|i| base.logical_positions[*i]);
            points
                .into_iter()
                .all(|q| eyes.iter().all(|eye| eye.distance(q) > 0.024))
        })
        .collect();
    // Twice the area of a polygon, along its normal.
    let area = |points: &[Vec3], polygon: &[usize]| {
        (1..polygon.len() - 1)
            .map(|i| {
                let [a, b, c] = [0, i, i + 1].map(|k| points[polygon[k]]);
                (b - a).cross(c - a)
            })
            .sum::<Vec3>()
    };
    let mixes: [fn(usize) -> f64; 6] = [
        |_| 1.,
        |_| -1.,
        |i| [1., -1.][i % 2],
        |i| [-1., 1.][i % 2],
        |i| [1., 1., -1., -1.][i % 4],
        |i| [-1., 1., 1.][i % 3],
    ];
    for (gender, age, [african, asian, caucasian]) in [
        (0., 0.52, [0., 0., 1.]),
        (1., 0.55, [1., 0., 0.]),
        (0., 0.52, [0., 1., 0.]),
        (1., 0.95, [0., 0., 1.]),
    ] {
        let body = json!({"gender": gender, "age": age,
            "phenotype": {"african": african, "asian": asian, "caucasian": caucasian}});
        let plain = studio.build(&body, all(|_| 0.)).logical_positions;
        for (mix, value) in mixes.iter().enumerate() {
            let points = studio.build(&body, all(value)).logical_positions;
            for polygon in &polygons {
                let [before, after] = [&plain, &points].map(|p| area(p, polygon));
                let turn = before.normalize().dot(after.normalize());
                assert!(turn > 0.35, "{body}, mix {mix}: {}", plain[polygon[0]]);
            }
        }
    }
}

//! The face of the real body: the head of the model as it is, and the modifiers that the generator
//! sculpts itself.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    data::{ImportedModel, ImportedTargets},
    package::merge_catalogs,
};
use human_core::{
    Capabilities, ErrorCode, HumanError, HumanRecipe, Vec2, Vec3,
    build::{GeneratedHuman, ResolvedHuman, generate},
    deform::deform_recipe,
    face::{FaceKind, IRIS_UV_RADIUS, eye_anchors},
    profile::hm08::sculpt::CONTROLS,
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

    /// The body and the face of a recipe, without its rig, hair and clothes.
    fn resolve(&self, parts: &Value) -> Result<ResolvedHuman, HumanError> {
        let mut recipe: Value =
            serde_json::from_str(include_str!("../../../assets/humans/default.human.json"))
                .unwrap();
        for part in ["body", "modifiers", "face"] {
            if let Some(value) = parts.get(part) {
                recipe[part] = value.clone();
            }
        }
        ResolvedHuman::with_body(
            HumanRecipe::from_json(&recipe.to_string())?,
            Arc::new(merge_catalogs(std::slice::from_ref(&self.package)).unwrap()),
            Arc::new(self.model.base.clone()),
            body_assets(&self.model, &self.targets).unwrap(),
            &Capabilities::body_generation(),
        )
    }

    fn build(&self, body: &Value, modifiers: Value) -> GeneratedHuman {
        let parts = json!({"body": body, "modifiers": modifiers});
        generate(&self.resolve(&parts).unwrap()).unwrap()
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
    let zero = studio.build(&body, all(|_| 0.));
    assert_eq!(plain.logical_positions, zero.logical_positions);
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
        let error = studio.resolve(&json!({"modifiers": modifiers}));
        let error = error.err().unwrap();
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
                // The East Asian shape presses two polygons at each corner of the mouth into less than
                // 0.05 mm². Nobody can see which way such a speck looks.
                if before.length() < 1e-7 {
                    continue;
                }
                let turn = before.normalize().dot(after.normalize());
                assert!(turn > 0.35, "{body}, mix {mix}: {}", plain[polygon[0]]);
            }
        }
    }
}

/// The visible edge of the lids of the right eye, from the outer corner over the upper lid to the
/// inner corner, and back over the lower lid.
const LIDS: [usize; 28] = [
    6781, 6758, 6759, 6760, 6761, 6762, 6757, 6756, 6763, 6775, 6773, 6768, 6767, 6769, 6764, 6765,
    6766, 6782, 6771, 6772, 6774, 6776, 6777, 6778, 6770, 6783, 6779, 6780,
];

/// The length of the opening of the right eye, and its height at the pupil.
fn opening(points: &[Vec3], pupil: f32) -> [f32; 2] {
    let lids = LIDS.map(|i| points[i]);
    let height = |columns: std::ops::Range<usize>| {
        let mut pairs = columns.map(|i| [lids[i], lids[(i + 1) % 28]]);
        let [a, b] = pairs.find(|[a, b]| (a.x < pupil) != (b.x < pupil)).unwrap();
        a.lerp(b, (pupil - a.x) / (b.x - a.x)).y
    };
    let length = lids[0].truncate().distance(lids[14].truncate());
    [length, height(0..14) - height(14..28)]
}

/// No default of ours moves the face. The head of a body without modifiers is the one that the
/// macro targets of the model draw, except for the lids and the lips: they touch the eye and each
/// other, and nearly keep their line.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn a_neutral_head_is_the_one_that_the_model_draws() {
    let studio = Studio::open();
    let base = &studio.model.base;
    let rest = &base.logical_positions;
    let [left, right] = eye_anchors(base, rest).unwrap();
    let place = |i: usize| (rest[i] - 0.5 * (left + right)) * 1000.;
    let head: std::collections::BTreeSet<usize> = base
        .polygons
        .iter()
        .filter(|p| p.group == "body")
        .flat_map(|p| p.corners.iter().map(|c| c.logical_vertex as usize))
        .filter(|i| place(*i).y > -112.)
        .collect();
    let of_eye = |i: usize| rest[i].distance(left).min(rest[i].distance(right)) < 0.021;
    let of_lips = |i: usize| {
        let p = place(i);
        p.x.abs() < 32. && (-84. ..-50.).contains(&p.y) && p.z > -10.
    };
    let crown = *head
        .iter()
        .max_by(|a, b| rest[**a].y.total_cmp(&rest[**b].y))
        .unwrap();
    for (gender, age) in [(0., 0.3), (0., 0.52), (1., 0.55), (0., 0.95), (1., 0.95)] {
        for [african, asian, caucasian] in [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]] {
            let body = json!({"gender": gender, "age": age,
                "phenotype": {"african": african, "asian": asian, "caucasian": caucasian}});
            let resolved = studio.resolve(&json!({"body": body})).unwrap();
            // The macro targets alone, without one detail control.
            let recipe = resolved.recipe.recipe();
            let mut entry = resolved.catalog.models[&recipe.model].clone();
            entry.controls.clear();
            let mut assets = body_assets(&studio.model, &studio.targets).unwrap();
            assets.program.details.clear();
            let visible = &base.visible_body_vertices;
            let key = resolved.build_key;
            let raw = deform_recipe(recipe, &entry, rest, visible, &assets, key).unwrap();
            let human = generate(&resolved).unwrap();
            let [raw, now] = [raw, human.clone()].map(|h| h.logical_positions);
            // The body below the head has a length of its own.
            let shift = now[crown] - raw[crown];
            let raw: Vec<Vec3> = raw.iter().map(|p| *p + shift).collect();
            let moved = |i: &usize| 1000. * now[*i].distance(raw[*i]);
            for i in head.iter().filter(|i| !of_eye(**i) && !of_lips(**i)) {
                assert!(moved(i) < 0.1, "{body}: {} mm at {}", moved(i), place(*i));
            }
            let lips: Vec<f32> = head.iter().filter(|i| of_lips(**i)).map(moved).collect();
            let mean = lips.iter().sum::<f32>() / lips.len() as f32;
            let most = lips.iter().copied().fold(0., f32::max);
            assert!(mean < 0.4 && most < 2., "{body}: lips {mean} and {most} mm");
            let eye = eye_anchors(base, &now).unwrap()[1];
            let pupil = eye.x;
            let [before, after] = [&raw, &now].map(|p| opening(p, pupil).map(|v| v * 1000.));
            assert!(
                (before[1] - after[1]).abs() < 1.,
                "{body}: {before:?} {after:?}"
            );
            // Some raw corners lie inside of the ball. The eye ends where the skin comes out of it.
            let ball = now[LIDS[0]].distance(eye);
            if raw[LIDS[0]].distance(eye) > 0.97 * ball {
                assert!(
                    (before[0] - after[0]).abs() < 1.,
                    "{body}: {before:?} {after:?}"
                );
            }
            if (0.5..0.6).contains(&age) && caucasian == 1. {
                let mut parts = human.attachments.iter();
                let eyes = parts.find(|part| part.asset == FaceKind::Eyes.asset());
                let eyes = &eyes.unwrap().geometry;
                let iris = (0..eyes.positions.len() / 2)
                    .filter(|i| eyes.uvs[*i].distance(Vec2::splat(0.5)) < IRIS_UV_RADIUS + 1e-4)
                    .map(|i| 2000. * (eyes.positions[i].x - pupil))
                    .fold(0., f32::max);
                assert!(
                    (11.5..12.1).contains(&iris),
                    "{body}: the iris has {iris} mm"
                );
            }
        }
    }
}

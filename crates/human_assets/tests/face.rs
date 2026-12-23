//! The face of the real body: the modifiers that the generator sculpts itself, and the
//! proportions of the eyes.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    data::{ImportedModel, ImportedTargets},
    package::merge_catalogs,
};
use human_core::{
    Capabilities, ErrorCode, HumanError, HumanRecipe, Vec2, Vec3,
    build::{GeneratedHuman, ResolvedHuman, generate},
    face::{FaceKind, IRIS_UV_RADIUS, eye_anchors},
    profile::hm08::sculpt::{CONTROLS, spec},
};
use serde_json::{Map, Value, json};
use std::sync::Arc;

mod cast;
use cast::CAST;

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

/// The widest places of the head above the left and the right ear.
const ABOVE_EARS: [usize; 2] = [7568, 863];

/// What the front view of a face shows, in millimeters.
#[derive(Debug)]
struct Measures {
    iris: f32,
    pupils: f32,
    /// Between the inner corners of both eyes.
    gap: f32,
    /// The length of the opening of an eye, and its height at the pupil.
    opening: [f32; 2],
    /// The widest skin between the eyes and the mouth, in front of the ears.
    cheekbones: f32,
    /// The breadth of the head above the ears.
    head: f32,
}

impl Measures {
    fn of(studio: &Studio, human: &GeneratedHuman) -> Self {
        let base = &studio.model.base;
        let points: Vec<Vec3> = human.logical_positions.iter().map(|p| *p * 1000.).collect();
        let [left, right] = eye_anchors(base, &points).unwrap();
        let mut parts = human.attachments.iter();
        let eyes = parts.find(|part| part.asset == FaceKind::Eyes.asset());
        let eyes = &eyes.unwrap().geometry;
        let iris = |sign: f32| {
            (0..eyes.positions.len() / 2)
                .filter(|i| {
                    let from_axis = eyes.uvs[*i].distance(Vec2::splat(0.5));
                    from_axis < IRIS_UV_RADIUS + 1e-4
                })
                .map(|i| sign * eyes.positions[i].x * 1000.)
                .fold(f32::MIN, f32::max)
        };
        let lids = LIDS.map(|i| points[i]);
        let corners = [lids[0], lids[14]];
        let lid = |columns: std::ops::Range<usize>| {
            let mut pairs = columns.map(|i| [lids[i], lids[(i + 1) % 28]]);
            let [a, b] = pairs
                .find(|[a, b]| (a.x < right.x) != (b.x < right.x))
                .unwrap();
            a.lerp(b, (right.x - a.x) / (b.x - a.x)).y
        };
        let skin = base
            .visible_body_vertices
            .iter()
            .map(|i| points[*i as usize]);
        let cheekbones = skin
            .filter(|p| (5. ..40.).contains(&(right.y - p.y)) && p.z > right.z - 45.)
            .map(|p| p.x.abs());
        Self {
            iris: iris(1.) + iris(-1.),
            pupils: left.x - right.x,
            gap: 2. * corners[1].x.abs(),
            opening: [
                corners[0].truncate().distance(corners[1].truncate()),
                lid(0..14) - lid(14..28),
            ],
            cheekbones: 2. * cheekbones.fold(0., f32::max),
            head: points[ABOVE_EARS[0]].x - points[ABOVE_EARS[1]].x,
        }
    }
}

/// Large eyes that stand close together make a cartoon of a face. In life the iris has 11.7 mm,
/// the pupils of women stand 62 mm and those of men 64 mm apart, and the opening of an eye is
/// 28 to 30 mm long and 10 mm high in the front view. A large head has the same eyes.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn the_eyes_have_human_proportions_on_every_head() {
    let studio = Studio::open();
    let measure = |recipe: &Value| {
        let human = generate(&studio.resolve(recipe).unwrap()).unwrap();
        Measures::of(&studio, &human)
    };
    for (name, text) in CAST {
        let mut recipe: Value = serde_json::from_str(text).unwrap();
        let usual = measure(&recipe);
        for axis in ["horiz", "vert", "depth"] {
            recipe["modifiers"][format!("head/head-scale-{axis}-decr|incr")] = json!(0.5);
        }
        let large = measure(&recipe);
        eprintln!("{name}: {usual:.1?}\n      {large:.1?}");
        for m in [&usual, &large] {
            assert!((m.iris - 11.7).abs() < 0.3, "{name}: {m:?}");
            assert!((61.5..66.).contains(&m.pupils), "{name}: {m:?}");
            assert!((33. ..38.).contains(&m.gap), "{name}: {m:?}");
            assert!((28. ..31.).contains(&m.opening[0]), "{name}: {m:?}");
            assert!((7.5..10.2).contains(&m.opening[1]), "{name}: {m:?}");
        }
        assert!(usual.pupils / usual.cheekbones >= 0.47, "{name}: {usual:?}");
        assert!(large.head > 1.08 * usual.head, "{name}: {large:?}");
        assert!((large.pupils - usual.pupils).abs() < 0.5);
        let [a, b] = [&usual, &large].map(|m| m.cheekbones / m.head);
        assert!(
            (0.82..0.95).contains(&a) && (a - b).abs() < 0.02,
            "{name}: {a} {b}"
        );
    }
}

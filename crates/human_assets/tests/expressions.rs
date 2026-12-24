//! What the faces of the real packages show, measured on eight people of different ages and ancestries:
//! a smile bares the teeth and lifts the cheeks, a surprise opens the eyes and the mouth, and in no face
//! a tooth comes through a lip.
use human_assets::{
    PackageLimits, body_assets,
    generate::{capabilities, pose_data, rig_assets},
    package::{merge_catalogs, packages_for_recipe},
};
use human_core::{
    HumanRecipe, Mat4, Vec3,
    animation::PoseExpression,
    build::{GeneratedHuman, ResolvedHuman, generate},
    face::FaceKind,
    geometry::BaseModel,
    rig::skin_position,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

mod cast;
use cast::CAST;

type Values = BTreeMap<String, f32>;

/// The vertices of a ring of a crown. The first ring is the root.
const AROUND: usize = 16;

struct Person {
    name: &'static str,
    human: GeneratedHuman,
    model: Arc<BaseModel>,
    expressions: BTreeMap<String, PoseExpression>,
}

/// A face that a person wears.
struct Worn<'a> {
    person: &'a Person,
    matrices: Vec<Mat4>,
}

impl Person {
    fn new((name, text): (&'static str, &str)) -> Self {
        let root = PathBuf::from(
            std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
        );
        let mut recipe: Value =
            serde_json::from_str(include_str!("../../../assets/humans/rigged.human.json")).unwrap();
        let person: Value = serde_json::from_str(text).unwrap();
        for part in ["body", "modifiers", "face"] {
            recipe[part] = person.get(part).cloned().unwrap_or_else(|| json!({}));
        }
        recipe["pose"] = json!({"face_units": {"JawDrop": 0.1}});
        let recipe = HumanRecipe::from_json(&recipe.to_string()).unwrap();
        let packages = packages_for_recipe(&root, &recipe, &PackageLimits::default()).unwrap();
        let expressions = packages
            .iter()
            .flat_map(|package| {
                let ids = package.catalog.expressions.keys();
                ids.map(|id| package.load_expression(id).unwrap())
            })
            .map(|own| {
                let name = own.id.as_str().rsplit('/').next().unwrap().to_owned();
                let expression = PoseExpression {
                    id: own.id,
                    name: own.name,
                    description: own.description,
                    units: own.units,
                    half: own.half,
                };
                (name, expression)
            })
            .collect();
        let id = recipe.recipe().model.clone();
        let owner = packages
            .iter()
            .find(|package| package.catalog.models.contains_key(&id))
            .unwrap();
        let imported = owner.load_model(&id).unwrap();
        let targets = owner.load_targets(&id).unwrap();
        let body = body_assets(&imported, &targets).unwrap();
        let rig = rig_assets(&packages, &recipe, &imported.base).unwrap();
        let (pose, _, _) = pose_data(&packages, &recipe, &imported.base).unwrap();
        let catalog = Arc::new(merge_catalogs(&packages).unwrap());
        let model = Arc::new(imported.base);
        let mut resolved =
            ResolvedHuman::with_body(recipe, catalog, model.clone(), body, &capabilities())
                .unwrap();
        resolved.rig = rig.map(Arc::new);
        resolved.pose = pose.map(Arc::new);
        Self {
            name,
            human: generate(&resolved).unwrap(),
            model,
            expressions,
        }
    }

    fn wear(&self, values: &Values) -> Worn<'_> {
        let layer = &self.human.pose.as_ref().unwrap().face;
        for id in values.keys() {
            assert!(layer.units.iter().any(|unit| unit.id == *id), "{id}");
        }
        let rig = self.human.rig.as_ref().unwrap();
        let local = layer.evaluate_with_values(values).unwrap();
        Worn {
            person: self,
            matrices: rig.joint_matrices(&rig.globals(&local)).unwrap(),
        }
    }

    fn show(&self, expression: &str, weight: f32) -> Worn<'_> {
        self.wear(&self.expressions[expression].at(weight))
    }

    /// The vertex of the skin at a joint of the face. For a joint of the lips it is on the line of the mouth.
    fn at(&self, joint: &str) -> usize {
        let rig = self.human.rig.as_ref().unwrap();
        let bone = rig.bones.iter().find(|bone| bone.name == joint);
        bone.unwrap_or_else(|| panic!("{joint}")).landmark_vertices[0] as usize
    }
}

impl Worn<'_> {
    /// A vertex of the skin in millimeters.
    fn skin(&self, vertex: usize) -> Vec3 {
        let human = &self.person.human;
        let weights = &human.rig.as_ref().unwrap().weights[vertex];
        let place = skin_position(human.logical_positions[vertex], weights, &self.matrices);
        1000. * place.unwrap()
    }

    fn joint(&self, name: &str) -> Vec3 {
        self.skin(self.person.at(name))
    }

    /// The crowns of the teeth in millimeters: the right and the left half of the upper arch, then of the
    /// lower one, each from the middle to the back.
    fn crowns(&self) -> Vec<Vec<Vec3>> {
        const CROWN: usize = 10 * AROUND + 1;
        let parts = &self.person.human.attachments;
        let teeth = parts
            .iter()
            .find(|part| part.asset == FaceKind::Teeth.asset())
            .unwrap();
        let points = teeth.geometry.positions.iter().zip(&teeth.skin_weights);
        points
            .take(28 * CROWN)
            .map(|(p, weights)| 1000. * skin_position(*p, weights, &self.matrices).unwrap())
            .collect::<Vec<_>>()
            .chunks(CROWN)
            .map(<[Vec3]>::to_vec)
            .collect()
    }

    /// The height of the open mouth in its middle.
    fn mouth(&self) -> f32 {
        self.joint("lip_upper").y - self.joint("lip_lower").y
    }

    /// The height of the opening of the right eye, at the edge of both lids.
    fn eye(&self) -> f32 {
        self.skin(1056).y - self.skin(1069).y
    }
}

/// Run a check on all people at the same time.
fn everyone(check: impl Fn(&Person) + Sync) {
    std::thread::scope(|scope| {
        for own in CAST {
            let check = &check;
            scope.spawn(move || check(&Person::new(own)));
        }
    });
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn a_wide_smile_shows_the_teeth_and_half_of_it_keeps_the_lips_closed() {
    everyone(|person| {
        let name = person.name;
        let rest = person.wear(&Values::new());
        assert!(rest.mouth() < -0.2, "{name}: {}", rest.mouth());
        let (half, full) = (person.show("smile", 0.5), person.show("smile", 1.0));
        for side in ["l", "r"] {
            let lift = |worn: &Worn, joint: &str| {
                let joint = format!("{joint}_{side}");
                worn.joint(&joint) - rest.joint(&joint)
            };
            // The corners go up, and apart in a wide smile. The cheeks rise.
            assert!((1.5..6.).contains(&lift(&half, "lip_corner").y), "{name}");
            let corner = lift(&full, "lip_corner");
            let out = corner.x * if side == "l" { 1. } else { -1. };
            assert!(corner.y > 4. && out > 4., "{name}: {corner}");
            assert!(lift(&full, "cheek").y > 3., "{name}");
            // The lips of the small smile overlap along their whole line, so no tooth shows between them.
            let [upper, lower] =
                ["upper", "lower"].map(|lip| half.joint(&format!("lip_{lip}_{side}")).y);
            assert!(upper - lower < -0.2, "{name}: {}", upper - lower);
        }
        assert!(half.mouth() < -0.2, "{name}: {}", half.mouth());
        // The lower lids rise with the cheeks, and the eyes stay open.
        assert!(half.eye() < rest.eye() - 0.3 && full.eye() < half.eye());
        assert!(full.eye() > 0.45 * rest.eye(), "{name}: {}", full.eye());
        // The upper front teeth show most of their crowns. Their edges rise to the canines, and the lower
        // lip follows them.
        let crowns = full.crowns();
        let edge = |crown: &[Vec3]| crown.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let shown = full.joint("lip_upper").y - edge(&crowns[0]);
        assert!(shown > 6., "{name}: {shown} mm of the front teeth");
        assert!(edge(&crowns[2]) > edge(&crowns[0]) + 0.5, "{name}");
        let below = edge(&crowns[0]) - full.joint("lip_lower").y;
        assert!((-1.5..2.5).contains(&below), "{name}: {below} mm");
        // The mouth is a crescent: its corners are higher than the middle of the upper lip.
        let bow = full.joint("lip_corner_l").y - full.joint("lip_upper").y;
        assert!(bow > 1.5, "{name}: {bow} mm");
    });
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn a_surprise_opens_the_eyes_and_a_round_mouth_and_anger_narrows_both() {
    everyone(|person| {
        let name = person.name;
        let rest = person.wear(&Values::new());
        let width = |worn: &Worn| worn.joint("lip_corner_l").x - worn.joint("lip_corner_r").x;
        let rise = |worn: &Worn, joint: &str| worn.joint(joint).y - rest.joint(joint).y;

        let surprise = person.show("surprise", 1.0);
        assert!(surprise.eye() > 1.15 * rest.eye(), "{name}");
        for brow in ["brow_inner_l", "brow_l", "brow_outer_l", "brow_r"] {
            assert!(rise(&surprise, brow) > 3., "{name}: {brow}");
        }
        // The mouth gets narrow, so it is a round hole and not a slit.
        assert!(surprise.mouth() > 9., "{name}: {}", surprise.mouth());
        assert!(width(&surprise) < width(&rest) - 3., "{name}");

        // The lower lids get tense, but the upper ones stay up: a face that lowers them looks tired.
        let angry = person.show("angry", 1.0);
        let eye = angry.eye() / rest.eye();
        assert!((0.65..0.97).contains(&eye), "{name}: {eye}");
        let between = |worn: &Worn| worn.joint("brow_inner_l").x - worn.joint("brow_inner_r").x;
        assert!(between(&angry) < between(&rest) - 4., "{name}");
        for brow in ["brow_inner_l", "brow_inner_r"] {
            assert!(rise(&angry, brow) < -3., "{name}: {brow}");
        }
        assert!(angry.mouth() < -0.2, "{name}: {}", angry.mouth());
        let nose = |worn: &Worn| worn.joint("nostril_l").x - worn.joint("nostril_r").x;
        assert!(nose(&angry) > nose(&rest) + 1.5, "{name}");
    });
}

/// The eyes blink in every face, also when it narrows them or opens them wide.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn the_eyes_close_in_every_expression() {
    everyone(|person| {
        for name in person.expressions.keys() {
            let mut values = person.expressions[name].at(1.0);
            // As the plugin does it at the peak of a blink.
            for (unit, shut) in [("RightUpperLidClosed", 0.94), ("RightLowerLidUp", 0.14)] {
                let own = values.entry(unit.into()).or_default();
                *own = own.max(shut);
            }
            let gap = person.wear(&values).eye();
            assert!(gap < 0.35, "{} {name}: {gap} mm", person.name);
        }
    });
}

/// The point of a triangle that is nearest to another point.
fn nearest([a, b, c]: [Vec3; 3], p: Vec3) -> Vec3 {
    let normal = (b - a).cross(c - a);
    let flat = p - normal * (p - a).dot(normal) / normal.length_squared().max(1e-12);
    let edges = [(a, b), (b, c), (c, a)];
    if edges
        .iter()
        .all(|(a, b)| (*b - *a).cross(flat - *a).dot(normal) >= 0.)
    {
        return flat;
    }
    edges
        .map(|(a, b)| {
            let along = b - a;
            a + along * ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0., 1.)
        })
        .into_iter()
        .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
        .unwrap()
}

/// No tooth comes through a lip: not in an expression, and not with any unit at the end of its range.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn no_tooth_comes_through_a_lip_in_any_face() {
    everyone(|person| {
        let rig = person.human.rig.as_ref().unwrap();
        let lips: Vec<bool> = rig
            .bones
            .iter()
            .map(|bone| bone.name.starts_with("lip_"))
            .collect();
        let on_lips = |vertex: usize| {
            let own = rig.weights[vertex].iter();
            own.filter(|i| lips[i.bone as usize])
                .map(|i| i.weight)
                .sum::<f32>()
                > 0.05
        };
        let polygons: Vec<Vec<usize>> = person
            .model
            .polygons
            .iter()
            .filter(|polygon| polygon.group == "body")
            .map(|p| p.corners.iter().map(|c| c.logical_vertex as usize))
            .map(Vec::from_iter)
            .filter(|p| p.iter().any(|vertex| on_lips(*vertex)))
            .collect();
        let mut faces: Vec<(String, Values)> = Vec::new();
        for (name, expression) in &person.expressions {
            for weight in [0.25, 0.5, 0.75, 1.0] {
                faces.push((format!("{name} {weight}"), expression.at(weight)));
            }
        }
        for unit in &person.human.pose.as_ref().unwrap().face.units {
            for (end, channels) in [(-1., &unit.reverse), (1., &unit.positive)] {
                if !channels.is_empty() {
                    let values = Values::from([(unit.id.clone(), end)]);
                    faces.push((format!("{} {end}", unit.id), values));
                }
            }
        }
        for (face, values) in faces {
            let worn = person.wear(&values);
            let triangles: Vec<[Vec3; 3]> = polygons
                .iter()
                .flat_map(|p| (1..p.len() - 1).map(|i| [p[0], p[i], p[i + 1]]))
                .map(|triangle| triangle.map(|vertex| worn.skin(vertex)))
                .collect();
            // The first five teeth of each half lie behind the lips. The roots are in the gum.
            let crowns = worn.crowns();
            let front = crowns.iter().enumerate().filter(|(i, _)| i % 7 < 5);
            for (tooth, crown) in front {
                for p in crown[AROUND..].iter().step_by(3) {
                    // Two triangles are equally near at their common edge. The one that the point
                    // lies over tells its side.
                    let (mut away, mut depth) = (f32::MAX, 0.);
                    for [a, b, c] in &triangles {
                        let way = nearest([*a, *b, *c], *p) - *p;
                        let distance = way.length();
                        let own = way.dot((*b - *a).cross(*c - *a).normalize());
                        if distance < away - 1e-4
                            || distance < away + 1e-4 && own.abs() > f32::abs(depth)
                        {
                            (away, depth) = (distance, own);
                        }
                    }
                    // At the end of its range the jaw brings a tooth to the skin of the cheek.
                    let limit = if face.starts_with("Jaw") { 5.5 } else { 0.4 };
                    assert!(
                        depth < limit || away > 6.,
                        "{}, {face}: tooth {tooth} is {depth} mm in the lip",
                        person.name
                    );
                }
            }
        }
    });
}

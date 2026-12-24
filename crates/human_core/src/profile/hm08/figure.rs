//! Modifiers for the figure that the MakeHuman targets do not have: a belly, a bent back, and the
//! muscle between the neck and the shoulders.
//!
//! Each one is a smooth field on the base model in meters: `x` to the left side of the character,
//! `y` up and `z` forward. [`super::sculpt`] pushes the skin of the face. A field moves every
//! vertex that it meets, so the joints, the eyes and the teeth go along when a back bends.
//!
//! The displacements are evaluated once, when the targets of the model are loaded. From there on a
//! modifier is an ordinary pair of targets.
use crate::{
    Vec2, Vec3,
    catalog::{ControlKind, ControlSpec, NumericRange},
    geometry::{BaseModel, SparseDelta},
};

/// One modifier. Its default is 0.
pub struct Control {
    pub id: &'static str,
    field: Field,
    /// The displacement at the value -1 is this share of the opposite of that at 1.
    less: f32,
}

enum Field {
    Belly,
    Stoop,
    Trapezius,
}

pub const CONTROLS: [Control; 3] = [
    // The front of the trunk between the ribs and the hips: a big belly, or a drawn in one.
    Control {
        id: "sculpt/belly",
        field: Field::Belly,
        less: 0.35,
    },
    // The bend of the upper back: that of an old human, or a very straight one.
    Control {
        id: "sculpt/stoop",
        field: Field::Stoop,
        less: 0.35,
    },
    // The slope from the neck to the shoulders: thick, or flat.
    Control {
        id: "sculpt/trapezius",
        field: Field::Trapezius,
        less: 0.8,
    },
];

/// The names of the targets at -1 and at 1.
pub fn target_names(control: &Control) -> [String; 2] {
    ["less", "more"].map(|end| format!("{}-{end}", control.id))
}

/// The entry of a modifier in the catalog.
pub fn spec() -> ControlSpec {
    ControlSpec {
        kind: ControlKind::Paired,
        range: NumericRange {
            min: -1.,
            max: 1.,
            default: 0.,
        },
    }
}

/// The displacements of each modifier at -1 and at 1, on the vertices of the base model.
pub fn targets(model: &BaseModel) -> Vec<[Vec<SparseDelta>; 2]> {
    let back = Back::new();
    let one = |control: &Control| {
        let moved = |p: Vec3| match control.field {
            Field::Belly => belly(p),
            Field::Stoop => back.stoop(p),
            Field::Trapezius => trapezius(p),
        };
        let end = |share: f32| {
            let deltas = model.logical_positions.iter().map(|p| moved(*p) * share);
            let deltas = deltas.enumerate().filter(|(_, d)| d.length() > 1e-6);
            deltas
                .map(|(vertex, delta)| SparseDelta {
                    vertex: vertex as u32,
                    delta,
                })
                .collect()
        };
        [end(-control.less), end(1.)]
    };
    CONTROLS.iter().map(one).collect()
}

/// The weight at a distance, as a share of the reach. Its first two derivatives are 0 at the end.
fn fade(share: f32) -> f32 {
    let t = 1. - (share * share).min(1.);
    t * t * t
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// 1 on the arms, 0 on the trunk. The arms of the base stand off from it.
fn arm(p: Vec3) -> f32 {
    let edge = 0.145 + 0.25 * (0.50 - p.y).max(0.);
    smooth((p.x.abs() - edge + 0.02) / 0.05) * smooth((p.y - 0.10) / 0.05)
}

/// 1 at the height of the navel, and 0 at the end of the breastbone and at the pubic bone.
fn waist(p: Vec3) -> f32 {
    smooth((p.y + 0.035) / 0.165) * (1. - smooth((p.y - 0.165) / 0.205))
}

/// A dome over the front of the waist. It is fullest at the navel.
pub(super) fn front(p: Vec3) -> f32 {
    let round = (1. - (p.x.abs() / 0.21).powi(2)).max(0.);
    waist(p) * round * round.sqrt() * smooth((p.z + 0.04) / 0.12)
}

/// The dome, and wider flanks. The back stays where it is.
fn belly(p: Vec3) -> Vec3 {
    let front = front(p);
    let flank = waist(p) * smooth((p.x.abs() - 0.02) / 0.13) * smooth((p.z + 0.07) / 0.09);
    Vec3::new(0.026 * p.x.signum() * flank, -0.014 * front, 0.092 * front) * (1. - arm(p))
}

/// The curve of the thick muscle from the side of the neck to the top of the shoulder.
const TRAPEZIUS: [Vec3; 3] = [
    Vec3::new(0.040, 0.612, -0.012),
    Vec3::new(0.082, 0.580, -0.018),
    Vec3::new(0.128, 0.560, -0.014),
];

fn trapezius(p: Vec3) -> Vec3 {
    let left = Vec3::new(p.x.abs(), p.y, p.z);
    let distance = |line: &[Vec3]| {
        let along = line[1] - line[0];
        let share = (left - line[0]).dot(along) / along.length_squared();
        left.distance(line[0] + along * share.clamp(0., 1.))
    };
    let nearest = TRAPEZIUS.windows(2).map(distance).fold(f32::MAX, f32::min);
    Vec3::new(0.002 * p.x.signum(), 0.013, -0.002) * fade(nearest / 0.062)
}

/// The way of a spine that bends from the waist to the shoulders and brings the head level again.
struct Back {
    /// The sine of the bend, and the way down and forward, at each step of the height.
    steps: Vec<Vec3>,
}

impl Back {
    /// The bend starts here, has its most here, keeps it up to here, and is nearly gone here.
    const HEIGHTS: [f32; 4] = [0.20, 0.50, 0.53, 0.68];
    /// The sine of the most of it, 17 degrees.
    const MOST: f32 = 0.292;
    /// What the head keeps of it.
    const HEAD: f32 = 0.08;
    const STEP: f32 = 0.0025;
    /// The spine lies this far behind the middle of the model.
    const SPINE: f32 = 0.010;
    /// The head begins higher at the back of the skull than at the chin, by this slope. The face is
    /// one piece: nothing in it bends.
    const JAW: f32 = 0.30;
    /// An arm goes with the joint of its shoulder: its height and its place to the front.
    const SHOULDER: Vec2 = Vec2::new(0.515, 0.015);

    fn new() -> Self {
        let [start, most, end, head] = Self::HEIGHTS;
        let mut steps = Vec::with_capacity(330);
        let (mut down, mut front, mut before) = (0., 0., 0.0f32);
        let cosine = |sine: f32| (1. - sine * sine).sqrt();
        for step in 0..330 {
            let height = start + step as f32 * Self::STEP;
            let back = 1. - (1. - Self::HEAD) * smooth((height - end) / (head - end));
            let sine = Self::MOST * smooth((height - start) / (most - start)) * back;
            if step > 0 {
                front += (sine + before) * 0.5 * Self::STEP;
                down += ((cosine(sine) + cosine(before)) * 0.5 - 1.) * Self::STEP;
            }
            steps.push(Vec3::new(sine, down, front));
            before = sine;
        }
        Self { steps }
    }

    fn stoop(&self, p: Vec3) -> Vec3 {
        let arm = arm(p);
        // The place on the spine that carries the point, and the way from there to the point.
        let slope = Self::JAW * smooth((p.y - 0.50) / 0.10);
        let height = p.y + slope * (p.z + Self::SPINE);
        let height = height + (Self::SHOULDER.x - height) * arm;
        let away = Vec2::new(p.y - height, p.z + Self::SPINE);
        let away = away.lerp(Vec2::new(0., Self::SHOULDER.y + Self::SPINE), arm);
        let place = (height - Self::HEIGHTS[0]) / Self::STEP;
        if place <= 0. {
            return Vec3::ZERO;
        }
        let last = self.steps.len() - 2;
        let step = (place as usize).min(last);
        let part = (place - step as f32).min(1.);
        let at = self.steps[step].lerp(self.steps[step + 1], part);
        let (sine, less) = (at.x, (1. - at.x * at.x).sqrt() - 1.);
        Vec3::new(
            0.,
            at.y + away.x * less - away.y * sine,
            at.z + away.x * sine + away.y * less,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places on the base model: the top of the head, the chin, an eye, a hand, a knee, the navel, the
    /// middle of the back, and the top of a shoulder.
    const TOP: Vec3 = Vec3::new(0., 0.86, 0.);
    const CHIN: Vec3 = Vec3::new(0., 0.645, 0.155);
    const EYE: Vec3 = Vec3::new(0.032, 0.755, 0.145);
    const HAND: Vec3 = Vec3::new(0.431, 0.245, 0.176);
    const KNEE: Vec3 = Vec3::new(0.158, -0.369, 0.032);
    const NAVEL: Vec3 = Vec3::new(0., 0.17, 0.143);
    const BACK: Vec3 = Vec3::new(0., 0.17, -0.055);
    const SHOULDER: Vec3 = Vec3::new(0.10, 0.572, -0.015);

    #[test]
    fn a_belly_moves_the_front_of_the_trunk_and_nothing_else() {
        assert!(belly(NAVEL).z > 0.08);
        for place in [TOP, CHIN, HAND, KNEE, BACK, SHOULDER] {
            assert!(belly(place).length() < 1e-3, "{place}: {}", belly(place));
        }
    }

    #[test]
    fn a_stoop_carries_the_head_forward_and_keeps_it_level() {
        let back = Back::new();
        let [top, chin, eye] = [TOP, CHIN, EYE].map(|place| back.stoop(place));
        assert!(eye.z > 0.05 && eye.z < 0.10 && eye.y < 0.);
        // The head turns by less than 2 degrees.
        assert!((top - chin).length() < 0.035 * TOP.distance(CHIN));
        // The arm goes with its shoulder as it is.
        let elbow = Vec3::new(0.313, 0.349, 0.013);
        assert!((back.stoop(HAND) - back.stoop(elbow)).length() < 1e-5);
        for place in [NAVEL, BACK, KNEE] {
            assert_eq!(back.stoop(place), Vec3::ZERO);
        }
    }

    #[test]
    fn the_fields_are_smooth_and_the_same_on_both_sides() {
        let back = Back::new();
        let fields: [&dyn Fn(Vec3) -> Vec3; 3] = [&belly, &|p| back.stoop(p), &trapezius];
        for field in fields {
            // Lines through the whole model, in steps of a millimeter.
            for (from, to) in [
                (Vec3::new(0.05, -0.1, 0.1), Vec3::new(0.05, 0.9, 0.1)),
                (Vec3::new(-0.5, 0.45, 0.), Vec3::new(0.5, 0.45, 0.)),
                (Vec3::new(0.1, 0.3, -0.2), Vec3::new(0.1, 0.3, 0.3)),
                (Vec3::new(0.02, 0.62, -0.01), Vec3::new(0.35, 0.33, 0.01)),
            ] {
                let count = (from.distance(to) * 1000.) as usize;
                let place = |i: usize| from.lerp(to, i as f32 / count as f32);
                for i in 0..count {
                    let step = field(place(i)).distance(field(place(i + 1)));
                    assert!(step < 1.2e-3, "{}: {step}", place(i));
                }
            }
            let mirror = Vec3::new(-1., 1., 1.);
            for place in [EYE, HAND, KNEE, SHOULDER, Vec3::new(0.12, 0.2, 0.1)] {
                assert_eq!(field(place * mirror), field(place) * mirror);
            }
        }
    }
}

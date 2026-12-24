//! Rest corrections for the polygon rings of the hm08 lip and eyelid islands.
//! The first row turns inward to the mouth or socket.
//! No fitting depends on the paint seed, the camera or the actor's current pose.
use super::{SIDES, eyelids::fit_lids, layout::lips};
use crate::{
    HumanRecipe, Vec3,
    geometry::{BaseModel, Corner},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RestFace {
    mouth: Vec<Vec<usize>>,
    pub(super) lids: [Vec<Vec<usize>>; 2],
}

impl RestFace {
    pub(crate) fn new(mouth: Vec<Vec<Corner>>, lids: [Vec<Vec<Corner>>; 2]) -> Self {
        let logical = |grid: Vec<Vec<Corner>>| {
            grid.into_iter()
                .map(|row| row.into_iter().map(|v| v.logical_vertex as usize).collect())
                .collect()
        };
        Self {
            mouth: logical(mouth),
            lids: lids.map(logical),
        }
    }

    /// The rings of vertices around the opening of the mouth.
    pub(super) fn mouth(&self) -> &[Vec<usize>] {
        &self.mouth
    }

    pub(crate) fn fit(&self, model: &BaseModel, points: &mut [Vec3], recipe: &HumanRecipe) {
        let control = |name: &str| recipe.modifiers.get(name).copied().unwrap_or_default() as f32;
        // A dropped jaw and independently positioned lips can have a
        // deliberate opening. Do not close it or move the teeth to meet it.
        let open = control("chin/chin-jaw-drop-decr|incr") > 0.
            || control("mouth/mouth-upperlip-middle-down|up") > 0.
            || control("mouth/mouth-upperlip-ext-down|up") > 0.
            || control("mouth/mouth-lowerlip-middle-down|up") < 0.
            || control("mouth/mouth-lowerlip-ext-down|up") < 0.;
        if !open {
            close_mouth(points, &self.mouth);
            fit_mouth_interior(points, model, &self.mouth[1]);
        }
        for (rings, (name, _)) in self.lids.iter().zip(SIDES) {
            if let Some(helper) = model.groups.get(name).filter(|v| !v.is_empty()) {
                fit_lids(points, rings, helper);
            }
        }
    }
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Place the top incisors just below the seam. The fitted helper sometimes
/// ends above the upper lip, leaving only the tongue in view on jaw opening.
/// Both arches move down together, so the bite keeps its height.
fn fit_mouth_interior(points: &mut [Vec3], model: &BaseModel, seam: &[usize]) {
    let mid = 0.5 * (points[seam[0]] + points[seam[lips::HALF]]);
    let width = seam.iter().map(|&i| points[i].x.abs()).fold(0., f32::max);
    if let (Some(upper), Some(lower)) = (
        model.groups.get(super::UPPER_TEETH),
        model.groups.get(super::LOWER_TEETH),
    ) {
        let tip = upper
            .iter()
            .map(|&i| points[i as usize])
            .filter(|p| p.x.abs() < width * 0.25)
            .map(|p| p.y)
            .reduce(f32::min);
        if let Some(tip) = tip {
            let down = (tip - mid.y + 0.105 * width).clamp(0., 0.17 * width);
            // A smile pulls the lips and the cheeks against the teeth. The arches of hm08 are a
            // tenth wider than those of a human and touch the skin at rest, and the lower one does
            // not close behind the upper one.
            for (arch, back) in [(upper, 0.065), (lower, 0.135)] {
                for &i in arch {
                    let p = &mut points[i as usize];
                    p.x = mid.x + (p.x - mid.x) * 0.9;
                    *p -= Vec3::new(0., down, back * width);
                }
            }
        }
    }
    if let Some(tongue) = model.groups.get(super::TONGUE) {
        for &i in tongue {
            let p = &mut points[i as usize];
            let front = smooth(1. - (mid.z - p.z) / (2.6 * width).max(1e-5));
            *p -= Vec3::new(0., 0.18, 0.20) * width * front;
        }
    }
}

/// Evaluate one lip at the same horizontal position as a vertex of the
/// opposite lip. There are more vertices on the upper edge than the lower one.
fn at_x(curve: &[Vec3], x: f32) -> Vec3 {
    for pair in curve.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let span = b.x.abs() - a.x.abs();
        if span > 1e-6 && x <= b.x.abs() {
            return a.lerp(b, ((x - a.x.abs()) / span).clamp(0., 1.));
        }
    }
    curve[curve.len() - 1]
}

/// Close the gap that some shapes leave between the lips. Each lip goes half of the way to the other
/// one, and the red follows less and less. Lips that touch stay as they are.
fn close_mouth(points: &mut [Vec3], rings: &[Vec<usize>]) {
    /// How far the lips overlap, so no light shows between them.
    const OVERLAP: f32 = 0.0008;
    // Read the complete contact line before moving either half. The two
    // midline vertices are shared by the left and right halves.
    let seam = &rings[1];
    let original: [Vec3; lips::AROUND] = std::array::from_fn(|i| points[seam[i]]);
    for mirror in [false, true] {
        let place = |i| {
            if mirror {
                (lips::AROUND - i) % lips::AROUND
            } else {
                i
            }
        };
        let half: [Vec3; lips::HALF + 1] = std::array::from_fn(|i| original[place(i)]);
        let corner = (1..lips::HALF)
            .max_by(|a, b| half[*a].x.abs().total_cmp(&half[*b].x.abs()))
            .unwrap();
        let width = half[corner].x.abs();
        if width < 1e-5 {
            continue;
        }
        let mut lower = half;
        lower[corner..].reverse();
        for (i, p) in half.iter().enumerate() {
            if mirror && (i == 0 || i == lips::HALF) {
                continue;
            }
            let x = p.x.abs();
            let gap = at_x(&half[..=corner], x).y - at_x(&lower[corner..], x).y;
            let side = if i < corner { -1. } else { 1. };
            let way = side * 0.5 * (gap + OVERLAP).max(0.) * smooth((1. - x / width) / 0.02);
            for (k, ring) in rings.iter().enumerate() {
                points[ring[place(i)]].y += way * (1. - smooth((k as f32 - 1.) / 5.));
            }
        }
    }
}

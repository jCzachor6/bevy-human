//! Rest corrections for the polygon rings of the hm08 lip and eyelid islands.
//! The first row turns inward to the mouth or socket.
//! No fitting depends on the paint seed, the camera or the actor's current pose.
use super::{SIDES, eyelids::fit_lids, layout::lips, mimic::Mimic, mouth::Interior};
use crate::{
    HumanRecipe, Vec3,
    geometry::{BaseModel, Corner},
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RestFace {
    mouth: Vec<Vec<usize>>,
    pub(super) lids: [Vec<Vec<usize>>; 2],
    /// The joints of the expressions.
    pub(crate) mimic: Mimic,
    interior: Interior,
}

impl RestFace {
    pub(crate) fn new(
        model: &BaseModel,
        mouth: Vec<Vec<Corner>>,
        lids: [Vec<Vec<Corner>>; 2],
    ) -> Self {
        let logical = |grid: Vec<Vec<Corner>>| {
            grid.into_iter()
                .map(|row| row.into_iter().map(|v| v.logical_vertex as usize).collect())
                .collect()
        };
        let mouth: Vec<Vec<usize>> = logical(mouth);
        Self {
            mimic: Mimic::new(model, &mouth),
            interior: Interior::new(model, &mouth),
            mouth,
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
            self.interior.fit(points, model, &self.mouth[1]);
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

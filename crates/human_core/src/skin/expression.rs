//! The lines that a face gets when it moves. `EXPRESSION` paints them on a window of the canvas
//! of the head, with both halves of the face side by side. Here is where that window lies on the
//! skin image, and how strong the lines are for the controls of a face.

use super::{ISLANDS, PLACEMENTS, Placement, Region, SIZE, on_head, side};
use crate::Vec2;
use std::collections::BTreeMap;

/// The program of the lines. All humans share its image.
pub const EXPRESSION: (&str, &[u8]) = (
    "skin/expression",
    include_bytes!("../../programs/skin/expression.iprop"),
);

/// The left top corner of the window on the canvas of the head, and its edge, in pixels.
const CORNER: Vec2 = Vec2::new(529.0, 200.0);
const EDGE: f32 = 320.0;

/// One island of the skin image that shows a part of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// The box of the island, in texture coordinates.
    pub low: Vec2,
    pub high: Vec2,
    /// The place of a texture coordinate in the window, from (0, 0) at its left top corner to
    /// (1, 1), is `uv * scale + offset`. The right side of the face is on the left.
    pub scale: Vec2,
    pub offset: Vec2,
    /// The island lies on its side: `v` runs along the window and `u` down. Take `uv.yx` then.
    pub turned: bool,
}

/// The place in the window of a point of the skin image, in pixels.
fn place(placement: &Placement, point: Vec2) -> Vec2 {
    let head = on_head(placement, point).unwrap_or(point);
    let canvas = side(Region::Head, placement.left).canvas_point(head);
    let at = (canvas - CORNER) / EDGE;
    if placement.left {
        Vec2::new(1.0 - at.x, at.y)
    } else {
        at
    }
}

/// The islands that show the window: the head, and the eyelids of the right and the left eye.
pub fn windows() -> [Window; 3] {
    let boxed = |([left, top, right, bottom], _): &([f32; 4], Region)| {
        [Vec2::new(*left, *top), Vec2::new(*right, *bottom)].map(|corner| corner / SIZE as f32)
    };
    let of = |region: Region, sides: &[bool], [low, high]: [Vec2; 2]| {
        let placements = PLACEMENTS
            .iter()
            .filter(|at| at.region == region && sides.contains(&at.left));
        // Each axis of the window follows one axis of the island. The halves of the head differ
        // by one pixel, so the head takes their mean.
        let mean = |point: Vec2| {
            let sum: Vec2 = placements.clone().map(|own| place(own, point)).sum();
            sum / sides.len() as f32
        };
        let offset = mean(Vec2::ZERO);
        Window {
            low,
            high,
            scale: mean(Vec2::splat(SIZE as f32)) - offset,
            offset,
            turned: side(region, false).swap,
        }
    };
    let islands = |region| ISLANDS.iter().filter(move |island| island.1 == region);
    let mut head = islands(Region::Head).map(boxed);
    let mut lids = islands(Region::Lids).map(boxed);
    let next = |found: Option<[Vec2; 2]>| found.expect("an island of the table");
    [
        of(Region::Head, &[false, true], next(head.next())),
        of(Region::Lids, &[false], next(lids.next())),
        of(Region::Lids, &[true], next(lids.next())),
    ]
}

/// The left top and the right bottom corner of the lips on the skin image, in texture coordinates.
pub fn lips() -> [Vec2; 2] {
    let island = ISLANDS.iter().find(|island| island.1 == Region::Lips);
    let ([left, top, right, bottom], _) = island.expect("an island of the table");
    [Vec2::new(*left, *top), Vec2::new(*right, *bottom)].map(|corner| corner / SIZE as f32)
}

/// How far the lips are apart for the controls of a face, from 0 to 1. The skin image has the shade
/// of closed lips along the line where they meet. Light falls on it in an open mouth.
pub fn parted(controls: &BTreeMap<String, f32>) -> f32 {
    let of = |name: &str| controls.get(name).copied().unwrap_or(0.0);
    let both = |name: &str| of(&format!("Left{name}")) + of(&format!("Right{name}"));
    let lower = of("LowerLipDown");
    // The way between the middles of the lips in millimeters.
    let gap = 28.0 * of("JawDrop").max(0.0)
        + 2.4 * both("UpperLipUp")
        + 0.6 * both("SmileWide")
        + lower * if lower > 0.0 { 5.0 } else { 2.4 };
    let share = ((gap - 1.0) / 2.5).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// How much of the height of the upper front teeth the lip covers for the controls of a face, from 0 to 1.
/// The lip keeps the light from above off the enamel below it.
pub fn covered(controls: &BTreeMap<String, f32>) -> f32 {
    let of = |name: &str| controls.get(name).copied().unwrap_or(0.0);
    let both = |name: &str| of(&format!("Left{name}")) + of(&format!("Right{name}"));
    // How far the lip rises between the middle of the mouth and the canines, in millimeters.
    let rise = 2.45 * both("UpperLipUp")
        + 0.6 * both("SmileCorner")
        + 0.35 * both("SmileWide")
        + 2.1 * of("NoseWrinkler").max(0.0)
        + 1.2 * of("ChinUp").max(0.0)
        - 1.2 * of("JawDrop").max(0.0);
    // At rest the lip ends 2.4 mm above the edge of a crown of 10.2 mm.
    (1.0 - (2.4 + rise) / 10.2).clamp(0.0, 1.0)
}

/// How strong the lines are for the controls of a face, from 0 to 1: over the right and the left
/// brow, and beside the right and the left eye. Raised brows fold the forehead. A smile raises
/// the cheek and the lower lid, which folds the skin beside the eye. Young skin is thick and
/// springs back: with a `body.age` of 0.5 the lines have less than half of their depth.
pub fn strength(controls: &BTreeMap<String, f32>, age: f32) -> [f32; 4] {
    let old = ((age - 0.5) / 0.3).clamp(0.0, 1.0);
    let depth = 0.4 + 0.6 * old * old * (3.0 - 2.0 * old);
    let sum = |parts: [(&str, f32); 2]| -> f32 {
        let part = |(name, share): (&str, f32)| {
            share * controls.get(name).copied().unwrap_or(0.0).max(0.0)
        };
        parts.map(part).iter().sum::<f32>().min(1.0) * depth
    };
    [
        sum([("RightInnerBrowUp", 1.1), ("RightOuterBrowUp", 1.1)]),
        sum([("LeftInnerBrowUp", 1.1), ("LeftOuterBrowUp", 1.1)]),
        sum([("RightCheekUp", 0.8), ("RightLowerLidUp", 0.5)]),
        sum([("LeftCheekUp", 0.8), ("LeftLowerLidUp", 0.5)]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(window: &Window, uv: Vec2) -> Vec2 {
        let along = if window.turned {
            Vec2::new(uv.y, uv.x)
        } else {
            uv
        };
        along * window.scale + window.offset
    }

    /// A line crosses the border of an eyelid without a step, and both halves of the face meet
    /// in the middle of the window.
    #[test]
    fn the_islands_agree_on_the_place_of_a_line() {
        let [head, right, left] = windows();
        for (window, is_left) in [(right, false), (left, true)] {
            let placement = side(Region::Lids, is_left);
            for t in [Vec2::new(0.2, 0.3), Vec2::new(0.9, 0.7)] {
                let uv = window.low + (window.high - window.low) * t;
                let on_face = on_head(placement, uv * SIZE as f32).unwrap() / SIZE as f32;
                let gap = at(&window, uv).distance(at(&head, on_face));
                assert!(gap < 1.0 / EDGE, "{gap}");
                assert_eq!(at(&window, uv).x > 0.5, is_left);
            }
        }
        let middle = head.low + (head.high - head.low) * 0.5;
        assert!((at(&head, middle).x - 0.5).abs() < 2.0 / EDGE);
    }

    #[test]
    fn light_falls_on_the_inner_edge_of_parted_lips_only() {
        let [low, high] = lips();
        assert!(low.x < high.x && low.y < high.y && high.max_element() <= 1.0);
        let of = |parts: &[(&str, f32)]| {
            let owned = parts.iter().map(|(name, value)| ((*name).into(), *value));
            parted(&owned.collect())
        };
        // The lips of a small smile rise together.
        let small = [
            ("LeftUpperLipUp", 0.42),
            ("RightUpperLipUp", 0.42),
            ("LowerLipDown", -0.56),
        ];
        assert_eq!([of(&[]), of(&small), of(&[("LipsPress", 1.0)])], [0.0; 3]);
        assert_eq!(of(&[("JawDrop", 0.4)]), 1.0);
        assert!((0.1..0.9).contains(&of(&[("JawDrop", 0.08)])));
    }

    #[test]
    fn a_smile_lifts_the_lip_off_the_teeth() {
        let of = |value: f32| {
            let names = ["LeftUpperLipUp", "RightUpperLipUp"];
            covered(&names.map(|name| (name.into(), value)).into())
        };
        assert!((0.7..0.8).contains(&of(0.0)));
        assert!(of(0.4) < of(0.0) - 0.1 && of(1.0) < 0.4 && of(1.0) >= 0.0);
    }

    #[test]
    fn an_expression_folds_its_own_side_and_the_most_on_old_skin() {
        let of = |age: f32, parts: &[(&str, f32)]| {
            let owned = parts.iter().map(|(name, value)| ((*name).into(), *value));
            strength(&owned.collect(), age)
        };
        let controls = |parts: &[(&str, f32)]| of(0.9, parts);
        assert_eq!(controls(&[("LeftBrowDown", 1.0)]), [0.0; 4]);
        assert_eq!(controls(&[("RightOuterBrowUp", -1.0)]), [0.0; 4]);
        let one = controls(&[("LeftOuterBrowUp", 0.5), ("RightCheekUp", 0.5)]);
        assert!(one[0] == 0.0 && one[1] > 0.4 && one[2] > 0.3 && one[3] == 0.0);
        let most = [("LeftInnerBrowUp", 1.0), ("LeftOuterBrowUp", 1.0)];
        assert_eq!(controls(&most)[1], 1.0);
        assert!((0.2..0.5).contains(&of(0.5, &most)[1]));
    }
}

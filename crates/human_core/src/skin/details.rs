//! The small features that a program paints through mesh regions: the nostril, the
//! fingernails and the toenails.
//!
//! The polygons around each of them are rings around a plate of polygons: the plate of a
//! nail, and the nostril. A region has the polygons of the plate and of the rings around
//! it. Its canvas is a disc, where a circle is a ring of the body, so the program paints a
//! feature as a disc, with the edge of the nail at one ring and the tip of the nail at the
//! right edge (see `Patch::add`).

use super::{
    FOOT_ISLAND, HAND_ISLAND, HEAD_ISLAND, Islands, PLACEMENTS, Region,
    mesh::{Patch, RegionMesh, nearest, point},
    paint::Side,
};
use crate::{Vec2, geometry::BaseModel};

/// One feature: the name of its region, the place of the vertex at its centre on the
/// canvas of the right side, and the direction to its tip on that canvas.
pub(super) struct Spot {
    name: &'static str,
    at: Vec2,
    tip: Vec2,
}

const fn spot(name: &'static str, at: [f32; 2], tip: [f32; 2]) -> Spot {
    Spot {
        name,
        at: Vec2::new(at[0], at[1]),
        tip: Vec2::new(tip[0], tip[1]),
    }
}

/// The number of rings of polygons around the centre of a feature that its region has.
pub(super) const RINGS: usize = 5;

/// The nostril on the head. Its tip points to the centre line of the face.
pub(super) const NOSTRIL: [Spot; 1] = [spot("nostril", [672.47, 489.82], [1.0, 0.0])];

/// The nails, from the little finger to the thumb. The tip points to the end of the finger.
pub(super) const NAILS: [Spot; 5] = [
    spot("little_nail", [99.62, 239.99], [-1.0, 0.09]),
    spot("ring_nail", [109.87, 315.23], [-0.98, 0.22]),
    spot("middle_nail", [174.21, 369.91], [-0.7, 0.72]),
    spot("index_nail", [288.73, 369.42], [0.05, 1.0]),
    spot("thumb_nail", [363.38, 290.29], [0.2, 0.98]),
];

/// The toenails, from the little toe to the big toe.
pub(super) const TOE_NAILS: [Spot; 5] = [
    spot("little_toe_nail", [8.15, 230.52], [-0.71, 0.71]),
    spot("fourth_toe_nail", [27.11, 274.73], [-0.96, 0.29]),
    spot("middle_toe_nail", [65.94, 305.94], [-0.41, 0.91]),
    spot("second_toe_nail", [113.03, 325.93], [-0.11, 0.99]),
    spot("big_toe_nail", [178.06, 307.48], [0.82, 0.58]),
];

/// The mesh of the features of one region, with its corners in pixels of the skin image:
/// for each spot and each side that the run paints, the polygons within `RINGS` rings of the
/// vertex that is the nearest to the spot. `island` gives the index of an island of the table
/// among the islands of the model.
pub(super) fn mesh(
    model: &BaseModel,
    found: &Islands,
    island: &dyn Fn(usize) -> usize,
    region: Region,
    side: Side,
) -> Result<RegionMesh, String> {
    let (spots, right) = match region {
        Region::Head => (&NOSTRIL[..], HEAD_ISLAND),
        Region::Hand => (&NAILS[..], HAND_ISLAND),
        _ => (&TOE_NAILS[..], FOOT_ISLAND),
    };
    let mut mesh = RegionMesh::default();
    for placement in PLACEMENTS
        .iter()
        .filter(|at| at.region == region && side.shows(at.left))
    {
        // Both halves of the head are one island; the left hand and the left foot have the
        // island after the one of the right side.
        let at = island(right + usize::from(placement.left && region != Region::Head));
        let place = |uv: u32| placement.canvas_point(point(model, uv));
        for spot in spots {
            let centre = nearest(model, found, at, spot.at, place)
                .filter(|uv| place(*uv).distance(spot.at) < 1.0)
                .ok_or_else(|| {
                    format!("the island has no vertex at the centre of {}", spot.name)
                })?;
            let patch = Patch::of(model, found, at, centre, RINGS, place);
            patch.add(&mut mesh, spot.name, model, spot.tip.normalize(), place);
        }
    }
    Ok(mesh)
}

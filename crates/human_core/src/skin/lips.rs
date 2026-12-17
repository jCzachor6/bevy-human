//! The lips: a texture island of their own, and a mesh for the program that paints it.
//!
//! In the texture layout of `hm08` the mouth is about 66 pixels wide. The polygons
//! around the mouth opening are a regular grid: rings of 38 polygons around the opening.
//! `PART` moves the first rings to a free place of the skin image and makes them
//! larger. `mesh` gives the triangles of that island to the program of
//! the lips, with a place on the canvas of the upper lip or of the lower lip for each
//! corner: across the lip along the rings, from the corner of the mouth to the centre
//! line along the places of a ring. The program thus paints each lip as a flat strip,
//! and an edge of its paint at one height of the strip follows one ring of the mesh.

use super::{
    Islands, Region,
    atlas::{MARGIN, Moved, Part},
    mesh::{Grid, IslandEdges, RegionMesh, Strip, ordered, point, rings},
    side,
};
use crate::{
    Vec2,
    geometry::{BaseModel, Corner},
};

/// The number of polygon rings around the mouth opening that the island has.
pub const RINGS: usize = 9;
/// The number of polygons in a ring.
const AROUND: usize = 38;
/// The place of the centre line at the lower lip. The place 0 is the centre line at the
/// upper lip, and the places between them are the right half.
const HALF: usize = AROUND / 2;
/// The border of the mouth opening in the head island of `hm08` is in this box of the
/// skin image: left, top, right, bottom.
const OPENING: [f32; 4] = [1845.0, 1010.0, 1880.0, 1105.0];
/// The same border in the island of the lips.
const OPENING_MOVED: [f32; 4] = [1628.0, 115.0, 1948.0, 245.0];
/// The ring whose length gives the place of a corner along a lip.
const LENGTH_RING: usize = 5;

/// Find the grid around the mouth opening in the polygons of one island. The place 0 is
/// on the centre line of the body at the upper lip; the places go over the right corner of
/// the mouth to the centre line at the lower lip, and back over the left corner.
fn grid(
    model: &BaseModel,
    found: &Islands,
    island: usize,
    opening: [f32; 4],
) -> Result<Grid, String> {
    const WHAT: &str = "the mouth opening";
    let edges = IslandEdges::of(model, found, island);
    let border = edges.hole(model, opening, WHAT)?;
    if border.len() != AROUND {
        return Err(format!(
            "the border of the mouth opening has {} vertices; the lips need a loop of {AROUND}",
            border.len()
        ));
    }
    let position = |uv: u32| model.logical_positions[edges.logical[&uv] as usize];
    // The start is the higher vertex on the centre line of the body, and the loop goes to
    // the right side of the body.
    let start = *border
        .keys()
        .filter(|uv| position(**uv).x == 0.0)
        .max_by(|a, b| position(**a).y.total_cmp(&position(**b).y))
        .ok_or("the border of the mouth opening has no vertex on the centre line")?;
    let then = *border[&start]
        .iter()
        .min_by(|a, b| position(**a).x.total_cmp(&position(**b).x))
        .expect("two neighbours");
    let first = ordered(&border, start, then, WHAT)?;
    rings(&edges, &first, RINGS, WHAT)
}

/// The lips as a part with a larger island: the first rings around the mouth opening.
pub(super) const PART: Part = Part {
    region: Region::Lips,
    corner: Vec2::new(634.28, 511.5),
    zoom: 4.0,
    before: 9,
    grids: |model, found, head| Ok(vec![grid(model, found, head, OPENING)?]),
    moved,
    polygons: RINGS * AROUND,
};

fn moved(model: &BaseModel, grids: &[Grid], ring: usize, place: usize) -> Option<Moved> {
    let ring = &grids[0][ring];
    // The left half is the exact mirror image of the right half, so the mirror image of
    // the paint has its edges on the same rings.
    let mirrored = place > HALF;
    let own = ring[if mirrored { AROUND - place } else { place }];
    let mut at = PART.on_canvas(point(model, own.uv));
    let (width, height) = Region::Lips.size();
    // The centre line of the face is the right edge of the canvas.
    if place == 0 || place == HALF {
        at.x = width as f32;
    }
    let fits = at.x >= MARGIN && at.y >= MARGIN && at.y <= height as f32 - MARGIN;
    fits.then(|| vec![(ring[place].uv, side(Region::Lips, mirrored).image_point(at))])
}

/// The island of the lips in the table.
pub(super) const ISLAND: usize = 9;

/// The mesh of the island of the lips, for the program of the lips, with its corners in
/// pixels of the skin image. `island` is the index of the island of the lips among the
/// islands of the model.
pub(super) fn mesh(
    model: &BaseModel,
    found: &Islands,
    island: usize,
) -> Result<RegionMesh, String> {
    let rings = grid(model, found, island, OPENING_MOVED)?;
    let at = |corner: Corner| point(model, corner.uv);
    // The corner of the mouth: the place of the border of the opening that is the
    // farthest from the centre line, which is the right edge of the canvas.
    let x = |place: &usize| {
        side(Region::Lips, false)
            .canvas_point(at(rings[0][*place]))
            .x
    };
    let corner = (1..HALF)
        .min_by(|a, b| x(a).total_cmp(&x(b)))
        .expect("places of the right half");
    // Each lip from the corner of the mouth to the centre line, on each half. The strip of
    // the upper lip has the opening at its bottom edge; the strip of the lower lip at its
    // top edge. A place of the left half is the mirror image of a place of the right half.
    let mut mesh = RegionMesh::default();
    for mirrored in [false, true] {
        let side = |place: usize| {
            if mirrored {
                (AROUND - place) % AROUND
            } else {
                place
            }
        };
        for strip in [
            Strip {
                name: "upper_lip",
                places: (0..=corner).rev().map(side).collect(),
                ring_0_at_bottom: true,
                mirrored,
            },
            Strip {
                name: "lower_lip",
                places: (corner..=HALF).map(side).collect(),
                ring_0_at_bottom: false,
                mirrored,
            },
        ] {
            strip.add(&mut mesh, model, &rings, RINGS, LENGTH_RING, |corner| {
                at(corner).to_array()
            });
        }
    }
    Ok(mesh)
}

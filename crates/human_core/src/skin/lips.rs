//! The lips: a texture island of their own, and a mesh for the program that paints it.
//!
//! In the texture layout of `hm08` the mouth is about 66 pixels wide. The polygons
//! around the mouth opening are a regular grid: rings of 38 polygons around the opening.
//! `remap` moves the first rings to a free place of the skin image and makes them
//! larger. `mesh` gives the triangles of that island to the program of
//! the lips, with a place on the canvas of the upper lip or of the lower lip for each
//! corner: across the lip along the rings, from the corner of the mouth to the centre
//! line along the places of a ring. The program thus paints each lip as a flat strip,
//! and an edge of its paint at one height of the strip follows one ring of the mesh.

use super::{
    ISLANDS, Islands, SIZE, islands, matched,
    mesh::{Grid, IslandEdges, RegionMesh, Strip, between, ordered, point, rings},
};
use crate::{
    Vec2,
    geometry::{BaseModel, Corner},
};
use std::collections::BTreeMap;

/// The number of polygon rings around the mouth opening that the island has.
pub const RINGS: usize = 9;
/// The ring of vertices at the outer edge of the red of the lips, where the surface of
/// `hm08` turns: the upper lip from ring 2, the lower lip from ring 1.
pub const BORDER_RING: usize = 7;
/// The number of polygons in a ring.
const AROUND: usize = 38;
/// The place of the centre line at the lower lip. The place 0 is the centre line at the
/// upper lip, and the places between them are the right half.
const HALF: usize = AROUND / 2;
/// Skin image pixels of the island for each pixel of the lips in the head island.
const ZOOM: f32 = 4.0;
/// Width and height of the canvas of the right half, in pixels.
pub(super) const CANVAS: (u32, u32) = (225, 347);
/// The left top corner of the canvas of the right half in the skin image.
pub(super) const ORIGIN: (u32, u32) = (1563, 5);
/// The column of the skin image at the centre line of the island.
pub(super) const CENTRE: u32 = ORIGIN.0 + CANVAS.0;
/// A canvas has a margin of 4 pixels around the pixels of its island.
const MARGIN: f32 = 4.0;
/// The border of the mouth opening in the head island of `hm08` is in this box of the
/// skin image: left, top, right, bottom.
const OPENING: [f32; 4] = [1845.0, 1010.0, 1880.0, 1105.0];
/// The same border in the island of the lips.
const OPENING_MOVED: [f32; 4] = [
    CENTRE as f32 - 160.0,
    ORIGIN.1 as f32 + 110.0,
    CENTRE as f32 + 160.0,
    ORIGIN.1 as f32 + 240.0,
];
/// The ring whose length gives the place of a corner along a lip.
const LENGTH_RING: usize = 5;

/// Find the grid around the mouth opening in the polygons of one island. The place 0 is
/// on the centre line at the upper lip; the places go over the right corner of the mouth
/// to the centre line at the lower lip, and back over the left corner.
fn grid(
    model: &BaseModel,
    found: &Islands,
    island: usize,
    opening: [f32; 4],
    // The distance of a point of the skin image from the centre line to the right half,
    // and its distance down the face.
    across: impl Fn(Vec2) -> f32,
    down: impl Fn(Vec2) -> f32,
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
    let at = |uv: u32| point(model, uv);
    // The start is on the centre line at the upper lip, and the loop goes to the right half.
    let start = *border
        .keys()
        .filter(|uv| across(at(**uv)).abs() < 0.75)
        .min_by(|a, b| down(at(**a)).total_cmp(&down(at(**b))))
        .ok_or("the border of the mouth opening has no vertex on the centre line")?;
    let then = *border[&start]
        .iter()
        .max_by(|a, b| across(at(**a)).total_cmp(&across(at(**b))))
        .expect("two neighbours");
    let first = ordered(&border, start, then, WHAT)?;
    rings(&edges, &first, RINGS, WHAT)
}

/// Move the lips of a model with the texture layout of `hm08` to an island of their
/// own. Returns false, and changes nothing, for each other model: also for a model that
/// has the island.
pub fn remap(model: &mut BaseModel) -> bool {
    let found = islands(model);
    let Ok(table) = matched(&found, &ISLANDS[..HEAD_ISLANDS]) else {
        return false;
    };
    let Some(head) = table.iter().position(|index| *index == HEAD) else {
        return false;
    };
    // In the head island the canvas of the right half has the centre line of the face at
    // its right edge, and its x axis runs against the y axis of the skin image.
    let Ok(first) = grid(
        model,
        &found,
        head,
        OPENING,
        |at| at.y - HEAD_CENTRE,
        |at| at.x,
    ) else {
        return false;
    };
    let point = |uv: u32| point(model, uv);
    let mut moved: BTreeMap<u32, u32> = BTreeMap::new();
    let mut added = Vec::new();
    for ring in &first {
        for (place, corner) in ring.iter().enumerate() {
            // The left half is the exact mirror image of the right half, so the mirror
            // image of the paint has its edges on the same rings.
            let mirrored = place > HALF;
            let at = point(ring[if mirrored { AROUND - place } else { place }].uv);
            let x = if place == 0 || place == HALF {
                CENTRE as f32
            } else if mirrored {
                CENTRE as f32 + ZOOM * (at.y - HEAD_CENTRE)
            } else {
                CENTRE as f32 - ZOOM * (at.y - HEAD_CENTRE)
            };
            let y = ORIGIN.1 as f32 + MARGIN + ZOOM * (at.x - HEAD_TOP);
            let fits = y >= ORIGIN.1 as f32 + MARGIN
                && x >= ORIGIN.0 as f32 + MARGIN
                && x <= (CENTRE + CANVAS.0) as f32 - MARGIN
                && y <= (ORIGIN.1 + CANVAS.1) as f32 - MARGIN;
            if !fits {
                return false;
            }
            moved.insert(corner.uv, (model.uvs.len() + added.len()) as u32);
            added.push(Vec2::new(x, y) / SIZE as f32);
        }
    }
    let polygons = between(model, &found, head, &first);
    if polygons.len() != RINGS * AROUND {
        return false;
    }
    model.uvs.extend(added);
    for polygon in polygons {
        for corner in &mut model.polygons[polygon].corners {
            corner.uv = moved[&corner.uv];
        }
    }
    true
}

/// The island of the head in the table, the number of islands that `hm08` has before
/// the lips move, and the row of the skin image at the centre line of the head island.
const HEAD: usize = 1;
const HEAD_ISLANDS: usize = 9;
const HEAD_CENTRE: f32 = 1058.47;
/// The column of the skin image at the top of the lips in the head island.
const HEAD_TOP: f32 = 1820.5;

/// The place in the head island of a point of the island of the lips, in pixels of the
/// skin image. The head island keeps these pixels: a proxy body has its lips there.
pub fn on_head(point: Vec2) -> Vec2 {
    Vec2::new(
        HEAD_TOP + (point.y - ORIGIN.1 as f32 - MARGIN) / ZOOM,
        HEAD_CENTRE + (CENTRE as f32 - point.x) / ZOOM,
    )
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
    let rings = grid(
        model,
        found,
        island,
        OPENING_MOVED,
        |at| CENTRE as f32 - at.x,
        |at| at.y,
    )?;
    let at = |corner: Corner| point(model, corner.uv);
    // The corner of the mouth: the place of the border of the opening that is the
    // farthest from the centre line.
    let corner = (1..HALF)
        .max_by(|a, b| {
            let far = |place: &usize| CENTRE as f32 - at(rings[0][*place]).x;
            far(a).total_cmp(&far(b))
        })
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

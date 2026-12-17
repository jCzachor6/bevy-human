//! The eyelids: an island of their own for each eye, and a mesh for the program that
//! paints them.
//!
//! In the texture layout of `hm08` the eye opening is about 28 pixels wide. The polygons
//! around each eye opening are a regular grid: rings of 28 polygons around the opening.
//! `remap` moves the first rings of each eye to a free place of the skin image and makes
//! them three times as large: the right eye to one island, the left eye to another,
//! which has the exact mirror image of the right one. `mesh` gives the triangles of an
//! eye to the program of the eyelids, with a place on the canvas of the upper lid
//! or of the lower lid for each corner: along the lid from the outer corner of the eye to
//! the inner corner, and across the lid by the ring.

use super::{
    ISLANDS, Islands, PLACEMENTS, Placement, SIZE, islands, matched,
    mesh::{Grid, IslandEdges, RegionMesh, Strip, between, ordered, point, rings},
};
use crate::{
    Vec2, Vec3,
    geometry::{BaseModel, Corner},
};
use std::collections::BTreeMap;

/// The number of polygon rings around the eye opening that an island has. The ring 0
/// is the edge of the lids; the upper lid folds at the rings 7 and 8.
pub const RINGS: usize = 10;
/// The number of polygons in a ring.
const AROUND: usize = 28;
/// Skin image pixels of an island for each pixel of the eye in the head island.
const ZOOM: f32 = 3.0;
/// A canvas has a margin of 4 pixels around the pixels of its island.
const MARGIN: f32 = 4.0;
/// The left top corner of the canvas on the canvas of the head.
const HEAD_CORNER: Vec2 = Vec2::new(572.0, 381.0);
/// Width and height of the canvas of the right eye, in pixels.
pub(super) const CANVAS: (u32, u32) = (279, 201);
/// The left top corner of the island of the right eye and of the left eye in the skin
/// image.
pub(super) const RIGHT: (u32, u32) = (37, 1);
pub(super) const LEFT: (u32, u32) = (1235, 0);
/// The border of each eye opening in the head island of `hm08` is in these boxes of the
/// skin image: left, top, right, bottom.
const OPENING: [[f32; 4]; 2] = [
    [1700.0, 1095.0, 1740.0, 1160.0],
    [1700.0, 956.9, 1740.0, 1021.9],
];
/// The border of the opening of the right eye in its island.
const OPENING_MOVED: [f32; 4] = [130.0, 75.0, 240.0, 110.0];
/// The ring whose length gives the place of a corner along a lid.
const LENGTH_RING: usize = 4;
/// The head island in the table, and the number of islands that a model has before the
/// eyes move: the islands of `hm08` and the island of the lips.
const HEAD: usize = 1;
const BEFORE: usize = 10;
/// The island of the right eye in the table.
pub(super) const RIGHT_ISLAND: usize = 10;
/// The placements of the right half and of the left half of the head.
const HEAD_RIGHT: usize = 2;
const HEAD_LEFT: usize = 3;

/// How far a vertex is to the outer side of the face and up: the outer corner of an eye
/// is the vertex of its opening with the largest key. Both eyes have the same keys at
/// the same places, as the body is symmetric.
fn key(position: Vec3) -> (f32, f32, f32) {
    (position.x.abs(), position.y, position.z)
}

fn larger(a: (f32, f32, f32), b: (f32, f32, f32)) -> std::cmp::Ordering {
    a.0.total_cmp(&b.0)
        .then(a.1.total_cmp(&b.1))
        .then(a.2.total_cmp(&b.2))
}

/// Find the grid around an eye opening in the polygons of one island. The place 0 is
/// the outer corner of the eye; the places go over the upper lid to the inner corner,
/// and back over the lower lid.
fn grid(
    model: &BaseModel,
    found: &Islands,
    island: usize,
    opening: [f32; 4],
) -> Result<Grid, String> {
    const WHAT: &str = "an eye opening";
    let edges = IslandEdges::of(model, found, island);
    let border = edges.hole(model, opening, WHAT)?;
    if border.len() != AROUND {
        return Err(format!(
            "the border of an eye opening has {} vertices; the eyelids need a loop of {AROUND}",
            border.len()
        ));
    }
    let position = |uv: u32| model.logical_positions[edges.logical[&uv] as usize];
    let start = *border
        .keys()
        .max_by(|a, b| larger(key(position(**a)), key(position(**b))))
        .expect("a border");
    // From the outer corner up, over the upper lid.
    let then = *border[&start]
        .iter()
        .max_by(|a, b| position(**a).y.total_cmp(&position(**b).y))
        .expect("two neighbours");
    let first = ordered(&border, start, then, WHAT)?;
    rings(&edges, &first, RINGS, WHAT)
}

/// The place on the canvas of the eyelids of a point of the canvas of the head.
fn on_canvas(head: Vec2) -> Vec2 {
    Vec2::splat(MARGIN) + ZOOM * (head - HEAD_CORNER)
}

/// Move both eyes of a model with the texture layout of `hm08` and the island of the
/// lips to islands of their own. Returns false, and changes nothing, for each other
/// model: also for a model that has the islands.
pub fn remap(model: &mut BaseModel) -> bool {
    let found = islands(model);
    let Ok(table) = matched(&found, &ISLANDS[..BEFORE]) else {
        return false;
    };
    let Some(head) = table.iter().position(|index| *index == HEAD) else {
        return false;
    };
    let (Ok(right), Ok(left)) = (
        grid(model, &found, head, OPENING[0]),
        grid(model, &found, head, OPENING[1]),
    ) else {
        return false;
    };
    let mut moved: BTreeMap<u32, u32> = BTreeMap::new();
    let mut added = Vec::new();
    let (width, height) = (CANVAS.0 as f32, CANVAS.1 as f32);
    for (ring, places) in right.iter().enumerate() {
        for (place, corner) in places.iter().enumerate() {
            // The left eye has the exact mirror image of the right eye, so the mirror
            // image of the paint has its edges on the same rings.
            let at = on_canvas(PLACEMENTS[HEAD_RIGHT].canvas_point(point(model, corner.uv)));
            if at.x < MARGIN || at.y < MARGIN || at.x > width - MARGIN || at.y > height - MARGIN {
                return false;
            }
            let twin = left[ring][place];
            for (uv, image) in [
                (
                    corner.uv,
                    Vec2::new(RIGHT.0 as f32 + at.x, RIGHT.1 as f32 + at.y),
                ),
                (
                    twin.uv,
                    Vec2::new(LEFT.0 as f32 + width - at.x, LEFT.1 as f32 + at.y),
                ),
            ] {
                moved.insert(uv, (model.uvs.len() + added.len()) as u32);
                added.push(image / SIZE as f32);
            }
        }
    }
    let polygons: Vec<usize> = [&right, &left]
        .into_iter()
        .flat_map(|grid| between(model, &found, head, grid))
        .collect();
    if polygons.len() != 2 * RINGS * AROUND {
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

/// The place in the head island of a point of the island of an eye, in pixels of the
/// skin image. The head island keeps these pixels: a proxy body has its eyelids there.
pub(super) fn on_head(placement: &Placement, point: Vec2) -> Vec2 {
    let canvas = placement.canvas_point(point);
    let head = HEAD_CORNER + (canvas - Vec2::splat(MARGIN)) / ZOOM;
    let half = if placement.left {
        HEAD_LEFT
    } else {
        HEAD_RIGHT
    };
    PLACEMENTS[half].image_point(head)
}

/// The mesh of the island of one eye, for the program of the eyelids, with its corners in
/// pixels of the skin image. `island` is the index of that island among the islands of
/// the model.
pub(super) fn mesh(
    model: &BaseModel,
    found: &Islands,
    island: usize,
    left: bool,
) -> Result<RegionMesh, String> {
    // The island of the left eye is the mirror image of the island of the right eye.
    let [x0, y0, x1, y1] = OPENING_MOVED;
    let opening = if left {
        let mirror = |x: f32| (LEFT.0 + CANVAS.0 + RIGHT.0) as f32 - x;
        let down = LEFT.1 as f32 - RIGHT.1 as f32;
        [mirror(x1), y0 + down, mirror(x0), y1 + down]
    } else {
        OPENING_MOVED
    };
    let grid = grid(model, found, island, opening)?;
    let position = |corner: Corner| model.logical_positions[corner.logical_vertex as usize];
    // The inner corner of the eye: the place of the opening that is the nearest to the
    // centre line of the body.
    let inner = (1..AROUND)
        .min_by(|a, b| larger(key(position(grid[0][*a])), key(position(grid[0][*b]))))
        .expect("places");
    // Each lid from the outer corner of the eye to the inner corner. The strip of the
    // upper lid has the edge of the lid at its bottom; the strip of the lower lid at its
    // top.
    let mut mesh = RegionMesh::default();
    for strip in [
        Strip {
            name: "upper_lid",
            places: (0..=inner).collect(),
            ring_0_at_bottom: true,
            mirrored: false,
        },
        Strip {
            name: "lower_lid",
            places: std::iter::once(0).chain((inner..AROUND).rev()).collect(),
            ring_0_at_bottom: false,
            mirrored: false,
        },
    ] {
        strip.add(&mut mesh, model, &grid, RINGS, LENGTH_RING, |corner| {
            point(model, corner.uv).to_array()
        });
    }
    Ok(mesh)
}

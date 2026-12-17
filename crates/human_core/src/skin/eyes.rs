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
    Islands, Region,
    atlas::{MARGIN, Moved, Part},
    mesh::{Grid, IslandEdges, RegionMesh, Strip, ordered, point, rings},
    side,
};
use crate::{
    Vec2, Vec3,
    geometry::{BaseModel, Corner},
};

/// The number of polygon rings around the eye opening that an island has. The ring 0
/// is the edge of the lids; the upper lid folds at the rings 7 and 8.
pub const RINGS: usize = 10;
/// The number of polygons in a ring.
const AROUND: usize = 28;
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
/// The number of islands that a model has before the eyes move: the islands of `hm08`
/// and the island of the lips.
const BEFORE: usize = 10;
/// The island of the right eye in the table.
pub(super) const RIGHT_ISLAND: usize = 10;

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

/// The eyelids as a part with larger islands: the rings around each eye opening.
pub(super) const PART: Part = Part {
    region: Region::Lids,
    corner: Vec2::new(572.0, 381.0),
    zoom: 3.0,
    before: BEFORE,
    grids: |model, found, head| {
        Ok(vec![
            grid(model, found, head, OPENING[0])?,
            grid(model, found, head, OPENING[1])?,
        ])
    },
    moved,
    polygons: 2 * RINGS * AROUND,
};

fn moved(model: &BaseModel, grids: &[Grid], ring: usize, place: usize) -> Option<Moved> {
    let (width, height) = Region::Lids.size();
    let corner = grids[0][ring][place];
    // The left eye has the exact mirror image of the right eye, so the mirror image of
    // the paint has its edges on the same rings.
    let at = PART.on_canvas(point(model, corner.uv));
    if at.x < MARGIN
        || at.y < MARGIN
        || at.x > width as f32 - MARGIN
        || at.y > height as f32 - MARGIN
    {
        return None;
    }
    let twin = grids[1][ring][place];
    Some(vec![
        (corner.uv, side(Region::Lids, false).image_point(at)),
        (twin.uv, side(Region::Lids, true).image_point(at)),
    ])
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
        let mirror = |x: f32, y: f32| {
            side(Region::Lids, true)
                .image_point(side(Region::Lids, false).canvas_point(Vec2::new(x, y)))
        };
        let (low, high) = (mirror(x1, y0), mirror(x0, y1));
        [low.x, low.y, high.x, high.y]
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

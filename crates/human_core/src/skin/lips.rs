//! The lips: a texture island of their own, and a mesh for the program that paints it.
//!
//! In the texture layout of `hm08` the mouth is about 66 pixels wide. The polygons
//! around the mouth opening are a regular grid: rings of 38 polygons around the opening.
//! `remap` moves the first rings to a free place of the skin image and makes them
//! larger. `mesh` gives the triangles of the right half of that island to the program of
//! the lips, with a place on the canvas of the upper lip or of the lower lip for each
//! corner: across the lip along the rings, from the corner of the mouth to the centre
//! line along the places of a ring. The program thus paints each lip as a flat strip,
//! and an edge of its paint at one height of the strip follows one ring of the mesh.

use super::{ISLANDS, Islands, SIZE, islands, matched};
use crate::{
    Vec2, Vec3,
    geometry::{BaseModel, Corner},
};
use std::collections::{BTreeMap, BTreeSet};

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

/// A mesh for a program with mesh regions.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionMesh {
    /// Three corners for each triangle, on the canvas of the program: each coordinate
    /// from 0 to 1, with (0, 0) at the left top corner.
    pub corners: Vec<[f32; 2]>,
    pub regions: Vec<MeshRegion>,
}

/// The triangles of one named region of a mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshRegion {
    pub name: &'static str,
    /// The index of each triangle, and the place of its three corners on the canvas of
    /// the region, from (0, 0) at the left top corner to (1, 1).
    pub triangles: Vec<(u32, [[f32; 2]; 3])>,
}

/// The vertices around the mouth opening: `[ring][place]`. The ring 0 is the border of
/// the opening. The place 0 is on the centre line at the upper lip; the places go over
/// the right corner of the mouth to the centre line at the lower lip, and back over the
/// left corner.
type Grid = Vec<[Corner; AROUND]>;

/// Find the grid in the polygons of one island.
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
    let point = |uv: u32| model.uvs[uv as usize] * SIZE as f32;
    let mut uses: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut neighbours: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut logical: BTreeMap<u32, u32> = BTreeMap::new();
    for (polygon, _) in model
        .polygons
        .iter()
        .zip(&found.of_polygon)
        .filter(|(_, of)| **of == island)
    {
        let count = polygon.corners.len();
        for index in 0..count {
            let (a, b) = (polygon.corners[index], polygon.corners[(index + 1) % count]);
            *uses.entry((a.uv.min(b.uv), a.uv.max(b.uv))).or_default() += 1;
            neighbours.entry(a.uv).or_default().insert(b.uv);
            neighbours.entry(b.uv).or_default().insert(a.uv);
            logical.insert(a.uv, a.logical_vertex);
        }
    }
    let inside = |uv: u32| {
        let at = point(uv);
        at.x > opening[0] && at.y > opening[1] && at.x < opening[2] && at.y < opening[3]
    };
    // The border of the opening: the edges that one polygon has.
    let mut border: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for ((a, b), _) in uses.iter().filter(|(_, uses)| **uses == 1) {
        if inside(*a) && inside(*b) {
            border.entry(*a).or_default().push(*b);
            border.entry(*b).or_default().push(*a);
        }
    }
    if border.len() != AROUND || border.values().any(|next| next.len() != 2) {
        return Err(format!(
            "the border of the mouth opening has {} vertices; the lips need a loop of {AROUND}",
            border.len()
        ));
    }
    // The start is on the centre line at the upper lip, and the loop goes to the right half.
    let start = *border
        .keys()
        .filter(|uv| across(point(**uv)).abs() < 0.75)
        .min_by(|a, b| down(point(**a)).total_cmp(&down(point(**b))))
        .ok_or("the border of the mouth opening has no vertex on the centre line")?;
    let mut ring = vec![start];
    let mut next = *border[&start]
        .iter()
        .max_by(|a, b| across(point(**a)).total_cmp(&across(point(**b))))
        .expect("two neighbours");
    while next != start {
        let before = ring[ring.len() - 1];
        ring.push(next);
        if ring.len() > AROUND {
            return Err("the border of the mouth opening is not one loop".into());
        }
        next = *border[&next]
            .iter()
            .find(|uv| **uv != before)
            .expect("two neighbours");
    }
    if ring.len() != AROUND {
        return Err("the border of the mouth opening is not one loop".into());
    }
    let corner = |uv: u32| Corner {
        logical_vertex: logical[&uv],
        uv,
    };
    let mut seen: BTreeSet<u32> = ring.iter().copied().collect();
    let mut rings: Grid = vec![std::array::from_fn(|place| corner(ring[place]))];
    for index in 1..=RINGS {
        // Each vertex of a ring has one edge to a vertex that is in no ring before.
        let mut outer = [Corner {
            logical_vertex: 0,
            uv: 0,
        }; AROUND];
        for (place, inner) in rings[index - 1].iter().enumerate() {
            let mut fresh = neighbours[&inner.uv].iter().filter(|uv| !seen.contains(uv));
            let (Some(uv), None) = (fresh.next(), fresh.next()) else {
                return Err(format!(
                    "the polygons around the mouth are not a grid at the ring {index}"
                ));
            };
            outer[place] = corner(*uv);
        }
        seen.extend(outer.iter().map(|corner| corner.uv));
        if seen.len() != (index + 1) * AROUND {
            return Err(format!(
                "the polygons around the mouth are not a grid at the ring {index}"
            ));
        }
        rings.push(outer);
    }
    Ok(rings)
}

/// The polygons of the island that are between the rings of the grid, by index.
fn between(model: &BaseModel, found: &Islands, island: usize, grid: &Grid) -> Vec<usize> {
    let known: BTreeSet<u32> = grid.iter().flatten().map(|corner| corner.uv).collect();
    (0..model.polygons.len())
        .filter(|index| {
            found.of_polygon[*index] == island
                && model.polygons[*index]
                    .corners
                    .iter()
                    .all(|corner| known.contains(&corner.uv))
        })
        .collect()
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
    let point = |uv: u32| model.uvs[uv as usize] * SIZE as f32;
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

/// The index of the head island in the table.
pub(super) const HEAD_ISLAND: usize = HEAD;
/// The island of the lips in the table.
pub(super) const ISLAND: usize = 9;

/// The mesh of the right half of the island of the lips, for the program of the lips.
/// `island` is the index of the island of the lips among the islands of the model.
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
    let point = |corner: Corner| model.uvs[corner.uv as usize] * SIZE as f32;
    let position = |corner: Corner| model.logical_positions[corner.logical_vertex as usize];
    // The corner of the mouth: the place of the border of the opening that is the
    // farthest from the centre line.
    let corner = (1..HALF)
        .max_by(|a, b| {
            let far = |place: &usize| CENTRE as f32 - point(rings[0][*place]).x;
            far(a).total_cmp(&far(b))
        })
        .expect("places of the right half");
    // The place of each vertex along its lip, from 0 at the corner of the mouth to 1 at
    // the centre line: the length along one ring of the body at rest.
    let length = |from: usize, to: usize| -> f32 {
        let (low, high) = (from.min(to), from.max(to));
        (low..high)
            .map(|place| {
                let a: Vec3 = position(rings[LENGTH_RING][place]);
                a.distance(position(rings[LENGTH_RING][place + 1]))
            })
            .sum()
    };
    let along = |place: usize| -> f32 {
        let end = if place <= corner { 0 } else { HALF };
        let full = length(corner, end);
        if full == 0.0 {
            return 0.0;
        }
        length(corner, place) / full
    };
    let canvas = |corner: Corner| {
        let at = point(corner);
        [
            (at.x - ORIGIN.0 as f32) / CANVAS.0 as f32,
            (at.y - ORIGIN.1 as f32) / CANVAS.1 as f32,
        ]
    };
    let mut corners = Vec::new();
    let mut upper = Vec::new();
    let mut lower = Vec::new();
    for ring in 0..RINGS {
        for place in 0..HALF {
            let is_upper = place < corner;
            // The strip of the upper lip has the opening at its bottom edge; the strip of
            // the lower lip has it at its top edge.
            let local = |ring: usize, place: usize| {
                let across = ring as f32 / RINGS as f32;
                [along(place), if is_upper { 1.0 - across } else { across }]
            };
            let quad = [
                (ring, place),
                (ring, place + 1),
                (ring + 1, place + 1),
                (ring + 1, place),
            ];
            for triangle in [[0, 1, 2], [0, 2, 3]] {
                let index = (corners.len() / 3) as u32;
                let places = triangle.map(|at| quad[at]);
                corners.extend(places.map(|(ring, place)| canvas(rings[ring][place])));
                let region = if is_upper { &mut upper } else { &mut lower };
                region.push((index, places.map(|(ring, place)| local(ring, place))));
            }
        }
    }
    Ok(RegionMesh {
        corners,
        regions: vec![
            MeshRegion {
                name: "upper_lip",
                triangles: upper,
            },
            MeshRegion {
                name: "lower_lip",
                triangles: lower,
            },
        ],
    })
}

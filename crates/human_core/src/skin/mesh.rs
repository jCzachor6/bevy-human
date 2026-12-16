//! Meshes for the programs that paint mesh regions, and the tools that find them in
//! the polygons of the body: the rings of polygons around a hole, and strips of regions
//! along those rings.

use super::{Islands, SIZE};
use crate::{
    Vec2,
    geometry::{BaseModel, Corner},
};
use std::collections::{BTreeMap, BTreeSet};

/// A mesh for a program with mesh regions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegionMesh {
    /// Three corners for each triangle, on the image of the program: each coordinate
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

impl RegionMesh {
    /// Add a triangle to a region: its corners on the image of the program, and the
    /// same corners on the canvas of the region.
    pub fn push(&mut self, region: &'static str, image: [[f32; 2]; 3], canvas: [[f32; 2]; 3]) {
        let index = (self.corners.len() / 3) as u32;
        self.corners.extend(image);
        let at = match self.regions.iter().position(|known| known.name == region) {
            Some(at) => at,
            None => {
                self.regions.push(MeshRegion {
                    name: region,
                    triangles: Vec::new(),
                });
                self.regions.len() - 1
            }
        };
        self.regions[at].triangles.push((index, canvas));
    }
}

/// The place of a texture coordinate in the skin image, in pixels.
pub(super) fn point(model: &BaseModel, uv: u32) -> Vec2 {
    model.uvs[uv as usize] * SIZE as f32
}

/// The edges of the polygons of one island, by texture coordinate.
pub(super) struct IslandEdges {
    /// The number of polygons of the island that have each edge.
    pub(super) uses: BTreeMap<(u32, u32), u32>,
    pub(super) neighbours: BTreeMap<u32, BTreeSet<u32>>,
    /// The vertex of the body of each texture coordinate.
    pub(super) logical: BTreeMap<u32, u32>,
}

impl IslandEdges {
    /// The edges of the island with the index `island` among the islands of the model.
    pub(super) fn of(model: &BaseModel, found: &Islands, island: usize) -> Self {
        let mut edges = Self {
            uses: BTreeMap::new(),
            neighbours: BTreeMap::new(),
            logical: BTreeMap::new(),
        };
        for (polygon, _) in model
            .polygons
            .iter()
            .zip(&found.of_polygon)
            .filter(|(_, of)| **of == island)
        {
            let count = polygon.corners.len();
            for index in 0..count {
                let (a, b) = (polygon.corners[index], polygon.corners[(index + 1) % count]);
                *edges
                    .uses
                    .entry((a.uv.min(b.uv), a.uv.max(b.uv)))
                    .or_default() += 1;
                edges.neighbours.entry(a.uv).or_default().insert(b.uv);
                edges.neighbours.entry(b.uv).or_default().insert(a.uv);
                edges.logical.insert(a.uv, a.logical_vertex);
            }
        }
        edges
    }

    pub(super) fn corner(&self, uv: u32) -> Corner {
        Corner {
            logical_vertex: self.logical[&uv],
            uv,
        }
    }

    /// The border of a hole of the island: the edges that one polygon has, with both
    /// vertices in `area` (left, top, right, bottom, in pixels of the skin image). Each
    /// vertex has its two neighbours on the border.
    pub(super) fn hole(
        &self,
        model: &BaseModel,
        area: [f32; 4],
        what: &str,
    ) -> Result<BTreeMap<u32, Vec<u32>>, String> {
        let inside = |uv: u32| {
            let at = point(model, uv);
            at.x > area[0] && at.y > area[1] && at.x < area[2] && at.y < area[3]
        };
        let mut border: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for ((a, b), _) in self.uses.iter().filter(|(_, uses)| **uses == 1) {
            if inside(*a) && inside(*b) {
                border.entry(*a).or_default().push(*b);
                border.entry(*b).or_default().push(*a);
            }
        }
        if border.is_empty() || border.values().any(|next| next.len() != 2) {
            return Err(format!("the border of {what} is not one loop"));
        }
        Ok(border)
    }
}

/// The vertices of a loop from `start`, first to its neighbour `then`.
pub(super) fn ordered(
    border: &BTreeMap<u32, Vec<u32>>,
    start: u32,
    then: u32,
    what: &str,
) -> Result<Vec<u32>, String> {
    let mut ring = vec![start];
    let mut next = then;
    while next != start {
        let before = ring[ring.len() - 1];
        ring.push(next);
        if ring.len() > border.len() {
            return Err(format!("the border of {what} is not one loop"));
        }
        next = *border[&next]
            .iter()
            .find(|uv| **uv != before)
            .ok_or_else(|| format!("the border of {what} is not one loop"))?;
    }
    if ring.len() != border.len() {
        return Err(format!("the border of {what} is not one loop"));
    }
    Ok(ring)
}

/// The vertices of rings of polygons around a loop: `[ring][place]`. The ring 0 is the
/// loop; each place of a ring is next to the same place of the ring before it.
pub(super) type Grid = Vec<Vec<Corner>>;

/// Walk `count` rings of polygons out from the loop `first`. Each vertex of a ring must
/// have exactly one edge to a vertex that is in no ring before: the polygons are then
/// a grid of quads.
pub(super) fn rings(
    edges: &IslandEdges,
    first: &[u32],
    count: usize,
    what: &str,
) -> Result<Grid, String> {
    let around = first.len();
    let mut seen: BTreeSet<u32> = first.iter().copied().collect();
    let mut grid: Grid = vec![first.iter().map(|uv| edges.corner(*uv)).collect()];
    for index in 1..=count {
        let mut outer = Vec::with_capacity(around);
        for inner in &grid[index - 1] {
            let mut fresh = edges.neighbours[&inner.uv]
                .iter()
                .filter(|uv| !seen.contains(uv));
            let (Some(uv), None) = (fresh.next(), fresh.next()) else {
                return Err(format!(
                    "the polygons around {what} are not a grid at the ring {index}"
                ));
            };
            outer.push(edges.corner(*uv));
        }
        seen.extend(outer.iter().map(|corner| corner.uv));
        if seen.len() != (index + 1) * around {
            return Err(format!(
                "the polygons around {what} are not a grid at the ring {index}"
            ));
        }
        grid.push(outer);
    }
    Ok(grid)
}

/// The polygons of the island that are between the rings of the grid, by index.
pub(super) fn between(
    model: &BaseModel,
    found: &Islands,
    island: usize,
    grid: &Grid,
) -> Vec<usize> {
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

/// A region that a program paints as a flat strip along a grid: from one end of the
/// strip at the left edge of its canvas to the other end at the right edge, and across
/// the rings from one edge of the canvas to the other.
pub(super) struct Strip {
    pub(super) name: &'static str,
    /// The places of the strip in order, each next to the one before it on the loop.
    pub(super) places: Vec<usize>,
    /// The ring 0 is at the bottom edge of the canvas, not at its top edge.
    pub(super) ring_0_at_bottom: bool,
}

impl Strip {
    /// Add the triangles of the strip between the rings `0..rings` of the grid to a
    /// mesh. A corner is at its place along the ring `length_ring` of the body at rest,
    /// from 0 at the first place of the strip to 1 at its last place. `image` gives the
    /// place of a corner on the image of the program.
    pub(super) fn add(
        &self,
        mesh: &mut RegionMesh,
        model: &BaseModel,
        grid: &Grid,
        rings: usize,
        length_ring: usize,
        image: impl Fn(Corner) -> [f32; 2],
    ) {
        let around = grid[0].len();
        let places = &self.places;
        let position = |corner: Corner| model.logical_positions[corner.logical_vertex as usize];
        // The length of each step along the ring, between the place of the step that is
        // first on the loop and the place after it.
        let step = |at: usize| {
            let (a, b) = (places[at], places[at + 1]);
            let low = if b == (a + 1) % around { a } else { b };
            position(grid[length_ring][low])
                .distance(position(grid[length_ring][(low + 1) % around]))
        };
        // The steps are added in the order of the loop, whatever the direction of the strip.
        let forward = places.len() < 2 || places[1] == (places[0] + 1) % around;
        let length = |to: usize| -> f32 {
            let mut steps: Vec<f32> = (0..to).map(step).collect();
            if !forward {
                steps.reverse();
            }
            steps.into_iter().sum()
        };
        let full = length(places.len() - 1);
        let along = |at: usize| {
            if full == 0.0 { 0.0 } else { length(at) / full }
        };
        for ring in 0..rings {
            for at in 0..places.len() - 1 {
                // The corners of the quad in the order of the loop.
                let (first, second) = if forward { (at, at + 1) } else { (at + 1, at) };
                let quad = [
                    (ring, first),
                    (ring, second),
                    (ring + 1, second),
                    (ring + 1, first),
                ];
                let local = |(ring, at): (usize, usize)| {
                    let across = ring as f32 / rings as f32;
                    [
                        along(at),
                        if self.ring_0_at_bottom {
                            1.0 - across
                        } else {
                            across
                        },
                    ]
                };
                for triangle in [[0, 1, 2], [0, 2, 3]] {
                    let corners = triangle.map(|index| quad[index]);
                    mesh.push(
                        self.name,
                        corners.map(|(ring, at)| image(grid[ring][places[at]])),
                        corners.map(local),
                    );
                }
            }
        }
    }
}

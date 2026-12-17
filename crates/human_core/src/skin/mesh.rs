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
    /// from 0 to 1, with (0, 0) at the left top corner. While a mesh is built, they are in
    /// pixels of the skin image.
    pub corners: Vec<[f32; 2]>,
    pub regions: Vec<MeshRegion>,
    /// While a mesh is built: the index of each triangle, by its corners in order.
    known: BTreeMap<[[u32; 2]; 3], u32>,
}

/// The corners of a triangle in an order that does not depend on its first corner or on
/// its direction.
fn key(image: [[f32; 2]; 3]) -> [[u32; 2]; 3] {
    let mut bits = image.map(|corner| corner.map(f32::to_bits));
    bits.sort_unstable();
    bits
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
    /// Whether the mesh has a triangle with these corners.
    pub(super) fn has(&self, image: [[f32; 2]; 3]) -> bool {
        self.known.contains_key(&key(image))
    }

    /// The mesh is complete: forget how to find a triangle by its corners.
    pub(crate) fn close(&mut self) {
        self.known.clear();
    }

    /// Add a triangle to a region: its corners on the image of the program, and the
    /// same corners on the canvas of the region. A triangle that another region has is in
    /// the mesh one time, and a region has a triangle one time: the first place stays.
    pub fn push(&mut self, region: &'static str, image: [[f32; 2]; 3], canvas: [[f32; 2]; 3]) {
        let next = (self.corners.len() / 3) as u32;
        let index = *self.known.entry(key(image)).or_insert(next);
        let mut canvas = canvas;
        if index == next {
            self.corners.extend(image);
        } else {
            // The canvas places in the order of the corners that the mesh has.
            let at = index as usize * 3;
            let bits = |corner: [f32; 2]| corner.map(f32::to_bits);
            canvas = [0, 1, 2].map(|corner| {
                let place = image
                    .iter()
                    .position(|own| bits(*own) == bits(self.corners[at + corner]))
                    .expect("the same corners");
                canvas[place]
            });
        }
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
        // A new triangle cannot already belong to this region. Most triangles
        // in a disjoint atlas take this path.
        if index == next
            || !self.regions[at]
                .triangles
                .iter()
                .rev()
                .any(|(known, _)| *known == index)
        {
            self.regions[at].triangles.push((index, canvas));
        }
    }

    /// Add each triangle of another mesh, in its regions.
    pub fn extend(&mut self, other: Self) {
        for region in other.regions {
            for (index, canvas) in region.triangles {
                let at = index as usize * 3;
                let image = [0, 1, 2].map(|corner| other.corners[at + corner]);
                self.push(region.name, image, canvas);
            }
        }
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
    /// The strip is the mirror image of a strip of the other side on the same loop: its
    /// quads are cut along the other diagonal, so both sides show the same paint.
    pub(super) mirrored: bool,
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
                let cut = if self.mirrored {
                    [[1, 2, 3], [1, 3, 0]]
                } else {
                    [[0, 1, 2], [0, 2, 3]]
                };
                for triangle in cut {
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

/// The polygons around one vertex of an island, in rings: the first ring is the polygons
/// that have the vertex, and each next ring has the polygons that have a vertex of the
/// ring before.
pub(super) struct Patch {
    /// The middle of the patch on the image of the program, in pixels.
    pub(super) centre: Vec2,
    /// The number of rings.
    pub(super) count: usize,
    /// The ring of each texture coordinate of the patch: 0 for the centre, 1 for the
    /// corners of the first polygons, and so on.
    pub(super) ring: BTreeMap<u32, usize>,
    /// The polygons of the patch, by index.
    pub(super) polygons: Vec<usize>,
}

impl Patch {
    /// The `count` rings of polygons around the texture coordinate `centre` of the island
    /// with the index `island` among the islands of the model. `place` gives the place of
    /// a texture coordinate on the image of the program, in pixels.
    pub(super) fn of(
        model: &BaseModel,
        found: &Islands,
        island: usize,
        centre: u32,
        count: usize,
        place: impl Fn(u32) -> Vec2,
    ) -> Self {
        let mut ring = BTreeMap::from([(centre, 0)]);
        let mut polygons = Vec::new();
        let mut left: Vec<usize> = (0..model.polygons.len())
            .filter(|index| found.of_polygon[*index] == island)
            .collect();
        for step in 1..=count {
            // The polygons of a ring are decided before the vertices that they add: a
            // vertex has the first ring that reaches it.
            let (reached, rest): (Vec<usize>, Vec<usize>) = left.into_iter().partition(|index| {
                model.polygons[*index]
                    .corners
                    .iter()
                    .any(|corner| ring.get(&corner.uv) == Some(&(step - 1)))
            });
            left = rest;
            for index in reached {
                for corner in &model.polygons[index].corners {
                    ring.entry(corner.uv).or_insert(step);
                }
                polygons.push(index);
            }
        }
        Self {
            centre: place(centre),
            count,
            ring,
            polygons,
        }
    }

    /// Add the triangles of the patch to a mesh, as a region whose canvas is a disc: the
    /// centre is in the middle of the canvas, the last ring is at its edge, and a corner is
    /// at the direction of its vertex from the centre, turned so that `tip` points to the
    /// right edge of the canvas. `place` gives the place of a texture coordinate on the canvas
    /// of the right side, in pixels: the left side has the mirror image.
    pub(super) fn add(
        &self,
        mesh: &mut RegionMesh,
        name: &'static str,
        model: &BaseModel,
        tip: Vec2,
        place: impl Fn(u32) -> Vec2,
    ) {
        // The turn that puts `tip` on the x axis, with products and sums only: they give
        // the same result on each platform.
        let turn = |at: Vec2| Vec2::new(at.dot(tip), tip.perp_dot(at));
        let local = |uv: u32| {
            let away = turn(place(uv) - self.centre);
            let ring = self.ring[&uv] as f32 / self.count as f32;
            let at = if ring == 0.0 || away == Vec2::ZERO {
                Vec2::ZERO
            } else {
                away.normalize() * ring * 0.5
            };
            [0.5 + at.x, 0.5 + at.y]
        };
        for index in &self.polygons {
            let corners = &model.polygons[*index].corners;
            for corner in 1..corners.len() - 1 {
                let triangle = [corners[0].uv, corners[corner].uv, corners[corner + 1].uv];
                mesh.push(
                    name,
                    triangle.map(|uv| point(model, uv).to_array()),
                    triangle.map(local),
                );
            }
        }
    }
}

/// The texture coordinate of the island that is the nearest to a point on the image of
/// the program, in pixels.
pub(super) fn nearest(
    model: &BaseModel,
    found: &Islands,
    island: usize,
    at: Vec2,
    place: impl Fn(u32) -> Vec2,
) -> Option<u32> {
    model
        .polygons
        .iter()
        .zip(&found.of_polygon)
        .filter(|(_, of)| **of == island)
        .flat_map(|(polygon, _)| &polygon.corners)
        .map(|corner| corner.uv)
        .min_by(|a, b| place(*a).distance(at).total_cmp(&place(*b).distance(at)))
}

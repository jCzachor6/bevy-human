//! The parts of the head that have a larger island of their own in the skin image: the
//! lips and the eyelids. One part is the grids of polygon rings around its openings in
//! the head island, and a new place in the skin image for each corner of those grids.

use super::{
    ISLANDS, Islands, SIZE, eyes, islands, lips, matched,
    mesh::{Grid, between},
};
use crate::{Vec2, geometry::BaseModel};
use std::collections::BTreeMap;

/// The island of the head in the table.
pub(super) const HEAD: usize = 1;

/// Texture coordinates with their new places in the skin image, in pixels.
pub(super) type Moved = Vec<(u32, Vec2)>;

/// One part that moves out of the head island.
pub(super) struct Part {
    /// The number of islands that a model has before the part moves.
    pub(super) before: usize,
    /// The grids of polygon rings around the openings of the part, in the head island.
    pub(super) grids: fn(&BaseModel, &Islands, usize) -> Result<Vec<Grid>, String>,
    /// The new place in the skin image, in pixels, of the corner at one ring and place of
    /// the first grid and of its twin in each other grid, by texture coordinate. `None`
    /// when a corner does not fit on its canvas.
    pub(super) moved: fn(&BaseModel, &[Grid], usize, usize) -> Option<Moved>,
    /// The number of polygons of the part.
    pub(super) polygons: usize,
}

/// The parts, in the order in which they move: the eyelids are found among the islands
/// with the lips.
pub(super) const PARTS: [Part; 2] = [lips::PART, eyes::PART];

/// Move one part of a model with the texture layout of `hm08` to its larger islands.
/// Returns false, and changes nothing, for each other model: also for a model that has
/// the islands.
pub(super) fn enlarge(model: &mut BaseModel, part: &Part) -> bool {
    let found = islands(model);
    let Ok(table) = matched(&found, &ISLANDS[..part.before]) else {
        return false;
    };
    let Some(head) = table.iter().position(|index| *index == HEAD) else {
        return false;
    };
    let Ok(grids) = (part.grids)(model, &found, head) else {
        return false;
    };
    let mut moved: BTreeMap<u32, u32> = BTreeMap::new();
    let mut added = Vec::new();
    for ring in 0..grids[0].len() {
        for place in 0..grids[0][ring].len() {
            let Some(places) = (part.moved)(model, &grids, ring, place) else {
                return false;
            };
            for (uv, image) in places {
                moved.insert(uv, (model.uvs.len() + added.len()) as u32);
                added.push(image / SIZE as f32);
            }
        }
    }
    let polygons: Vec<usize> = grids
        .iter()
        .flat_map(|grid| between(model, &found, head, grid))
        .collect();
    if polygons.len() != part.polygons {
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

//! The parts of the head that have a larger island of their own in the skin image: the
//! lips and the eyelids. The canvas of a part shows a window of the canvas of the head,
//! at a larger size. One part is the grids of polygon rings around its openings in the
//! head island, and a new place in the skin image for each corner of those grids.

use super::{
    ISLANDS, Islands, Region, SIZE, eyes, islands, lips, matched,
    mesh::{Grid, between},
    side,
};
use crate::{Vec2, geometry::BaseModel};
use std::collections::BTreeMap;

/// The island of the head in the table.
pub(super) const HEAD: usize = 1;

/// Texture coordinates with their new places in the skin image, in pixels.
pub(super) type Moved = Vec<(u32, Vec2)>;

/// The canvas of a part has this number of pixels around its window of the head.
pub(super) const MARGIN: f32 = 4.0;

/// One part that moves out of the head island.
pub(super) struct Part {
    /// The region of the larger canvas.
    pub(super) region: Region,
    /// The window of the canvas of the head: the point of the head canvas at the corner
    /// (`MARGIN`, `MARGIN`) of the canvas of the part, and the number of pixels of the
    /// canvas of the part for one pixel of the head canvas.
    pub(super) corner: Vec2,
    pub(super) zoom: f32,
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

impl Part {
    /// The place on the canvas of the part of a point of the right half of the head
    /// island, in pixels of the skin image.
    pub(super) fn on_canvas(&self, head: Vec2) -> Vec2 {
        Vec2::splat(MARGIN)
            + self.zoom * (side(Region::Head, false).canvas_point(head) - self.corner)
    }

    /// The place on the canvas of the head of a point of the canvas of the part.
    pub(super) fn on_head(&self, canvas: Vec2) -> Vec2 {
        self.corner + (canvas - Vec2::splat(MARGIN)) / self.zoom
    }
}

/// The part that a region shows, for the region of the lips or of the eyelids.
pub(super) fn part(region: Region) -> Option<&'static Part> {
    PARTS.iter().find(|part| part.region == region)
}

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

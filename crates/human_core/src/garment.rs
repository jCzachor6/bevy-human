//! What the texture coordinates and the images of a garment mean.
//!
//! The tailor writes them; the renderer, the detail levels and the exports read them. A garment
//! has one set of texture coordinates. The whole part of `v` selects a tile:
//!
//! - 0 is the sheet of the garment: the pattern with all its panels, painted by its program.
//! - 1 to 63 are the trims, which all garments share: strips such as an embroidered border or a
//!   stitched edge. `u` counts repeats along the strip and the fraction of `v` runs across it.
//! - 64 to 66 have no image: a plain surface of the first, second or third fabric, such as a
//!   buckle or a strap. `u` and the fraction of `v` are meters.
use glam::Vec2;

/// The length of a trim image, in meters.
pub const TRIM_LENGTH: f32 = 0.32;
/// The width of a trim image, in meters.
pub const TRIM_WIDTH: f32 = 0.04;
const FIRST_TRIM: u32 = 1;
const FIRST_PLAIN: u32 = 64;
/// The largest number of trims.
pub const TRIMS: u32 = FIRST_PLAIN - FIRST_TRIM;
/// A garment has a first, a second and a third fabric, each with its own dye.
pub const SLOTS: usize = 3;

/// The image under a texture coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tile {
    Sheet,
    Trim(u32),
    Plain(u32),
}

impl Tile {
    pub fn of(uv: Vec2) -> Self {
        match uv.y.max(0.) as u32 {
            0 => Self::Sheet,
            v if v < FIRST_PLAIN => Self::Trim(v - FIRST_TRIM),
            v => Self::Plain((v - FIRST_PLAIN).min(SLOTS as u32 - 1)),
        }
    }

    /// The texture coordinate of a place. `at` is a part of the sheet, or meters along and
    /// across a trim or a plain surface.
    pub fn uv(self, at: Vec2) -> Vec2 {
        // Keep a little away from the next tile.
        let inside = |v: f32| v.clamp(1e-3, 0.999);
        match self {
            Self::Sheet => Vec2::new(at.x, inside(at.y)),
            Self::Trim(k) => Vec2::new(
                at.x / TRIM_LENGTH,
                (FIRST_TRIM + k) as f32 + inside(at.y / TRIM_WIDTH),
            ),
            Self::Plain(k) => Vec2::new(at.x, (FIRST_PLAIN + k) as f32 + inside(at.y)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_coordinate_keeps_its_tile_at_both_ends() {
        for tile in [Tile::Sheet, Tile::Trim(0), Tile::Trim(62), Tile::Plain(2)] {
            for y in [0., 0.02, 1.] {
                assert_eq!(Tile::of(tile.uv(Vec2::new(0.7, y))), tile, "{y}");
            }
        }
        let uv = Tile::Trim(2).uv(Vec2::new(0.64, 0.01));
        assert!((uv - Vec2::new(2., 3.25)).length() < 1e-5);
    }
}

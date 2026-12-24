//! What the texture coordinates and the images of a garment mean.
//!
//! The tailor writes them; the renderer, the detail levels and the exports read them. A garment
//! has one set of texture coordinates. The whole part of `v` selects a tile:
//!
//! - 0 is the sheet of the garment: the pattern with all its panels, painted by its program.
//!   `u` repeats. The other half of a mirrored panel lies one sheet further, so that the tiles
//!   over it differ.
//! - 1 to 63 are the trims, which all garments share: strips such as an embroidered border or a
//!   stitched edge. `u` counts repeats along the strip and the fraction of `v` runs across it.
//! - 64 to 66 have no image: a plain surface of the first, second or third fabric, such as a
//!   buckle or a strap. `u` and the fraction of `v` are meters.
use crate::{face::parse_color, recipe::GarmentInputs};
use glam::Vec2;
use serde::{Deserialize, Serialize};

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

/// One of the fabrics of a garment: its dye, and a tile that repeats over the surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GarmentFabric {
    /// The dye, as an sRGB color.
    pub dye: [f32; 3],
    /// The package path of the tile: the slopes of its relief in red and green, its brightness
    /// in blue and its roughness in alpha.
    pub tile: String,
    /// The size of the tile in meters.
    pub size: f32,
    /// The glow of loose fibers against the light, from 0 to 1.
    pub sheen: f32,
    pub metallic: f32,
    /// The strength of the relief of the tile.
    pub relief: f32,
    /// How much the fabric creases, from 0 to 1.
    pub crease: f32,
    /// The color that the fabric wears to, as an sRGB color.
    pub worn: [f32; 3],
    /// How much the roughness changes where the fabric is worn.
    pub polish: f32,
}

/// The images and the values of a garment, beside its color image and its relief image.
///
/// The color image holds data, not a color: the brightness in red, the parts of the second
/// and the third fabric in green and blue, and the coverage in alpha. The relief image holds
/// the slopes in red and green, the occlusion in blue, and in alpha where the garment wears
/// (above 0.5) and where it gets dirty (below 0.5). The trims have the same two images.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GarmentMaterial {
    /// One to three fabrics.
    pub fabrics: Vec<GarmentFabric>,
    /// The size of the sheet in meters.
    pub sheet: [f32; 2],
    /// The package paths of the two images with all trims, one strip above the other.
    pub trims: [String; 2],
    /// The package path of a tile with clouds, streaks and spots, which breaks up wear and dirt.
    pub grime: String,
    /// The package path of a tile with creases: slopes in red and green, brightness in blue and
    /// occlusion in alpha.
    pub crumple: String,
    pub wear: f32,
    pub dirt: f32,
}

/// The size of the grime tile in meters.
pub const GRIME_SIZE: f32 = 0.6;
/// The size of the tile with creases in meters.
pub const CRUMPLE_SIZE: f32 = 1.0;

impl GarmentMaterial {
    /// Check the values, not the paths.
    pub fn is_valid(&self) -> bool {
        let part = |v: f32| (0.0..=1.0).contains(&v);
        (1..=SLOTS).contains(&self.fabrics.len())
            && self.sheet.iter().all(|v| (0.001..=20.0).contains(v))
            && part(self.wear)
            && part(self.dirt)
            && self.fabrics.iter().all(|f| {
                f.dye.iter().chain(&f.worn).all(|v| part(*v))
                    && (0.001..=4.0).contains(&f.size)
                    && part(f.sheen)
                    && part(f.metallic)
                    && (0.0..=4.0).contains(&f.relief)
                    && part(f.crease)
                    && (-1.0..=1.0).contains(&f.polish)
            })
    }

    /// The package paths of all images that garments share.
    pub fn shared(&self) -> impl Iterator<Item = &String> {
        self.fabrics
            .iter()
            .map(|f| &f.tile)
            .chain(&self.trims)
            .chain([&self.grime, &self.crumple])
    }

    /// The values of one actor. A missing fabric has the values of the first one.
    pub fn look(&self, inputs: &GarmentInputs) -> GarmentLook {
        let dyes = inputs.dyes();
        GarmentLook {
            dyes: std::array::from_fn(|k| {
                dyes[k]
                    .1
                    .and_then(parse_color)
                    .map(|c| c.map(|v| f32::from(v) / 255.))
                    .unwrap_or(self.fabric(k).dye)
            }),
            wear: inputs.wear.map_or(self.wear, |v| v as f32),
            dirt: inputs.dirt.map_or(self.dirt, |v| v as f32),
        }
    }

    pub fn fabric(&self, slot: usize) -> &GarmentFabric {
        self.fabrics.get(slot).unwrap_or(&self.fabrics[0])
    }
}

/// The values of a garment on one actor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GarmentLook {
    /// The dyes of the three fabrics, as sRGB colors.
    pub dyes: [[f32; 3]; SLOTS],
    pub wear: f32,
    pub dirt: f32,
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

    #[test]
    fn a_look_takes_the_values_of_the_recipe_and_then_those_of_the_garment() {
        let fabric = GarmentFabric {
            dye: [0.4, 0.3, 0.2],
            tile: "textures/a.png".into(),
            size: 0.1,
            sheen: 0.,
            metallic: 0.,
            relief: 1.,
            crease: 0.5,
            worn: [1.; 3],
            polish: 0.,
        };
        let material = GarmentMaterial {
            fabrics: vec![fabric.clone()],
            sheet: [1., 1.],
            trims: ["textures/b.png".into(), "textures/c.png".into()],
            grime: "textures/d.png".into(),
            crumple: "textures/e.png".into(),
            wear: 0.25,
            dirt: 0.5,
        };
        assert!(material.is_valid());
        let look = material.look(&GarmentInputs {
            secondary: Some("#ff0080".into()),
            dirt: Some(0.0),
            ..Default::default()
        });
        assert_eq!(look.dyes[0], fabric.dye);
        assert_eq!(look.dyes[1], [1., 0., 128. / 255.]);
        assert_eq!(look.dyes[2], fabric.dye);
        assert_eq!((look.wear, look.dirt), (0.25, 0.));
        let mut broken = material.clone();
        broken.fabrics[0].size = 0.;
        assert!(!broken.is_valid());
        assert_eq!(material.shared().count(), 5);
    }
}

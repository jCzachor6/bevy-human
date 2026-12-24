//! The relief that all humans share: the tiles of the pores and the fine lines, which the shader
//! of the skin repeats over the body, and the lines of an expression, which it lays over a face.

use super::Runner;
use crate::{MapKind, PaintJob, run};
use human_core::{
    ContentDigest, ErrorCode, HumanError, HumanResult,
    skin::{RELIEF, expression::EXPRESSION},
};
use std::sync::{Arc, Mutex, PoisonError};

/// One image of relief with all its smaller levels. A tile repeats at its edges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReliefTile {
    /// The pixels along an edge of the first level: a power of two.
    pub edge: u32,
    pub levels: u32,
    /// RGBA8 rows of each level, the largest first. Red and green: the mean direction of the
    /// surface, x to the right and y up as in a normal image. Blue: the mean height. Alpha:
    /// the slopes that this level has lost against the first one, as twice the root of their
    /// mean square. A renderer gives them back as roughness, so a surface far away keeps the
    /// width of its highlights.
    pub pixels: Vec<u8>,
}

/// The pixels along an edge of a tile.
const EDGE: u32 = 1024;

static TILES: Mutex<Option<Arc<[ReliefTile; 3]>>> = Mutex::new(None);

/// The tile of the pores, the tile of the fine lines, and the lines of an expression (see
/// `human_core::skin::expression`). The first call paints them, which takes about a second. All
/// humans share them.
pub fn relief() -> HumanResult<Arc<[ReliefTile; 3]>> {
    let mut tiles = TILES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(tiles) = &*tiles {
        return Ok(tiles.clone());
    }
    let [pores, furrows, swell] = RELIEF;
    let [pores, furrows, swell, lines] = std::thread::scope(|scope| {
        [pores, furrows, swell, EXPRESSION]
            .map(|program| scope.spawn(move || texels(program, &run)))
            .map(|painted| {
                painted
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
    });
    let swell = swell?;
    let painted = Arc::new([
        tile(&pores?, &swell),
        tile(&furrows?, &swell),
        tile(&lines?, &[]),
    ]);
    *tiles = Some(painted.clone());
    Ok(painted)
}

/// The slope to the right, the slope up and the height of each texel that a program paints.
fn texels((name, program): (&str, &[u8]), runner: Runner<'_>) -> HumanResult<Vec<[f32; 3]>> {
    let job = PaintJob {
        name,
        program,
        digest: ContentDigest::of(program),
        seed: 0,
        inputs: &[],
        mesh: None,
        size: Some((EDGE, EDGE)),
    };
    let painted = runner(&job).map_err(|failure| failure.at("/skin", name))?;
    let size = (painted.width, painted.height);
    let Some(normal) = painted.normal.as_ref().filter(|_| size == (EDGE, EDGE)) else {
        return Err(HumanError::new(
            ErrorCode::HumanInfrastructure,
            "/skin",
            format!("the program {name} paints no relief"),
        ));
    };
    let height = painted.maps.iter().find(|(kind, _)| *kind == MapKind::Ao);
    let height = height.map(|(_, height)| height.as_chunks::<4>().0);
    let directions = normal.as_chunks::<4>().0.iter().enumerate();
    Ok(directions
        .map(|(index, normal)| {
            let [x, y, z] = [0, 1, 2].map(|i| f32::from(normal[i]) / 127.5 - 1.0);
            let height = height.map_or(255, |height| height[index][0]);
            [x / z.max(0.1), y / z.max(0.1), f32::from(height) / 255.0]
        })
        .collect())
}

/// One tile with the slow bumps in it, if it has some: the slopes of the two add up.
fn tile(own: &[[f32; 3]], swell: &[[f32; 3]]) -> ReliefTile {
    let first = own
        .iter()
        .zip(swell.iter().chain(std::iter::repeat(&[0.0; 3])))
        .map(|([x, y, height], [across, up, _])| {
            let (x, y) = (x + across, y + up);
            [x, y, *height, x * x + y * y]
        })
        .collect();
    levels(EDGE as usize, first)
}

/// Encode the texels of the first level (slope x, slope y, height, square of the slope) and
/// the means of each smaller level.
fn levels(edge: usize, mut texels: Vec<[f32; 4]>) -> ReliefTile {
    let mut pixels = Vec::with_capacity(edge * edge * 16 / 3);
    let mut size = edge;
    let mut count = 0;
    loop {
        count += 1;
        for [x, y, height, square] in &texels {
            let length = (1.0 + x * x + y * y).sqrt();
            let lost = (square - x * x - y * y).max(0.0).sqrt();
            let signed = |v: f32| ((v / length * 0.5 + 0.5) * 255.0).round() as u8;
            let part = |v: f32| (v.min(1.0) * 255.0).round() as u8;
            pixels.extend([signed(*x), signed(*y), part(*height), part(lost * 2.0)]);
        }
        if size == 1 {
            break;
        }
        let half = size / 2;
        texels = (0..half * half)
            .map(|i| {
                let at = i / half * 2 * size + i % half * 2;
                let four = [at, at + 1, at + size, at + size + 1].map(|at| texels[at]);
                std::array::from_fn(|c| four.iter().map(|t| t[c]).sum::<f32>() * 0.25)
            })
            .collect();
        size = half;
    }
    ReliefTile {
        edge: edge as u32,
        levels: count,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ridge that fills a pixel has slopes that cancel in the next level. They come back as
    /// lost slopes, so the light on it does not change.
    #[test]
    fn slopes_that_cancel_are_lost_slopes_of_the_smaller_level() {
        let ridge = [[0.25, 0.0, 0.5, 0.0625], [-0.25, 0.0, 0.5, 0.0625]];
        let tile = levels(2, vec![ridge[0], ridge[1], ridge[0], ridge[1]]);
        assert_eq!((tile.edge, tile.levels, tile.pixels.len()), (2, 2, 20));
        // The first level has lost nothing. The last one is flat and has lost all.
        assert_eq!(tile.pixels[3], 0);
        assert_eq!(tile.pixels[16..], [128, 128, 128, 128]);
    }

    #[cfg(feature = "ips")]
    #[test]
    fn the_tiles_go_on_over_their_edges() {
        for tile in &relief().unwrap()[..2] {
            let edge = tile.edge as usize;
            let pixel = |x: usize, y: usize| &tile.pixels[(y * edge + x) * 4..][..3];
            let step = |a: &[u8], b: &[u8]| -> f32 {
                let sum: u32 = a
                    .iter()
                    .zip(b)
                    .map(|(a, b)| u32::from(a.abs_diff(*b)))
                    .sum();
                sum as f32
            };
            let mean =
                |pairs: &dyn Fn(usize) -> f32| (0..edge).map(pairs).sum::<f32>() / edge as f32;
            let across = mean(&|y| step(pixel(edge - 1, y), pixel(0, y)));
            let down = mean(&|x| step(pixel(x, edge - 1), pixel(x, 0)));
            let inside = mean(&|y| step(pixel(edge / 2 - 1, y), pixel(edge / 2, y)));
            assert!(
                across < 1.5 * inside && down < 1.5 * inside,
                "{across} {down} {inside}"
            );
        }
        // They are painted one time.
        assert!(Arc::ptr_eq(&relief().unwrap(), &relief().unwrap()));
    }
}

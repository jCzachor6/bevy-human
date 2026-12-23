//! The tiles of fine relief that the shader of the skin repeats over the body.

use super::Runner;
use crate::{MapKind, PaintJob, run};
use human_core::{ContentDigest, ErrorCode, HumanError, HumanResult, skin::RELIEF};
use std::sync::{Arc, Mutex, PoisonError};

/// One tile with all its smaller levels. It repeats at its edges.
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

static TILES: Mutex<Option<Arc<[ReliefTile; 2]>>> = Mutex::new(None);

/// The tile of the pores and the tile of the fine lines. The first call paints them, which
/// takes about a second. All humans share them.
pub fn relief() -> HumanResult<Arc<[ReliefTile; 2]>> {
    let mut tiles = TILES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(tiles) = &*tiles {
        return Ok(tiles.clone());
    }
    let [pores, furrows] = RELIEF;
    let (pores, furrows) = std::thread::scope(|scope| {
        let other = scope.spawn(|| tile(furrows, &run));
        (tile(pores, &run), other.join())
    });
    let furrows = furrows.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    let painted = Arc::new([pores?, furrows]);
    *tiles = Some(painted.clone());
    Ok(painted)
}

/// The tiles when `relief` has painted them already. It does not wait.
pub fn painted_relief() -> Option<Arc<[ReliefTile; 2]>> {
    TILES.try_lock().ok()?.clone()
}

fn tile((name, program): (&str, &[u8]), runner: Runner<'_>) -> HumanResult<ReliefTile> {
    let job = PaintJob {
        name,
        program,
        digest: ContentDigest::of(program),
        seed: 0,
        inputs: &[],
        mesh: None,
        size: None,
    };
    let painted = runner(&job).map_err(|failure| failure.at("/skin", name))?;
    let height = painted.maps.iter().find(|(kind, _)| *kind == MapKind::Ao);
    let edge = painted.width;
    let (Some(normal), Some((_, height)), true) = (
        &painted.normal,
        height,
        edge == painted.height && edge.is_power_of_two(),
    ) else {
        return Err(HumanError::new(
            ErrorCode::HumanInfrastructure,
            "/skin",
            format!("the program {name} paints no relief tile"),
        ));
    };
    let first = normal
        .as_chunks::<4>()
        .0
        .iter()
        .zip(height.as_chunks::<4>().0)
        .map(|(normal, height)| {
            let [x, y, z] = [0, 1, 2].map(|i| f32::from(normal[i]) / 127.5 - 1.0);
            let slope = [x / z.max(0.1), y / z.max(0.1)];
            let square = slope[0] * slope[0] + slope[1] * slope[1];
            [slope[0], slope[1], f32::from(height[0]) / 255.0, square]
        })
        .collect();
    Ok(levels(edge as usize, first))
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
        for tile in relief().unwrap().iter() {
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
        assert!(painted_relief().is_some());
    }
}

//! The smaller levels of an RGBA8 image.
use super::{Content, share};
use bevy::prelude::Image;
use std::sync::OnceLock;

/// Where a level lies in the data of its image, and its size.
struct Place {
    start: usize,
    width: usize,
    height: usize,
}

/// Add each smaller level of an RGBA8 image after its pixels: a level has half the
/// width and half the height of the level before it, and each of its pixels is the mean
/// of four pixels. A renderer that draws the image small reads a small level, so fine
/// detail does not flicker.
///
/// Colour uses linear light for the mean, and the coverage of each pixel as its weight: the
/// transparent background does not come into the edges of a strand. The mean of directions
/// gets the length 1 again. A texel without a highlight takes the direction of its neighbors.
pub(in crate::surfaces) fn add_levels(image: &mut Image, content: Content, threads: usize) {
    let (mut width, mut height) = (image.width() as usize, image.height() as usize);
    let Some(mut data) = image.data.take() else {
        return;
    };
    data.truncate(width * height * 4);
    data.reserve_exact(data.len() / 3 + 64);
    let place = |start, width, height| Place {
        start,
        width,
        height,
    };
    let mut places = vec![place(0, width, height)];
    let mut start = 0;
    while width > 1 || height > 1 {
        let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
        let level = data.len();
        data.resize(level + next_width * next_height * 4, 0);
        let (source, target) = data.split_at_mut(level);
        let source = &source[start..];
        const ROWS: usize = 16;
        let jobs = target.chunks_mut(next_width * 4 * ROWS).enumerate();
        // A few small rows are done before another thread is awake.
        let threads = if next_height > ROWS { threads } else { 1 };
        share(threads, jobs.collect(), |(job, rows)| {
            for (i, row) in rows.chunks_mut(next_width * 4).enumerate() {
                let y = job * ROWS + i;
                // A level with one row or one column takes the mean of two pixels.
                let lines = [y * 2, (y * 2 + 1).min(height - 1)]
                    .map(|y| &source[y * width * 4..][..width * 4]);
                reduce(lines, content, row);
            }
        });
        start = level;
        (width, height) = (next_width, next_height);
        places.push(place(start, width, height));
    }
    if content == Content::Flow {
        fill(&mut data, &places);
    }
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = places.len() as u32;
}

/// Give the texels without a highlight the direction of the level above them. A shader
/// normalizes the direction before it asks for the strength. Between two texels without a
/// direction it could find the length 0, and draw a black dot.
fn fill(data: &mut [u8], places: &[Place]) {
    if let Some(last) = places.last()
        && data[last.start + 2] == 0
    {
        data[last.start..][..2].copy_from_slice(&[255, 128]);
    }
    for pair in places.windows(2).rev() {
        let [own, above] = pair else { continue };
        let (level, smaller) = data.split_at_mut(above.start);
        let rows = level[own.start..].chunks_mut(own.width * 4);
        for (y, row) in rows.enumerate() {
            let line = (y / 2).min(above.height - 1) * above.width;
            for (x, texel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if texel[2] == 0 {
                    let at = (line + (x / 2).min(above.width - 1)) * 4;
                    texel[..2].copy_from_slice(&smaller[at..at + 2]);
                }
            }
        }
    }
}

/// Make a row from two rows of the level before.
fn reduce(lines: [&[u8]; 2], content: Content, row: &mut [u8]) {
    let lines = lines.map(|line| line.as_chunks::<4>().0);
    let last = lines[0].len() - 1;
    let (to_linear, to_srgb) = tables();
    for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (a, b) = (x * 2, (x * 2 + 1).min(last));
        let four = [&lines[0][a], &lines[0][b], &lines[1][a], &lines[1][b]];
        let sum = |c: usize| four.iter().map(|p| u32::from(p[c])).sum::<u32>();
        match content {
            Content::Color => {
                let coverage = sum(3);
                let part = 1.0 / coverage as f32;
                for (c, out) in out.iter_mut().take(3).enumerate() {
                    let linear = four.map(|p| to_linear[usize::from(p[c])]);
                    let mean = if coverage > 0 && coverage < 4 * 255 {
                        let mut mean = 0.0;
                        for (value, p) in linear.iter().zip(four) {
                            mean += value * f32::from(p[3]);
                        }
                        mean * part
                    } else {
                        (linear[0] + linear[1] + linear[2] + linear[3]) * 0.25
                    };
                    *out = to_srgb[((mean * 4095.0 + 0.5) as usize).min(4095)];
                }
                out[3] = ((coverage + 2) / 4) as u8;
            }
            Content::Normal => {
                let mean = [0, 1, 2].map(|c| sum(c) as f32 - 4.0 * 127.5);
                let length = (mean[0] * mean[0] + mean[1] * mean[1] + mean[2] * mean[2]).sqrt();
                let unit = if length > 1.0 { 127.5 / length } else { 0.0 };
                for (out, mean) in out.iter_mut().zip(mean) {
                    *out = (mean * unit + 128.0) as u8;
                }
                out[3] = 255;
            }
            Content::Flow => {
                let strength = sum(2);
                let mut mean = [0.0f32; 2];
                for p in four {
                    for (mean, v) in mean.iter_mut().zip(p) {
                        *mean += (f32::from(*v) - 127.5) * f32::from(p[2]);
                    }
                }
                let length = (mean[0] * mean[0] + mean[1] * mean[1]).sqrt();
                // Opposite directions leave none: take one of them.
                let [x, y] = if length > 1.0 {
                    mean.map(|v| (v * (127.5 / length) + 128.0) as u8)
                } else {
                    [four[0][0], four[0][1]]
                };
                *out = [x, y, ((strength + 2) / 4) as u8, 255];
            }
            Content::Data | Content::Single => {
                for (c, out) in out.iter_mut().enumerate() {
                    *out = ((sum(c) + 2) / 4) as u8;
                }
            }
        }
    }
}

/// The tables for the mean of sRGB values: each byte as a linear value, and 4096 steps
/// of a linear value as bytes.
pub(in crate::surfaces) fn tables() -> &'static ([f32; 256], Vec<u8>) {
    static TABLES: OnceLock<([f32; 256], Vec<u8>)> = OnceLock::new();
    TABLES.get_or_init(|| {
        let to_linear = std::array::from_fn(|byte| {
            let value = byte as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        let to_srgb = (0..4096)
            .map(|step| {
                let value = step as f32 / 4095.0;
                let encoded = if value <= 0.003_130_8 {
                    value * 12.92
                } else {
                    1.055 * value.powf(1.0 / 2.4) - 0.055
                };
                (encoded * 255.0 + 0.5) as u8
            })
            .collect();
        (to_linear, to_srgb)
    })
}

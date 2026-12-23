//! Block compression of the painted and the packaged images: a quarter of the memory on the
//! GPU, and less traffic when a view reads them.
//!
//! The encoder runs on the threads that paint. It has no tables of the format in assets and
//! gives the same bytes on each machine: all its decisions are sums, products and roots of
//! `f32` and integers. [`Blocks`] names the formats of a device, [`Content`] what an image
//! holds. A device without block formats keeps RGBA8.
mod astc;
mod bc4;
mod bc7;
mod eac;
mod mips;

use super::error;
use bevy::{
    image::{CompressedImageFormatSupport, CompressedImageFormats},
    prelude::*,
    render::render_resource::{AstcBlock, AstcChannel, TextureFormat},
};
use human_core::HumanResult;
pub(super) use mips::{add_levels, tables};
use std::sync::Mutex;

/// The block formats that a device can sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Blocks {
    /// No common format: the images stay RGBA8.
    #[default]
    None,
    /// BC7, BC5 and BC4, as on desktops.
    Bc,
    /// ASTC and EAC, as on phones.
    Astc,
}

/// What the channels of an image hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Content {
    /// Colour in the sRGB space, with coverage or other data in alpha.
    Color,
    /// Linear values without a relation to each other.
    Data,
    /// The direction of stretched highlights in red and green, and their strength in blue.
    Flow,
    /// The direction of a surface: x and y in red and green. A shader finds z.
    Normal,
    /// One value, in red.
    Single,
}

impl Blocks {
    /// The formats of the device that draws a world.
    pub fn of_device(world: &World) -> Self {
        let formats = world.get_resource::<CompressedImageFormatSupport>();
        formats.map_or(Self::None, |formats| Self::of(formats.0))
    }

    pub fn of(formats: CompressedImageFormats) -> Self {
        if formats.contains(CompressedImageFormats::BC) {
            Self::Bc
        } else if formats.contains(CompressedImageFormats::ASTC_LDR | CompressedImageFormats::ETC2)
        {
            Self::Astc
        } else {
            Self::None
        }
    }

    pub fn format(self, content: Content) -> TextureFormat {
        let astc = |channel| TextureFormat::Astc {
            block: AstcBlock::B4x4,
            channel,
        };
        match (self, content) {
            (Self::None, Content::Color) => TextureFormat::Rgba8UnormSrgb,
            (Self::None, _) => TextureFormat::Rgba8Unorm,
            (Self::Bc, Content::Color) => TextureFormat::Bc7RgbaUnormSrgb,
            (Self::Bc, Content::Data | Content::Flow) => TextureFormat::Bc7RgbaUnorm,
            (Self::Bc, Content::Normal) => TextureFormat::Bc5RgUnorm,
            (Self::Bc, Content::Single) => TextureFormat::Bc4RUnorm,
            (Self::Astc, Content::Color) => astc(AstcChannel::UnormSrgb),
            (Self::Astc, Content::Data | Content::Flow) => astc(AstcChannel::Unorm),
            (Self::Astc, Content::Normal) => TextureFormat::EacRg11Unorm,
            (Self::Astc, Content::Single) => TextureFormat::EacR11Unorm,
        }
    }
}

/// The values of 4 by 4 texels, one list for each channel, so that the compiler can work on
/// several texels at a time.
type Texels = [[i32; 16]; 4];

/// The formats that this module writes and reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    Bc7,
    Bc5,
    Bc4,
    Astc,
    EacRg,
    EacR,
}

impl Codec {
    fn of(format: TextureFormat) -> Option<Self> {
        Some(match format {
            TextureFormat::Bc7RgbaUnorm | TextureFormat::Bc7RgbaUnormSrgb => Self::Bc7,
            TextureFormat::Bc5RgUnorm => Self::Bc5,
            TextureFormat::Bc4RUnorm => Self::Bc4,
            TextureFormat::Astc {
                block: AstcBlock::B4x4,
                ..
            } => Self::Astc,
            TextureFormat::EacRg11Unorm => Self::EacRg,
            TextureFormat::EacR11Unorm => Self::EacR,
            _ => return None,
        })
    }

    /// The bytes of a block.
    fn size(self) -> usize {
        match self {
            Self::Bc4 | Self::EacR => 8,
            _ => 16,
        }
    }

    /// `alpha` tells that the alpha of the image is not 255 everywhere.
    fn encode(self, texels: &Texels, alpha: bool, out: &mut [u8]) {
        match self {
            Self::Bc7 => out.copy_from_slice(&bc7::encode(texels, alpha)),
            Self::Astc => out.copy_from_slice(&astc::encode(texels, alpha)),
            Self::Bc4 => out.copy_from_slice(&bc4::encode(&texels[0])),
            Self::EacR => out.copy_from_slice(&eac::encode(&texels[0])),
            Self::Bc5 | Self::EacRg => {
                for (channel, half) in texels.iter().zip(out.as_chunks_mut::<8>().0) {
                    *half = if self == Self::Bc5 {
                        bc4::encode(channel)
                    } else {
                        eac::encode(channel)
                    };
                }
            }
        }
    }

    fn decode(self, block: &[u8]) -> Texels {
        let whole = || block.try_into().expect("a block of 16 bytes");
        let half = |i: usize| block[i * 8..][..8].try_into().expect("a block of 8 bytes");
        let rest = |red, green| [red, green, [0; 16], [255; 16]];
        match self {
            Self::Bc7 => bc7::decode(whole()),
            Self::Astc => astc::decode(whole()),
            Self::Bc4 => rest(bc4::decode(half(0)), [0; 16]),
            Self::EacR => rest(eac::decode(half(0)), [0; 16]),
            Self::Bc5 => rest(bc4::decode(half(0)), bc4::decode(half(1))),
            Self::EacRg => rest(eac::decode(half(0)), eac::decode(half(1))),
        }
    }
}

/// The width and the height of a level.
fn extent(image: &Image, level: u32) -> (usize, usize) {
    let side = |n: u32| (n >> level).max(1) as usize;
    (side(image.width()), side(image.height()))
}

/// The bytes of a level of an image in this format, or `None` for an unknown format.
pub(super) fn level_bytes(image: &Image, level: u32) -> Option<usize> {
    let (width, height) = extent(image, level);
    let layers = image.texture_descriptor.array_layer_count() as usize;
    match image.texture_descriptor.format {
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => {
            Some(width * height * 4 * layers)
        }
        format => {
            let codec = Codec::of(format)?;
            Some(width.div_ceil(4) * height.div_ceil(4) * codec.size() * layers)
        }
    }
}

/// Compress the RGBA8 levels of an image. An image whose sides are no multiples of four, and
/// each image on a device without block formats, stays as it is.
///
/// The image can be an array. Its data has the levels of one layer after another.
pub(crate) fn compress(image: &mut Image, content: Content, blocks: Blocks, threads: usize) {
    let format = blocks.format(content);
    let Some(codec) = Codec::of(format) else {
        return;
    };
    let source = image.texture_descriptor.format;
    let rgba = matches!(
        source,
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb
    );
    let whole = image.width().is_multiple_of(4) && image.height().is_multiple_of(4);
    let Some(pixels) = image.data.take_if(|_| rgba && whole) else {
        return;
    };
    let alpha = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    let levels = image.texture_descriptor.mip_level_count;
    let layers = image.texture_descriptor.array_layer_count();
    let sizes = (0..levels)
        .map(|level| extent(image, level))
        .collect::<Vec<_>>();
    let blocks_of = |(w, h): (usize, usize)| (w.div_ceil(4), h.div_ceil(4));
    let bytes = sizes
        .iter()
        .map(|&size| {
            let (across, down) = blocks_of(size);
            across * down * codec.size()
        })
        .sum::<usize>()
        * layers as usize;
    let mut packed = vec![0; bytes];
    // One list of rows for all levels, so that the threads share the work evenly.
    let mut rows = Vec::new();
    let (mut from, mut left) = (&pixels[..], &mut packed[..]);
    for &(width, height) in sizes.iter().cycle().take(sizes.len() * layers as usize) {
        let (level, after) = from.split_at(width * height * 4);
        from = after;
        let (across, down) = blocks_of((width, height));
        for y in 0..down {
            let (row, after) = left.split_at_mut(across * codec.size());
            left = after;
            rows.push((level, width, height, y, row));
        }
    }
    share(threads, rows, |(level, width, height, y, row)| {
        for (x, block) in row.chunks_mut(codec.size()).enumerate() {
            let texels = read(level, (width, height), (x * 4, y * 4));
            if content == Content::Normal {
                encode_directions(codec, texels, block);
            } else {
                codec.encode(&texels, alpha, block);
            }
        }
    });
    image.data = Some(packed);
    image.texture_descriptor.format = format;
}

/// The texels of a block. Past the edge of a small level the last texels repeat.
fn read(pixels: &[u8], (width, height): (usize, usize), (x, y): (usize, usize)) -> Texels {
    let mut texels = [[0; 16]; 4];
    for i in 0..16 {
        let column = (x + i % 4).min(width - 1);
        let row = (y + i / 4).min(height - 1);
        let at = (row * width + column) * 4;
        for (channel, &value) in texels.iter_mut().zip(&pixels[at..at + 4]) {
            channel[i] = i32::from(value);
        }
    }
    texels
}

/// Store directions that are never longer than 1. A shader takes z from the root of what x and
/// y leave: with a longer direction it would draw a black dot. Filtering cannot lengthen them.
fn encode_directions(codec: Codec, mut texels: Texels, block: &mut [u8]) {
    const LONGEST: f32 = 0.985;
    let longest = |texels: &Texels| {
        let lengths = (0..16).map(|i| {
            let [x, y] = [0, 1].map(|c| texels[c][i] as f32 / 127.5 - 1.0);
            (x * x + y * y).sqrt()
        });
        lengths.fold(0.0, f32::max)
    };
    codec.encode(&texels, false, block);
    if longest(&texels) < 0.9 {
        return;
    }
    loop {
        let most = longest(&codec.decode(block));
        if most <= LONGEST {
            break;
        }
        let scale = LONGEST / most * 0.995;
        for value in texels[..2].iter_mut().flatten() {
            *value = ((*value as f32 - 127.5) * scale + 128.0) as i32;
        }
        codec.encode(&texels, false, block);
    }
}

/// The first level of an image as RGBA8 pixels, for an edit or another image. A normal map gets
/// its z back.
pub(super) fn first_level(image: &Image) -> HumanResult<Vec<u8>> {
    let missing = || error("missing image pixels");
    let bytes = level_bytes(image, 0).ok_or_else(|| error("the image has another format"))?;
    let data = image.data.as_ref().and_then(|data| data.get(..bytes));
    let data = data.ok_or_else(missing)?;
    let format = image.texture_descriptor.format;
    let Some(codec) = Codec::of(format) else {
        return Ok(data.to_vec());
    };
    let normal = matches!(codec, Codec::Bc5 | Codec::EacRg);
    let (width, height) = extent(image, 0);
    let mut pixels = vec![0; width * height * 4];
    let across = width.div_ceil(4);
    for (k, block) in data.chunks(codec.size()).enumerate() {
        let mut texels = codec.decode(block);
        if normal {
            texels[2] = depth(&texels);
        }
        let (x, y) = (k % across * 4, k / across * 4);
        for i in 0..16 {
            let (x, y) = (x + i % 4, y + i / 4);
            if x < width && y < height {
                let at = (y * width + x) * 4;
                for (channel, value) in texels.iter().zip(&mut pixels[at..at + 4]) {
                    *value = channel[i].clamp(0, 255) as u8;
                }
            }
        }
    }
    Ok(pixels)
}

/// The z of each direction, as a byte.
fn depth(texels: &Texels) -> [i32; 16] {
    std::array::from_fn(|i| {
        let [x, y] = [0, 1].map(|c| texels[c][i] as f32 / 127.5 - 1.0);
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        (z * 127.5 + 128.0) as i32
    })
}

/// The threads that may work on one image.
pub(crate) fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(10))
}

/// Do a list of jobs on several threads. Each thread takes the next job when it is free.
fn share<T: Send>(threads: usize, jobs: Vec<T>, work: impl Fn(T) + Sync) {
    let threads = threads.min(jobs.len());
    let jobs = Mutex::new(jobs.into_iter());
    let run = || {
        loop {
            let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).next();
            match job {
                Some(job) => work(job),
                None => break,
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(run);
        }
        run();
    });
}

/// Writes the fields of a block, from the lowest bit on.
#[derive(Default)]
struct Bits {
    value: u128,
    at: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        debug_assert!(bits == 32 || value < 1 << bits, "{value} in {bits} bits");
        self.value |= u128::from(value) << self.at;
        self.at += bits;
    }

    fn block(self) -> [u8; 16] {
        debug_assert_eq!(self.at, 128);
        self.value.to_le_bytes()
    }
}

/// Reads the fields of a block, from the lowest bit on.
struct Fields {
    value: u128,
}

impl Fields {
    fn new(block: &[u8; 16]) -> Self {
        Self {
            value: u128::from_le_bytes(*block),
        }
    }

    fn take(&mut self, bits: u32) -> i32 {
        let value = self.value & ((1 << bits) - 1);
        self.value >>= bits;
        value as i32
    }
}

#[cfg(test)]
mod tests;

//! The fiber atlas as the hair material samples it.
//!
//! Each tile of the atlas becomes one layer of an array, so no level can read across two
//! tiles. An empty texel takes the values of the nearest fiber of its tile, so filtering
//! at the edge of a strand does not read black. Each smaller level weights colour and data
//! by coverage, keeps the share of its tile that filtering shows at or above [`CUTOFF`],
//! and renormalizes the directions.
//!
//! A filtered texel holds many fibers. The mean of their gray ranks is the rank of none of
//! them, so the maps also keep the spread of the ranks. [`gray_share`] turns both into the
//! share of gray fibers, which stays the same at every level.
use crate::{FiberAtlas, FiberMap};
use human_core::{ContentDigest, Vec2};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, Weak},
};

/// The coverage at which every pass of the hair material keeps a texel: colour, depth
/// and shadow.
pub const CUTOFF: f32 = 0.5;

/// The texels across the smallest level. Fewer cannot tell a thin lock from a dense one.
const SMALLEST: u32 = 4;

/// The images of a fiber atlas, ready to upload. Each image is an array with one layer for
/// each tile, in the order of the tiles. A layer holds its levels one after another, each
/// as RGBA8 rows from the top; a level has half the width and height of the level before.
#[derive(Clone, Debug, PartialEq)]
pub struct FiberImages {
    atlas: (u32, u32),
    /// The size of a layer before any level was left out.
    layer: (u32, u32),
    /// The number of levels left out from the largest on.
    skipped: u32,
    tiles: Vec<[u32; 4]>,
    coverage: Vec<f32>,
    mean: f32,
    /// The neutral pigment as sRGB, and the coverage in alpha. The material applies the
    /// tint and the gray fibers.
    pub color: Vec<u8>,
    /// Linear data: roughness, ambient occlusion, and two values for each whole fiber that
    /// [`gray_share`] reads: its gray rank `r` from 0 to 1, and `4 r (1 - r)`.
    pub surface: Vec<u8>,
    /// Linear data: the direction of the fibers in the tile (x to the right, y down the
    /// tile, from the root to the tip), then the x and y of the relief normal in the same
    /// axes. Each value is stored as `0.5 + 0.5 v`.
    pub flow: Vec<u8>,
}

/// The share of gray fibers among the fibers that a sample of the maps covers, when `gray`
/// is their share of the whole hair. `rank` and `spread` are the last two values of
/// [`FiberImages::surface`]. A single fiber is gray or it is not. The shader of the hair
/// material computes the same share.
pub fn gray_share(rank: f32, spread: f32, gray: f32) -> f32 {
    if gray <= 0.0 || gray >= 1.0 {
        return gray.clamp(0.0, 1.0);
    }
    // The variance of the ranks, less the error of the stored values: 0 for one fiber.
    let variance = (rank * (1.0 - rank) - 0.25 * spread - 0.0006).max(0.0);
    // The ranks are even from 0 to 1, so the variance gives the range that they span.
    let range = (12.0 * variance).sqrt().max(1.0 / 256.0);
    let middle = (rank * 255.0 + 0.5) / 256.0;
    ((gray - middle) / range + 0.5).clamp(0.0, 1.0)
}

/// The values of one texel. Colour is linear; directions are in image axes, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Texel {
    rgb: [f32; 3],
    rough: f32,
    occlusion: f32,
    /// The gray rank of the fiber, and `4 r (1 - r)` of it.
    rank: f32,
    spread: f32,
    direction: [f32; 2],
    relief: [f32; 3],
}

impl Default for Texel {
    fn default() -> Self {
        Self {
            rgb: [0.25; 3],
            rough: 0.6,
            occlusion: 1.0,
            rank: 1.0,
            spread: 0.0,
            direction: [0.0, 1.0],
            relief: [0.0, 0.0, 1.0],
        }
    }
}

/// One level of one layer. `alpha` is the exact coverage, before any correction.
struct Layer {
    width: usize,
    height: usize,
    texels: Vec<Texel>,
    alpha: Vec<f32>,
}

impl FiberImages {
    /// Prepare the maps of an atlas. The result depends only on the atlas.
    pub fn new(atlas: &FiberAtlas) -> Self {
        let mut images = Self::empty(atlas.size(), atlas.tiles().to_vec());
        let (mut sum, mut count) = (0.0, 0usize);
        for (index, &tile) in atlas.tiles().iter().enumerate() {
            let place = images.place(index);
            let mut layer = Layer::read(atlas, tile, place, images.layer);
            for (t, &a) in layer.texels.iter().zip(&layer.alpha) {
                if a >= CUTOFF {
                    let [r, g, b] = t.rgb;
                    sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    count += 1;
                }
            }
            let [_, _, w, h] = tile;
            images.coverage[index] = layer.alpha.iter().sum::<f32>() / (w * h).max(1) as f32;
            layer.dilate();
            images.encode(&layer.texels, &layer.alpha);
            // The share of the tile that the first level covers.
            let filtered = layer.filtered(place, 1);
            let covered = filtered.iter().filter(|a| **a >= CUTOFF).count();
            let goal = covered as f32 / filtered.len() as f32;
            for level in 1..images.levels() {
                layer = layer.halve();
                let alpha = layer.keep_coverage(place, 1 << level, goal);
                images.encode(&layer.texels, &alpha);
            }
        }
        if count > 0 {
            images.mean = sum / count as f32;
        }
        images
    }

    /// The layout of the images of an atlas, without texels.
    pub(crate) fn empty(atlas: (u32, u32), tiles: Vec<[u32; 4]>) -> Self {
        let side = |axis: usize| {
            let largest = tiles.iter().map(|tile| tile[axis]).max().unwrap_or(1);
            largest.next_power_of_two().max(SMALLEST)
        };
        Self {
            atlas,
            layer: (side(2), side(3)),
            skipped: 0,
            coverage: vec![1.0; tiles.len()],
            tiles,
            mean: 0.25,
            color: Vec::new(),
            surface: Vec::new(),
            flow: Vec::new(),
        }
    }

    /// The images of an atlas, prepared once and shared while anything keeps them.
    pub fn shared(atlas: &FiberAtlas) -> Arc<Self> {
        static SHARED: Mutex<BTreeMap<ContentDigest, Weak<FiberImages>>> =
            Mutex::new(BTreeMap::new());
        let lock = || SHARED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(images) = lock().get(&atlas.key()).and_then(Weak::upgrade) {
            return images;
        }
        let images = Arc::new(Self::new(atlas));
        let mut shared = lock();
        shared.retain(|_, images| images.strong_count() > 0);
        shared.insert(atlas.key(), Arc::downgrade(&images));
        images
    }

    /// The number of bytes of the three images.
    pub fn bytes(&self) -> usize {
        self.color.len() + self.surface.len() + self.flow.len()
    }

    /// Width and height of the atlas that the images come from.
    pub fn atlas_size(&self) -> (u32, u32) {
        self.atlas
    }

    /// Width and height of the first level of each layer.
    pub fn layer_size(&self) -> (u32, u32) {
        (self.layer.0 >> self.skipped, self.layer.1 >> self.skipped)
    }

    /// The number of levels in each layer.
    pub fn levels(&self) -> u32 {
        (self.layer.0.min(self.layer.1) / SMALLEST).ilog2() + 1 - self.skipped
    }

    /// The images without their largest levels, for hair at a lower detail level. The
    /// smallest level always stays.
    pub fn smaller(&self, skip: u32) -> Self {
        let skip = skip.min(self.levels() - 1);
        let (width, height) = self.layer_size();
        let size = |level: u32| (width >> level) as usize * (height >> level) as usize * 4;
        let whole = (0..self.levels()).map(size).sum::<usize>();
        let first = (0..skip).map(size).sum::<usize>();
        let cut = |image: &[u8]| {
            let layers = image.chunks_exact(whole);
            layers.flat_map(|layer| &layer[first..]).copied().collect()
        };
        Self {
            skipped: self.skipped + skip,
            tiles: self.tiles.clone(),
            coverage: self.coverage.clone(),
            color: cut(&self.color),
            surface: cut(&self.surface),
            flow: cut(&self.flow),
            ..*self
        }
    }

    /// The tiles of the atlas: left, top, width and height in its pixels. Each has the
    /// layer of the same index.
    pub fn tiles(&self) -> &[[u32; 4]] {
        &self.tiles
    }

    /// Where a layer holds its tile: left, top, width and height in the pixels of the atlas.
    pub fn place(&self, tile: usize) -> [u32; 4] {
        let [_, _, w, h] = self.tiles[tile];
        [(self.layer.0 - w) / 2, (self.layer.1 - h) / 2, w, h]
    }

    /// The same place as shares of the width and the height of a layer.
    pub fn place_in_layer(&self, tile: usize) -> [f32; 4] {
        let [x, y, w, h] = self.place(tile).map(|v| v as f32);
        let (width, height) = (self.layer.0 as f32, self.layer.1 as f32);
        [x / width, y / height, w / width, h / height]
    }

    /// The tile that a texture coordinate of the atlas lies in or nearest to.
    pub fn tile_at(&self, uv: Vec2) -> usize {
        let (x, y) = (uv.x * self.atlas.0 as f32, uv.y * self.atlas.1 as f32);
        let outside = |&[tx, ty, tw, th]: &[u32; 4]| {
            let dx = (tx as f32 - x).max(x - (tx + tw) as f32).max(0.0);
            let dy = (ty as f32 - y).max(y - (ty + th) as f32).max(0.0);
            dx + dy
        };
        let tiles = self.tiles.iter().enumerate();
        tiles
            .min_by(|(_, a), (_, b)| outside(a).total_cmp(&outside(b)))
            .map_or(0, |(index, _)| index)
    }

    /// The share of a tile that its fibers cover, from 0 to 1.
    pub fn coverage(&self, tile: usize) -> f32 {
        self.coverage[tile]
    }

    /// The mean linear luminance of the covered texels of the first level.
    pub fn mean(&self) -> f32 {
        self.mean
    }

    /// The first level of one of the images in the layout of the atlas, for files that keep
    /// the whole atlas in one texture. A gutter takes the texels beside the nearest tile. The
    /// images must have all their levels.
    pub fn unpack(&self, image: &[u8]) -> Vec<u8> {
        assert_eq!(self.skipped, 0, "the largest level is missing");
        let (width, height) = self.atlas;
        let (lw, lh) = self.layer;
        let level = |k: u32| (lw >> k) as usize * (lh >> k) as usize * 4;
        let stride = (0..self.levels()).map(level).sum::<usize>();
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let uv = Vec2::new(
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                );
                let index = self.tile_at(uv);
                let ([tx, ty, ..], [px, py, ..]) = (self.tiles[index], self.place(index));
                let at = |v: u32, tile: u32, place: u32, size: u32| {
                    (i64::from(v) - i64::from(tile) + i64::from(place))
                        .clamp(0, i64::from(size) - 1) as usize
                };
                let texel = at(y, ty, py, lh) * lw as usize + at(x, tx, px, lw);
                pixels.extend_from_slice(&image[index * stride + texel * 4..][..4]);
            }
        }
        pixels
    }

    fn encode(&mut self, texels: &[Texel], alpha: &[f32]) {
        let (_, to_srgb) = srgb_tables();
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let signed = |v: f32| byte(0.5 + 0.5 * v);
        for (t, &a) in texels.iter().zip(alpha) {
            let srgb = t
                .rgb
                .map(|c| to_srgb[(c.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize]);
            self.color.extend([srgb[0], srgb[1], srgb[2], byte(a)]);
            self.surface
                .extend([t.rough, t.occlusion, t.rank, t.spread].map(byte));
            self.flow.extend([
                signed(t.direction[0]),
                signed(t.direction[1]),
                signed(t.relief[0]),
                signed(t.relief[1]),
            ]);
        }
    }
}

impl Layer {
    /// One tile of the atlas at its place in a layer. The rest of the layer is empty.
    fn read(
        atlas: &FiberAtlas,
        [tx, ty, tw, th]: [u32; 4],
        [px, py, ..]: [u32; 4],
        (width, height): (u32, u32),
    ) -> Self {
        let (width, height) = (width as usize, height as usize);
        let (to_linear, _) = srgb_tables();
        let color = atlas.map(FiberMap::Color);
        let rough = atlas.map(FiberMap::Roughness);
        let occlusion = atlas.map(FiberMap::Occlusion);
        let flow = atlas.map(FiberMap::Anisotropy);
        let relief = atlas.map(FiberMap::Normal);
        // Infinite Props stores directions with y up the image. The tiles grow down.
        let axis = |bytes: &[u8], i: usize| {
            [
                f32::from(bytes[i]) / 127.5 - 1.0,
                1.0 - f32::from(bytes[i + 1]) / 127.5,
            ]
        };
        let mut layer = Self {
            width,
            height,
            texels: vec![Texel::default(); width * height],
            alpha: vec![0.0; width * height],
        };
        for y in 0..th {
            // One value for each fiber along its whole length: the material makes its own
            // gradient and darkens the roots by the hair around them.
            let lift = 1.0 / root_shade(y as f32 / th as f32);
            for x in 0..tw {
                let i = ((ty + y) * atlas.size().0 + tx + x) as usize * 4;
                let at = (py + y) as usize * width + (px + x) as usize;
                let [dx, dy] = axis(flow, i);
                let [nx, ny] = axis(relief, i);
                let pigment = |c: usize| {
                    let byte = (f32::from(color[i + c]) * lift).round().min(255.0);
                    to_linear[byte as usize]
                };
                let rank = f32::from(occlusion[i + 1]) / 255.0;
                layer.alpha[at] = f32::from(color[i + 3]) / 255.0;
                layer.texels[at] = Texel {
                    rgb: [0, 1, 2].map(pigment),
                    rough: f32::from(rough[i]) / 255.0,
                    occlusion: f32::from(occlusion[i]) / 255.0,
                    rank,
                    spread: 4.0 * rank * (1.0 - rank),
                    direction: normalize2([dx, dy]).unwrap_or([0.0, 1.0]),
                    relief: normalize3([nx, ny, (1.0 - nx * nx - ny * ny).max(0.0).sqrt()]),
                };
            }
        }
        layer
    }

    /// Give each empty texel the values of the nearest covered texel.
    fn dilate(&mut self) {
        let (w, h) = (self.width, self.height);
        let mut nearest = vec![usize::MAX; w * h];
        let mut queue = VecDeque::new();
        for (i, &a) in self.alpha.iter().enumerate() {
            if a > 0.0 {
                nearest[i] = i;
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            let (x, y) = (i % w, i / w);
            let neighbors = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in neighbors.into_iter().flatten() {
                if nearest[j] == usize::MAX {
                    nearest[j] = nearest[i];
                    queue.push_back(j);
                }
            }
        }
        for (i, &from) in nearest.iter().enumerate() {
            if self.alpha[i] <= 0.0 && from != usize::MAX {
                self.texels[i] = self.texels[from];
            }
        }
    }

    /// The next level: each texel is the mean of four, weighted by coverage.
    fn halve(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut next = Self {
            width,
            height,
            texels: Vec::with_capacity(width * height),
            alpha: Vec::with_capacity(width * height),
        };
        for y in 0..height {
            for x in 0..width {
                let at = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .map(|(dx, dy)| (y * 2 + dy) * self.width + x * 2 + dx);
                let alpha = at.map(|i| self.alpha[i]);
                next.texels.push(reduce(at.map(|i| self.texels[i]), alpha));
                next.alpha.push(alpha.iter().sum::<f32>() / 4.0);
            }
        }
        next
    }

    /// The coverage of the tile as the material filters it, on a grid with two samples for
    /// each texel in each direction. `scale` is the number of texels of the first level in
    /// each texel of this one.
    fn filtered(&self, [px, py, pw, ph]: [u32; 4], scale: u32) -> Vec<f32> {
        let count = |size: u32| (2 * size / scale).max(4) as usize;
        let (columns, rows) = (count(pw), count(ph));
        // The two texels beside a sample, and the weight of the second.
        let sides = |place: u32, size: u32, k: usize, n: usize, texels: usize| {
            let at = place as f32 + (k as f32 + 0.5) / n as f32 * size as f32;
            let at = (at / scale as f32 - 0.5).clamp(0.0, (texels - 1) as f32);
            let low = (at as usize).min(texels - 1);
            (low, (low + 1).min(texels - 1), at - low as f32)
        };
        let across = (0..columns)
            .map(|k| sides(px, pw, k, columns, self.width))
            .collect::<Vec<_>>();
        let mut samples = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            let (y0, y1, fy) = sides(py, ph, row, rows, self.height);
            for &(x0, x1, fx) in &across {
                let alpha = |x: usize, y: usize| self.alpha[y * self.width + x];
                let top = alpha(x0, y0) * (1.0 - fx) + alpha(x1, y0) * fx;
                let bottom = alpha(x0, y1) * (1.0 - fx) + alpha(x1, y1) * fx;
                samples.push(top * (1.0 - fy) + bottom * fy);
            }
        }
        samples
    }

    /// The coverage scaled so that the share `goal` of the tile stays at or above the
    /// cutoff. Thin strands then neither thin out nor thicken with distance.
    fn keep_coverage(&self, place: [u32; 4], scale: u32, goal: f32) -> Vec<f32> {
        let mut samples = self.filtered(place, scale);
        let covered = (goal * samples.len() as f32).round() as usize;
        if covered == 0 {
            return self.alpha.clone();
        }
        // The least covered sample that stays: it moves just above the cutoff.
        let (_, &mut last, _) = samples.select_nth_unstable_by(covered - 1, |a, b| b.total_cmp(a));
        let gain = (CUTOFF + 1.0 / 255.0) / last.max(1e-3);
        self.alpha.iter().map(|a| (a * gain).min(1.0)).collect()
    }
}

/// The share of its own value that the atlas gives a fiber at a row of its tile, from 0
/// at the top to 1 at the bottom: `fibers.ips` darkens each fiber toward its root,
/// starting near the top of its tile and ending at its tip, on average at 0.91.
fn root_shade(row: f32) -> f32 {
    let t = ((row - 0.004) / 0.906).clamp(0.0, 1.0);
    let s = (t / 0.62).clamp(0.0, 1.0);
    0.60 + 0.40 * s * s * (3.0 - 2.0 * s)
}

/// The mean of four texels, each weighted by its coverage. Four empty texels give the
/// plain mean of their dilated values.
fn reduce(texels: [Texel; 4], alpha: [f32; 4]) -> Texel {
    let total: f32 = alpha.iter().sum();
    let weights = if total > 1e-6 {
        alpha.map(|a| a / total)
    } else {
        [0.25; 4]
    };
    let mut out = Texel {
        rgb: [0.0; 3],
        rough: 0.0,
        occlusion: 0.0,
        rank: 0.0,
        spread: 0.0,
        direction: [0.0; 2],
        relief: [0.0; 3],
    };
    for (t, k) in texels.iter().zip(weights) {
        for c in 0..3 {
            out.rgb[c] += t.rgb[c] * k;
            out.relief[c] += t.relief[c] * k;
        }
        out.rough += t.rough * k;
        out.occlusion += t.occlusion * k;
        out.rank += t.rank * k;
        out.spread += t.spread * k;
        // A fiber has an axis, not a sense. Turn each direction to the first one.
        let sense = if dot2(t.direction, texels[0].direction) < 0.0 {
            -1.0
        } else {
            1.0
        };
        out.direction[0] += t.direction[0] * k * sense;
        out.direction[1] += t.direction[1] * k * sense;
    }
    out.direction = normalize2(out.direction).unwrap_or(texels[0].direction);
    out.relief = normalize3(out.relief);
    out
}

fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn normalize2(v: [f32; 2]) -> Option<[f32; 2]> {
    let length = dot2(v, v).sqrt();
    (length > 1e-4).then(|| [v[0] / length, v[1] / length])
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length > 1e-4 {
        v.map(|c| c / length)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Each sRGB byte as a linear value, and 4096 steps of a linear value as sRGB bytes.
fn srgb_tables() -> &'static ([f32; 256], Vec<u8>) {
    static TABLES: std::sync::OnceLock<([f32; 256], Vec<u8>)> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let to_linear = std::array::from_fn(|byte| srgb_to_linear(byte as f32 / 255.0));
        let to_srgb = (0..4096)
            .map(|step| (linear_to_srgb(step as f32 / 4095.0) * 255.0 + 0.5) as u8)
            .collect();
        (to_linear, to_srgb)
    })
}

pub(crate) fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An atlas with neutral maps that `paint` changes: colour, flow, roughness and
    /// occlusion, each RGBA8.
    fn atlas_with(
        (w, h): (usize, usize),
        tiles: Vec<[u32; 4]>,
        paint: impl FnOnce(&mut [Vec<u8>; 4]),
    ) -> FiberAtlas {
        let fill = |texel: [u8; 4]| texel.repeat(w * h);
        let mut maps = [
            fill([0; 4]),
            fill([128, 0, 158, 255]),
            fill([153, 153, 153, 255]),
            fill([255; 4]),
        ];
        paint(&mut maps);
        let [color, flow, rough, occlusion] = maps;
        let maps = BTreeMap::from([
            (FiberMap::Color, color),
            (FiberMap::Anisotropy, flow),
            (FiberMap::Normal, fill([128, 128, 255, 255])),
            (FiberMap::Roughness, rough),
            (FiberMap::Occlusion, occlusion),
        ]);
        FiberAtlas::new(w as u32, h as u32, tiles, maps).unwrap()
    }

    /// Two 8 by 16 tiles in a 32 by 32 atlas, side by side. The left tile has one red fiber
    /// in its first column, the right tile one green fiber in its last.
    fn two_fibers() -> FiberAtlas {
        atlas_with((32, 32), vec![[8, 8, 8, 16], [16, 8, 8, 16]], |maps| {
            let [color, flow, rough, occlusion] = maps;
            for y in 8..24 {
                let left = (y * 32 + 8) * 4;
                color[left..][..4].copy_from_slice(&[255, 0, 0, 255]);
                rough[left..][..3].copy_from_slice(&[40, 40, 40]);
                occlusion[left + 1] = 17;
                let right = (y * 32 + 23) * 4;
                color[right..][..4].copy_from_slice(&[0, 255, 0, 255]);
                // This fiber leans to the right as it grows down the tile.
                flow[right..][..2].copy_from_slice(&[218, 38]);
            }
        })
    }

    /// A tile of 256 by 128 texels full of gray-brown fibers two texels wide with a gap of
    /// one texel, each with its own rank and value.
    pub(crate) fn lock() -> FiberAtlas {
        atlas_with((256, 128), vec![[0, 0, 256, 128]], |maps| {
            let [color, _, _, occlusion] = maps;
            for y in 0..128 {
                for x in 0..256 {
                    let (fiber, i) = (x / 3, (y * 256 + x) * 4);
                    // The golden ratio spreads the ranks of any run of fibers evenly.
                    let rank = (fiber as f32 * 0.618_034).fract();
                    let value = 90 + (fiber * 37 % 70) as u8;
                    if x % 3 < 2 {
                        color[i..][..4].copy_from_slice(&[value, value, value, 255]);
                    }
                    occlusion[i + 1] = (rank * 255.0) as u8;
                }
            }
        })
    }

    /// The texels of one level of one layer.
    fn level<'a>(images: &FiberImages, image: &'a [u8], layer: usize, level: u32) -> &'a [[u8; 4]] {
        let size = |k: u32| ((images.layer.0 >> k) * (images.layer.1 >> k)) as usize;
        let stride = (0..images.levels()).map(size).sum::<usize>();
        let start = layer * stride + (0..level).map(size).sum::<usize>();
        &image.as_chunks::<4>().0[start..start + size(level)]
    }

    #[test]
    fn empty_texels_keep_the_values_of_the_nearest_fiber_of_their_tile() {
        let images = FiberImages::new(&two_fibers());
        assert_eq!(images.layer_size(), (8, 16));
        assert_eq!(images.place(1), [0, 0, 8, 16]);
        let red = level(&images, &images.color, 0, 0);
        assert_eq!(red[12 * 8], [255, 0, 0, 255]);
        assert!(red[12 * 8 + 1..13 * 8].iter().all(|p| *p == [255, 0, 0, 0]));
        let surface = level(&images, &images.surface, 0, 0);
        assert!(
            surface[12 * 8..13 * 8]
                .iter()
                .all(|p| *p == [40, 255, 17, 63])
        );
        // The other tile has its own layer, which never holds red.
        let green = level(&images, &images.color, 1, 0);
        assert!(green.iter().all(|p| p[..3] == [0, 255, 0]));
        // The default direction runs down the tile.
        assert_eq!(level(&images, &images.flow, 0, 0)[12 * 8][..2], [128, 255]);
    }

    #[test]
    fn every_level_keeps_the_coverage_and_the_colour_of_its_own_tile() {
        let images = FiberImages::new(&two_fibers());
        assert_eq!(images.levels(), 2, "8 and 4 texels across");
        for (layer, color) in [[255, 0, 0], [0, 255, 0]].iter().enumerate() {
            for k in 0..images.levels() {
                let texels = level(&images, &images.color, layer, k);
                assert!(
                    texels.iter().all(|p| p[..3] == *color),
                    "layer {layer} level {k}"
                );
            }
        }
        // A tile full of fibers covers as much of a strip on each level, as filtering
        // shows it, down to four texels.
        let images = FiberImages::new(&lock());
        assert_eq!(images.levels(), 6);
        for k in 0..images.levels() {
            let alpha = level(&images, &images.color, 0, k);
            let layer = Layer {
                width: 256 >> k,
                height: 128 >> k,
                texels: Vec::new(),
                alpha: alpha.iter().map(|p| f32::from(p[3]) / 255.0).collect(),
            };
            let samples = layer.filtered(images.place(0), 1 << k);
            let covered = samples.iter().filter(|a| **a >= CUTOFF).count();
            let share = covered as f32 / samples.len() as f32;
            assert!((share - 0.667).abs() < 0.07, "level {k}: {share}");
        }
    }

    #[test]
    fn the_share_of_gray_fibers_holds_at_every_level() {
        let images = FiberImages::new(&lock());
        for k in 0..images.levels() {
            let color = level(&images, &images.color, 0, k);
            let surface = level(&images, &images.surface, 0, k);
            for gray in [0.0, 0.05, 0.3, 0.5, 0.72, 1.0] {
                let (sum, count) = surface.iter().zip(color).filter(|(_, c)| c[3] >= 128).fold(
                    (0.0, 0),
                    |(sum, count), (s, _)| {
                        let [rank, spread] = [s[2], s[3]].map(|v| f32::from(v) / 255.0);
                        (sum + gray_share(rank, spread, gray), count + 1)
                    },
                );
                let share = sum / count as f32;
                assert!((share - gray).abs() < 0.06, "level {k}, {gray}: {share}");
            }
        }
    }

    #[test]
    fn one_fiber_is_gray_or_not() {
        for rank in 0..=255u8 {
            let r = f32::from(rank) / 255.0;
            let spread = (4.0 * r * (1.0 - r) * 255.0).round() / 255.0;
            for step in 0..=16 {
                let gray = step as f32 / 16.0;
                let expected = f32::from(u8::from(u32::from(rank) < step * 16));
                assert_eq!(gray_share(r, spread, gray), expected, "{rank} {gray}");
            }
        }
        // Between a gray fiber and another one, the share changes smoothly.
        let halfway = |t: f32| gray_share(0.1 + 0.8 * t, 0.36, 0.5);
        assert_eq!((halfway(0.0), halfway(1.0)), (1.0, 0.0));
        assert!((halfway(0.5) - 0.5).abs() < 0.01);
    }

    #[test]
    fn the_first_level_unpacks_to_the_layout_of_the_atlas() {
        let images = FiberImages::new(&two_fibers());
        assert_eq!(images.atlas_size(), (32, 32));
        let pixels = images.unpack(&images.color);
        let pixel = |x: usize, y: usize| &pixels[(y * 32 + x) * 4..][..4];
        assert_eq!(pixel(8, 12), [255, 0, 0, 255]);
        assert_eq!(pixel(23, 12), [0, 255, 0, 255]);
        // Each gutter takes the texels beside its tile.
        assert_eq!(pixel(15, 0)[..3], [255, 0, 0]);
        assert_eq!(pixel(16, 31)[..3], [0, 255, 0]);
        assert_eq!(images.tile_at(Vec2::new(0.49, 0.5)), 0);
        assert_eq!(images.tile_at(Vec2::new(0.51, 0.5)), 1);
    }

    #[test]
    fn directions_are_unit_vectors_at_every_level() {
        let images = FiberImages::new(&two_fibers());
        for texel in images.flow.as_chunks::<4>().0 {
            let d = [texel[0], texel[1]].map(|v| f32::from(v) / 127.5 - 1.0);
            let length = dot2(d, d).sqrt();
            assert!((length - 1.0).abs() < 0.02, "{texel:?}");
        }
        // The leaning fiber points right and down.
        let p = level(&images, &images.flow, 1, 0)[4 * 8 + 7];
        assert!(p[0] > 200 && p[1] > 200, "{p:?}");
    }
}

//! The brows and lashes use the same curved strips, atlas tile layout and
//! deterministic samples. Each part fits the roots to its own anchors.
use super::error;
use crate::{
    ContentDigest, HumanResult, Vec2,
    lod::DetailLevel,
    rig::{Influence, merge_weights},
};

pub const ATLAS: (u32, u32) = (1024, 512);

// Each patch has a stable set of samples. A change to one hair or one control
// must not advance the random stream of another.
pub(super) fn samples(seed: u32, patch: u8, side: u8) -> [f32; 32] {
    let [a, b, c, d] = seed.to_le_bytes();
    ContentDigest::of(&[a, b, c, d, patch, side])
        .0
        .map(|v| f32::from(v) / 255.0)
}

pub(super) fn smooth(a: f32, b: f32, value: f32) -> f32 {
    let t = ((value - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy)]
pub(crate) enum Patch {
    BrowRoots,
    Cluster(usize),
    Fine(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub(super) t: f32,
    pub(super) across: f32,
    pub(super) canvas: Vec2,
    pub(super) atlas: Vec2,
}

impl Patch {
    /// Identify a raised strip from the top right corner of its atlas tile.
    /// The two root grids have no tile at this address.
    pub(crate) fn from_root(uv: Vec2) -> Option<Self> {
        let column = ((uv.x * 8.) as usize).checked_sub(1)?;
        let row = ((uv.y * ATLAS.1 as f32) as usize).checked_sub(192)? / 32;
        if column >= 8 || row >= 10 {
            return None;
        }
        let tile = row * 8 + column;
        Some(if tile < 64 {
            Self::Cluster(tile)
        } else {
            Self::Fine(tile - 64)
        })
    }

    pub(super) fn region(self) -> &'static str {
        match self {
            Self::BrowRoots => "roots",
            Self::Cluster(_) => "clusters",
            Self::Fine(_) => "fine_hairs",
        }
    }

    pub(crate) fn grid(self) -> (u32, u32) {
        match self {
            Self::BrowRoots => (56, 10),
            _ => (4, 1),
        }
    }

    // The top 192 rows hold the bed. The next 256 hold 8 by 8 tufts.
    // The bottom 64 hold 8 by 2 single hairs. Each tile runs from right to left.
    pub(super) fn vertices(self) -> impl Iterator<Item = Vertex> {
        let (columns, rows) = self.grid();
        let (top, height, tile) = match self {
            Self::BrowRoots => (0.0, 192.0, None),
            Self::Cluster(i) => (192.0, 256.0, Some(i)),
            Self::Fine(i) => (448.0, 64.0, Some(i)),
        };
        (0..=columns).flat_map(move |x| {
            (0..=rows).map(move |y| {
                let t = x as f32 / columns as f32;
                // Sample the broad inner end more closely where the skin curves
                // around the eye socket. Keep the texture in the same proportion.
                let t = if tile.is_none() {
                    t * (0.70 + 0.30 * t)
                } else {
                    t
                };
                let v = y as f32 / rows as f32;
                let mut canvas = Vec2::new(1.0 - t, v);
                if let Some(i) = tile {
                    canvas = (Vec2::new((i % 8) as f32, (i / 8) as f32) + canvas)
                        * Vec2::new(0.125, 32.0 / height);
                }
                Vertex {
                    t,
                    across: 1.0 - 2.0 * v,
                    canvas,
                    atlas: Vec2::new(canvas.x, (top + canvas.y * height) / ATLAS.1 as f32),
                }
            })
        })
    }

    pub(super) fn triangles(self) -> impl Iterator<Item = [u32; 3]> {
        self.triangles_at(DetailLevel::L0)
    }

    pub(crate) fn triangles_at(self, level: DetailLevel) -> impl Iterator<Item = [u32; 3]> {
        let (columns, rows) = self.grid();
        let (dx, dy) = match (level, self) {
            (DetailLevel::L0, _) => (1, 1),
            (DetailLevel::L1, Self::BrowRoots) => (2, 2),
            (DetailLevel::L1, Self::Cluster(i)) if i % 2 == 0 => (2, 1),
            (DetailLevel::L2, Self::BrowRoots) => (4, 5),
            _ => (0, 1),
        };
        (0..if dx == 0 { 0 } else { columns })
            .step_by(dx.max(1) as usize)
            .flat_map(move |x| {
                (0..rows).step_by(dy as usize).flat_map(move |y| {
                    let a = x * (rows + 1) + y;
                    let b = a + dx * (rows + 1);
                    [[a, b, b + dy], [a, b + dy, a + dy]]
                })
            })
    }
}

/// Match the skin influences to the position interpolation at the root.
/// A lash extends with that root. A brow strip follows the skin below it.
pub(crate) fn interpolate_weights<const N: usize>(
    weights: &[Vec<Influence>],
    ids: [usize; N],
    factors: [f32; N],
    vertex: usize,
) -> HumanResult<Vec<Influence>> {
    let mut influences = Vec::new();
    for (id, factor) in ids.into_iter().zip(factors) {
        let source = weights
            .get(id)
            .ok_or_else(|| error("a hair anchor has no skin weights"))?;
        influences.extend(source.iter().map(|w| Influence {
            weight: factor * w.weight,
            ..*w
        }));
    }
    merge_weights(influences, vertex)
}

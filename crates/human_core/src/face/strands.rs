//! The hairs of the brows and the lashes.
//!
//! The programs `eyebrows.ips` and `lashes.ips` list the hairs of a few variants, and
//! `scripts/build-ips.sh` keeps these lists in this crate. The shape of a face therefore needs
//! no runtime. This module reads the lists and lays a ribbon of quads along each hair.
//!
//! A ribbon has the real width of its hair, so any viewer can draw it. The strand material of
//! `bevy_human` turns a hair to the viewer and keeps it one pixel wide from afar. For that it
//! needs the middle, the direction and the width of the hair at each vertex: see [`Strands`].
use super::{Surface, error};
use crate::{
    ContentDigest, HumanResult, Vec2, Vec3,
    geometry::RenderGeometry,
    lod::DetailLevel,
    rig::{Influence, merge_weights},
};

/// Width and height of the image of the brows, and of the image of the lashes, in pixels.
pub const ATLAS: (u32, u32) = (1024, 512);
/// The hairs use the bottom half of an image, the strips on the skin the top half.
const HAIR_V: f32 = 0.5;
/// The rows of hair colour in the bottom half. The last ones are the colours of gray hairs.
const TONES: usize = 8;
const GRAY_TONES: usize = 2;
/// The variants of each list. The seed of a part selects one, and the other side of the face
/// has the next one.
pub const VARIANTS: usize = 4;

/// The rows of one list, for each variant.
pub(super) type Lists = [Vec<Vec<f32>>; VARIANTS];

/// Read one list of a table. A line with a letter starts a list: its name and its variant.
pub(super) fn lists(table: &str, name: &str) -> Lists {
    let mut lists = Lists::default();
    let mut variant = None;
    for line in table.lines() {
        if line.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let mut words = line.split(' ');
            variant = (words.next() == Some(name))
                .then(|| words.next()?.parse::<usize>().ok())
                .flatten();
        } else if let Some(list) = variant.and_then(|v| lists.get_mut(v)) {
            list.push(line.split(' ').flat_map(str::parse).collect());
        }
    }
    lists
}

/// Values from 0 to 1 that depend only on the seed and the key.
pub(super) fn samples(seed: u32, key: u8) -> [f32; 32] {
    let [a, b, c, d] = seed.to_le_bytes();
    ContentDigest::of(&[a, b, c, d, key])
        .0
        .map(|v| f32::from(v) / 255.0)
}

pub(super) fn smooth(a: f32, b: f32, value: f32) -> f32 {
    let t = ((value - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The row of the image that colours a hair. `tone` and `gray` are from 0 to 1.
pub(super) fn tone_row(tone: f32, gray: f32) -> usize {
    let dyed = TONES - GRAY_TONES;
    // The tones are even, so the first part of them can stand for the gray hairs.
    let (first, rows, share) = if tone < gray {
        (dyed, GRAY_TONES, tone / gray)
    } else {
        (0, dyed, (tone - gray) / (1.0 - gray).max(1e-6))
    };
    first + ((share * rows as f32) as usize).min(rows - 1)
}

/// A place along the middle of a hair, with half of its width as a vector to the side.
pub(super) struct Knot {
    pub place: Vec3,
    pub side: Vec3,
    pub normal: Vec3,
}

impl Surface {
    /// Two vertices at each knot and two triangles between two knots.
    pub(super) fn ribbon(&mut self, knots: &[Knot], row: usize) {
        let first = self.positions.len() as u32;
        // The front of a ribbon is the side of its normal.
        let along = knots[knots.len() - 1].place - knots[0].place;
        let turned = knots[0].side.cross(along).dot(knots[0].normal) > 0.0;
        for (i, knot) in knots.iter().enumerate() {
            let u = i as f32 / (knots.len() - 1) as f32;
            for side in [1.0, -1.0] {
                let side = if turned { -side } else { side };
                let v = (row as f32 + 0.5 + 0.3 * side) / TONES as f32;
                self.positions.push(knot.place + knot.side * side);
                self.normals.push(knot.normal);
                self.uvs.push(Vec2::new(u, HAIR_V + (1.0 - HAIR_V) * v));
            }
        }
        self.indices
            .extend((0..knots.len() as u32 - 1).flat_map(|i| quad(first + 2 * i, 1, 2)));
    }

    /// The triangles of a grid of rows with one more vertex than `columns`, from its first vertex.
    pub(super) fn grid(&mut self, first: u32, (columns, rows): (u32, u32)) {
        self.indices.extend(grid(first, (columns, rows), (1, 1)));
    }
}

/// Two triangles from a vertex to the next one of its row and to those of the next row. Read in
/// order, they name both vertices of a knot before those of the next knot.
fn quad(at: u32, next: u32, down: u32) -> [u32; 6] {
    let (a, b, c, d) = (at, at + next, at + down, at + down + next);
    [a, b, c, c, b, d]
}

fn grid(
    first: u32,
    (columns, rows): (u32, u32),
    (across, down): (u32, u32),
) -> impl Iterator<Item = u32> {
    let width = columns + 1;
    (0..rows).step_by(down as usize).flat_map(move |row| {
        (0..columns)
            .step_by(across as usize)
            .flat_map(move |column| quad(first + row * width + column, across, down * width))
    })
}

/// A strip of quads on the skin or on the eye.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strip {
    /// Columns and rows.
    pub size: (u32, u32),
    /// The steps between the columns and the rows that a distant level keeps. A strip with the
    /// steps 0 is not visible from there.
    pub far: (u32, u32),
}

/// The order of the vertices of a part: for each eye first the strips, then the hairs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub strips: &'static [Strip],
    /// The knots of a hair: one more than an even number.
    pub knots: u32,
}

impl Layout {
    /// The triangles of the whole part at a detail level. `None` for a mesh with another layout.
    pub fn indices(&self, vertices: usize, level: DetailLevel) -> Option<Vec<u32>> {
        let count = |(columns, rows): (u32, u32)| (columns + 1) * (rows + 1);
        let strips: u32 = self.strips.iter().map(|strip| count(strip.size)).sum();
        let half = u32::try_from(vertices).ok()? / 2;
        let hairs = half.checked_sub(strips)?;
        if !vertices.is_multiple_of(2) || !hairs.is_multiple_of(2 * self.knots) {
            return None;
        }
        let mut indices = Vec::new();
        for side in [0, half] {
            let mut first = side;
            for strip in self.strips {
                let steps = if level < DetailLevel::L2 {
                    (1, 1)
                } else {
                    strip.far
                };
                if steps != (0, 0) {
                    indices.extend(grid(first, strip.size, steps));
                }
                first += count(strip.size);
            }
            // The list spreads any part of it over the whole brow or lid.
            let (hair, knot) = match level {
                DetailLevel::L0 => (1, 1),
                DetailLevel::L1 => (2, 2),
                _ => continue,
            };
            for hair in (0..hairs / (2 * self.knots)).step_by(hair) {
                let start = first + hair * 2 * self.knots;
                for k in (0..self.knots - 1).step_by(knot as usize) {
                    indices.extend(quad(start + 2 * k, 1, 2 * knot));
                }
            }
        }
        Some(indices)
    }
}

/// What the strand material reads at each vertex of the brows and the lashes.
#[derive(Clone, Debug, Default)]
pub struct Strands {
    /// The middle of the hair in place of both sides of its ribbon. The strips stay where they are.
    pub positions: Vec<Vec3>,
    /// The normals, square to the hair.
    pub normals: Vec<Vec3>,
    /// The direction of the hair to its tip.
    pub tangents: Vec<[f32; 4]>,
    /// Half of the width of the hair in meters, negative on one side, and the middle of its row
    /// in the image. The width is 0 on a strip.
    pub widths: Vec<[f32; 2]>,
}

impl Strands {
    /// Read the hairs back from their ribbons, on the rest shape or on a posed one.
    pub fn of(geometry: &RenderGeometry) -> Self {
        let mut strands = Self {
            positions: geometry.positions.clone(),
            normals: geometry.normals.clone(),
            tangents: geometry
                .normals
                .iter()
                .map(|n| n.any_orthonormal_vector().extend(1.0).to_array())
                .collect(),
            widths: geometry.uvs.iter().map(|uv| [0.0, uv.y]).collect(),
        };
        let (points, uvs) = (&geometry.positions, &geometry.uvs);
        let hair = |i: usize| uvs.get(i).is_some_and(|uv| uv.y > HAIR_V);
        let middle = |i: usize| 0.5 * (points[i] + points[i + 1]);
        let mut first = 0;
        while first < points.len() {
            if !hair(first) {
                first += 1;
                continue;
            }
            // `u` grows to the tip and falls at the root of the next hair.
            let mut end = first + 2;
            while hair(end) && uvs[end].x > uvs[end - 2].x {
                end += 2;
            }
            for i in (first..end).step_by(2) {
                let before = middle(i.saturating_sub(2).max(first));
                let after = middle((i + 2).min(end - 2));
                let along = (after - before).normalize_or(Vec3::Y);
                let half = 0.5 * points[i].distance(points[i + 1]);
                let row = 0.5 * (uvs[i].y + uvs[i + 1].y);
                for (k, half) in [(i, half), (i + 1, -half)] {
                    let normal = strands.normals[k].reject_from_normalized(along);
                    strands.positions[k] = middle(i);
                    strands.normals[k] = normal.normalize_or(along.any_orthonormal_vector());
                    strands.tangents[k] = along.extend(1.0).to_array();
                    strands.widths[k] = [half, row];
                }
            }
            first = end;
        }
        strands
    }
}

/// Match the skin influences to the position interpolation at the root.
/// A lash extends with that root. A brow hair follows the skin below it.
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

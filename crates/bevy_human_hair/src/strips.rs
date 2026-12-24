//! Per-vertex values of the hair material, recovered from the surface itself. A baked
//! surface keeps only positions, normals, texture coordinates and indices, so it shades
//! exactly like a fresh build.
//!
//! Each strip of hair is one connected piece of the surface. Its texture coordinate V
//! grows from the root to the tip, and both edges of a cross section share one V.
//!
//! Strips cross at every angle, and the reflection of a fiber is only a few degrees wide.
//! Left alone, a strip that lies across its neighbours lights up as one flat patch. The
//! frame of each vertex therefore turns toward the flow of the hair around it: strips
//! keep their small differences, and large ones shrink to `LARGEST_TURN`.
//!
//! The hair as a whole is a shell around the head: a sphere fitted to the roots, which
//! continues as a vertical cylinder below its center. The normal of this shell and the
//! hair above each vertex give the light of the whole volume, which the normals of single
//! strips do not. A map of the shell holds how high the hair lies, and where it ends, so
//! that it can thin out toward the skin.
use crate::{FiberImages, layout::tile};
use human_core::{Vec2, Vec3, geometry::RenderGeometry};
use std::{
    collections::HashMap,
    f32::consts::{FRAC_PI_2, TAU},
};

/// The size of the cells of the noise that gives strips that grow near each other a
/// similar group value, in meters.
const GROUP_CELL: f32 = 0.028;

/// The size of the cells in which the flow of the hair is averaged, in meters.
const FLOW_CELL: f32 = 0.012;
/// The angle that the largest difference between a strip and the flow around it keeps, in
/// radians.
const LARGEST_TURN: f32 = 0.08;

/// The size of the cells of the map of the shell, in meters.
const CELL: f32 = 0.004;
/// How far below the top of the head the map reaches, in meters. No hair is that long, but
/// a damaged file can hold any position.
const LOWEST: f32 = 2.0;
/// How far the hair around a point counts as the hair above it, in meters.
const ABOVE: f32 = 0.006;
/// The depth below the outer hair at which half of the light remains, in meters. Fibers pass
/// much of the light on forward, so it reaches farther than between opaque hairs.
const HALF_DEPTH: f32 = 0.006;
/// The heights above the shell between which a tail or a braid leaves the head, in meters.
const FREE: (f32, f32) = (0.012, 0.028);
/// The size of the cells in which the middle of a tail or a braid is found, in meters.
const VOLUME_CELL: f32 = 0.03;
/// The distance from the edge of the hair over which it thins out, in meters.
const EDGE_BAND: f32 = 0.012;
/// The part of the reach of a cell of the map that `EDGE_BAND` takes.
const BAND_IN_REACH: f32 = 0.69;
/// The lengths between which a strip gains its full shine, in meters. Short hairs stand in
/// many directions, so a crop is dull.
const DULL: f32 = 0.02;
const SHINY: f32 = 0.1;
/// How much of its shine long hair loses toward its ends.
const WORN: f32 = 0.6;
/// The depth of a torso over its width, squared, and where the shell takes this shape: the
/// distances below its center in radii.
const TORSO: f32 = 0.36;
const JAW: (f32, f32) = (0.7, 1.4);
/// The widest gap between two parts of the hair that is not an edge, such as the part, in
/// meters.
const EDGE_GAP: f32 = 0.016;

/// The number of group values.
const GROUPS: f32 = 64.0;
/// The distance between two group values where [`Strand`] packs them with the place along the
/// strip.
const GROUP_STEP: f32 = 1.25;
/// The number of lengths that a [`Strand`] tells apart, and the longest one in meters. The
/// steps are finer for short hair.
const LENGTHS: f32 = 255.0;
const LONGEST: f32 = 1.0;
/// The place in its tile at which a strip begins. The first texels of a tile are its border.
pub(crate) const START: f32 = 0.012;

/// The values that the hair material reads for each vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrandAttributes {
    /// The normal of each vertex, turned with its frame.
    pub normals: Vec<Vec3>,
    /// The fitted tangent frame: the direction of growing U across the strip, with the
    /// handedness in the fourth value, so that `cross(normal, tangent) * w` points along
    /// growing V, from the root to the tip.
    pub tangents: Vec<[f32; 4]>,
    /// The [`Strand`] of each vertex, packed: the first and the second texture coordinates of
    /// the mesh.
    pub places: Vec<[f32; 2]>,
    pub strands: Vec<[f32; 2]>,
    /// The normal of the shell of the hair in the tangent frame of the vertex (along the
    /// tangent, along `cross(normal, tangent) * w` and along the normal), so that it
    /// follows skinning. Its length is the shine that the strip keeps: 1 where it runs
    /// with the hair around it, less where it lies across it. The fourth value is the
    /// share of light that reaches the vertex through the hair above it: 1 on the outer
    /// hair, less below it.
    pub shells: Vec<[f32; 4]>,
}

/// Where a vertex lies on its strip and in the hair. The mesh keeps these values in its two
/// pairs of texture coordinates, so that the depth and shadow passes read them too. The
/// length, the group and the tile are the same for a whole strip, and each shares a number
/// with a value that changes along it.
///
/// A piece of a strip between two rows is a trapezoid of two triangles. Coordinates that only
/// change along its edges break at its diagonal, and the fibers get a kink there. `across`
/// times `width` and `width` are even over the whole piece: their quotient keeps the fibers
/// straight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strand {
    /// The place across the strip, from 0 to 1.
    pub across: f32,
    /// The width of the strip here, as a share of its widest row.
    pub width: f32,
    /// The place along the tile, from 0 at the root to 1 at the tip.
    pub down: f32,
    /// The length of hair that the whole tile shows, in meters.
    pub length: f32,
    /// A value between 0 and 1. Strips that grow near each other have similar values.
    pub group: f32,
    /// The tile of the atlas that the strip shows.
    pub tile: usize,
    /// How close the vertex lies to the edge of the hair: 1 on the edge, 0 from
    /// `EDGE_BAND` inside.
    pub edge: f32,
}

impl Strand {
    /// The two pairs of texture coordinates.
    pub fn pack(self) -> [[f32; 2]; 2] {
        // The changing values stay off the ends of their range: interpolation then never
        // reaches the next length, group or tile.
        let length = (self.length / LONGEST).clamp(0.0, 1.0).sqrt() * LENGTHS;
        let width = self.width.clamp(0.02, 1.0);
        let group = (self.group * GROUPS).floor().clamp(0.0, GROUPS - 1.0);
        [
            [
                length.round() + 0.05 + 0.9 * width * self.across.clamp(0.0, 1.0),
                width,
            ],
            [
                group * GROUP_STEP + 0.1 + self.down.clamp(0.0, 1.0),
                self.tile as f32 + 0.02 + 0.96 * self.edge.clamp(0.0, 1.0),
            ],
        ]
    }

    /// The shader of the hair material does the same.
    pub fn unpack([[x, width], [y, z]]: [[f32; 2]; 2]) -> Self {
        let group = (y / GROUP_STEP).floor();
        Self {
            across: ((x.fract() - 0.05) / 0.9 / width).clamp(0.0, 1.0),
            width,
            down: y - group * GROUP_STEP - 0.1,
            length: (x.floor() / LENGTHS).powi(2) * LONGEST,
            group: (group + 0.5) / GROUPS,
            tile: z as usize,
            edge: ((z.fract() - 0.02) / 0.96).clamp(0.0, 1.0),
        }
    }
}

/// Recover the values of each vertex of a hair surface whose texture coordinates lie in
/// the tiles of `atlas`.
pub fn strand_attributes(geometry: &RenderGeometry, atlas: &FiberImages) -> StrandAttributes {
    let count = geometry.positions.len();
    let (along_u, along_v) = gradients(geometry);
    let flow = Flow::new(&geometry.positions, &along_v);
    let mut normals = Vec::with_capacity(count);
    let mut tangents = Vec::with_capacity(count);
    let mut agreement = Vec::with_capacity(count);
    for i in 0..count {
        let n = geometry.normals.get(i).copied().unwrap_or(Vec3::Z);
        let n = n.normalize_or(Vec3::Z);
        let v = along_v[i].reject_from_normalized(n);
        let mut t = along_u[i].reject_from_normalized(n);
        if t.length_squared() < 1e-20 {
            // A collapsed tip: the cross direction follows from the length direction.
            t = v.cross(n);
        }
        let t = t.normalize_or(n.any_orthonormal_vector());
        let w = if n.cross(t).dot(v) < 0.0 { -1.0 } else { 1.0 };
        // The fibers run along `b`. Turn them, then rebuild the frame around them.
        let (b, share) = flow.turn(geometry.positions[i], n.cross(t) * w);
        let n = n.reject_from_normalized(b).normalize_or(n);
        let t = b.cross(n) * w;
        normals.push(n);
        tangents.push([t.x, t.y, t.z, w]);
        agreement.push(share);
    }
    let mut strands = vec![Strand::default(); count];
    let mut roots = Vec::new();
    // How far each vertex lies along its strip, from 0 to 1, and the length of the strip.
    let mut progress = vec![0.0f32; count];
    let mut lengths = vec![0.0f32; count];
    // The side of its strip that each vertex lies on, over all strips.
    let mut sides = vec![0usize; count];
    for (order, piece) in pieces(geometry).into_iter().enumerate() {
        // The middle of each cross section, from the root.
        let mut sections: Vec<(f32, Vec3, u32)> = Vec::new();
        let mut sorted = piece.clone();
        sorted.sort_by(|&a, &b| geometry.uvs[a].y.total_cmp(&geometry.uvs[b].y));
        for &i in &sorted {
            let v = geometry.uvs[i].y;
            match sections.last_mut() {
                Some((last, sum, n)) if *last == v => {
                    *sum += geometry.positions[i];
                    *n += 1;
                }
                _ => sections.push((v, geometry.positions[i], 1)),
            }
        }
        let middles = sections
            .iter()
            .map(|&(v, sum, n)| (v, sum / n as f32))
            .collect::<Vec<_>>();
        let mut arcs = Vec::with_capacity(middles.len());
        let mut arc = 0.0;
        for (k, &(v, p)) in middles.iter().enumerate() {
            if k > 0 {
                arc += p.distance(middles[k - 1].1);
            }
            arcs.push((v, arc));
        }
        let middle = piece.iter().map(|&i| geometry.uvs[i]).sum::<Vec2>() / piece.len() as f32;
        let tile = atlas.tile_at(middle);
        // The width of each cross section: from the vertices of one side to those of the other.
        let mut rows: Vec<(f32, [Vec3; 2], [f32; 2])> = Vec::with_capacity(sections.len());
        for &i in &sorted {
            let v = geometry.uvs[i].y;
            if rows.last().is_none_or(|row| row.0 != v) {
                rows.push((v, [Vec3::ZERO; 2], [0.0; 2]));
            }
            let side = usize::from(geometry.uvs[i].x > middle.x);
            let (_, sums, counts) = rows.last_mut().expect("just added");
            sums[side] += geometry.positions[i];
            counts[side] += 1.0;
        }
        let widths = rows.iter().map(|(v, [a, b], [m, n])| {
            let whole = *m > 0.0 && *n > 0.0;
            (
                *v,
                if whole {
                    (*a / *m).distance(*b / *n)
                } else {
                    0.0
                },
            )
        });
        let widths = widths.collect::<Vec<_>>();
        let widest = widths.iter().map(|w| w.1).fold(1e-6, f32::max);
        // A strip that begins farther down its tile goes on from another one, past a fold. It
        // has no root of its own, and its distances count from the root of the hair.
        let [_, top, _, height] = atlas.tiles()[tile];
        let down = |v: f32| (v * atlas.atlas_size().1 as f32 - top as f32) / height as f32;
        let ends = [arcs.first(), arcs.last()].map(|end| end.map_or(0.0, |&(v, _)| down(v)));
        if ends[0] > 0.03 && ends[1] > ends[0] {
            let whole = arc / (ends[1] - ends[0]);
            arcs.iter_mut().for_each(|(_, a)| *a += whole * ends[0]);
            arc = whole;
        }
        let root = middles.first().map_or(Vec3::ZERO, |m| m.1);
        if ends[0] <= 0.03 {
            roots.push(root);
        }
        let jitter = hash(order as u32 ^ 0x9e37_79b9) - 0.5;
        let group = noise(root / GROUP_CELL) + 0.22 * jitter;
        for &i in &piece {
            let v = geometry.uvs[i].y;
            let k = arcs.partition_point(|&(sv, _)| sv < v).min(arcs.len() - 1);
            strands[i] = Strand {
                across: f32::from(u8::from(geometry.uvs[i].x > middle.x)),
                width: widths[k].1 / widest,
                down: down(v),
                length: arc / (ends[1] - ends[0]).max(1e-3),
                group,
                tile,
                edge: 0.0,
            };
            progress[i] = arcs[k].1 / arc.max(1e-6);
            lengths[i] = arc;
            sides[i] = 2 * order + usize::from(geometry.uvs[i].x > middle.x);
        }
    }
    // Without a shell, each strip is its own outer hair.
    let mut shells = vec![[0.0, 0.0, 1.0, 1.0]; count];
    if let Some(shell) = Shell::fit(&roots) {
        let cover = |i: usize| atlas.coverage(strands[i].tile);
        let map = HairMap::new(shell, geometry, cover);
        // A beard is a thin layer of separate hairs: light reaches its roots from the side.
        let mut tiles = strands.iter().map(|strand| strand.tile as u32);
        let beard = tiles.any(|tile| [tile::BEARD, tile::COILED_BEARD].contains(&tile));
        let light = |p: Vec3| map.light(p).max(if beard { 0.45 } else { 0.0 });
        let volume = Volume::new((0..count).filter_map(|i| {
            let bound = strands[i].tile == tile::BOUND as usize;
            bound.then_some(geometry.positions[i])
        }));
        for i in 0..count {
            let (p, n) = (geometry.positions[i], normals[i]);
            let [tx, ty, tz, w] = tangents[i];
            let t = Vec3::new(tx, ty, tz);
            let mut out = shell.out(p).normalize_or(n);
            let bound = strands[i].tile == tile::BOUND as usize;
            if bound {
                // Away from the head, a tail or a braid is a volume of its own.
                let own = smooth(FREE.0, FREE.1, shell.height(p));
                out = out
                    .lerp(volume.out(p, n.cross(t) * w, n), own)
                    .normalize_or(n);
            }
            shells[i] = [out.dot(t), out.dot(n.cross(t) * w), out.dot(n), light(p)];
            // The fibers of some tiles leave the skin one after another by themselves. They only
            // take the light that comes in at the edge of the hair.
            let soft = [
                tile::STRAND,
                tile::HAIRLINE,
                tile::BEARD,
                tile::COILED_BEARD,
            ];
            let edge = map.edge(p, n.cross(t) * w);
            if soft.contains(&(strands[i].tile as u32)) {
                let reach = &mut shells[i][3];
                *reach = 1.0 - (1.0 - *reach) * (1.0 - edge).powi(2);
            } else {
                strands[i].edge = edge;
            }
        }
        // How close each side of a strip came to the edge before its tip.
        let mut before = vec![0.0f32; sides.iter().max().map_or(0, |last| last + 1)];
        for i in 0..count {
            if (0.2..0.65).contains(&progress[i]) {
                before[sides[i]] = before[sides[i]].max(strands[i].edge);
            }
        }
        // Loose locks thin out toward the skin, where single strands go on. The ends of
        // the strips thin out on their own, but a short strip that already thinned out along
        // the edge does not come back at its tip. Bound hair is thin only at its roots.
        for i in 0..count {
            let edge = strands[i].edge;
            strands[i].edge = if strands[i].tile == tile::BOUND as usize {
                let arc = (strands[i].down - START).max(0.0) * strands[i].length;
                edge * (1.0 - smooth(0.02, 0.04, arc))
            } else {
                let short = 1.0 - smooth(0.07, 0.1, lengths[i]);
                let gone = short * smooth(0.35, 0.7, before[sides[i]]) * before[sides[i]];
                let tip = edge * (1.0 - smooth(0.65, 0.85, progress[i]));
                tip.max(gone * smooth(0.45, 0.65, progress[i]))
            };
        }
    }
    let along = lengths.into_iter().zip(progress);
    let tiles = strands.iter().map(|strand| strand.tile as u32);
    let along = along.zip(tiles);
    for ((shell, share), ((length, progress), tile)) in shells.iter_mut().zip(agreement).zip(along)
    {
        // A strip that lies across the hair around it keeps little of its shine. The ends of
        // long hair are worn.
        let worn = WORN * smooth(0.55, 1.0, progress) * smooth(0.12, 0.25, length);
        // Short locks are the cut bed below the others. Single hairs shine at any length, and the
        // coarse hair of a beard shines less than long hair.
        let dull = match tile {
            tile::STRAND => 0.7,
            tile::BEARD | tile::COILED_BEARD => 0.45,
            _ => 0.35,
        };
        let shine = (0.12 + 0.88 * smooth(0.2, 0.65, share))
            * (dull + (1.0 - dull) * smooth(DULL, SHINY, length))
            * (1.0 - worn);
        shell[..3].iter_mut().for_each(|v| *v *= shine);
    }
    let packed = strands.into_iter().map(Strand::pack);
    let (places, strands) = packed.map(|[place, strand]| (place, strand)).unzip();
    StrandAttributes {
        normals,
        tangents,
        places,
        strands,
        shells,
    }
}

/// The tangents of a hair surface for a glTF file: across each strip, along the first texture
/// coordinate. The bitangent `cross(normal, tangent) * w` points up the texture, from the tips to
/// the roots, as the normal maps and the anisotropy maps of glTF have it. The hair material does
/// not need them: it takes the frame of [`strand_attributes`].
pub fn tangents(geometry: &RenderGeometry) -> Vec<[f32; 4]> {
    let (along_u, along_v) = gradients(geometry);
    let frames = along_u.into_iter().zip(along_v);
    let frames = frames.zip(&geometry.normals).map(|((u, v), n)| {
        let n = n.normalize_or(Vec3::Y);
        let t = u.reject_from_normalized(n);
        // A collapsed tip: the cross direction follows from the length direction.
        let t = t.try_normalize().or_else(|| v.cross(n).try_normalize());
        let t = t.unwrap_or_else(|| n.any_orthonormal_vector());
        let w = if n.cross(t).dot(v) > 0.0 { -1.0 } else { 1.0 };
        t.extend(w).to_array()
    });
    frames.collect()
}

/// The mean direction of the hair around each point: a grid of cells, each with the hair
/// near it in six bundles by the axis that it follows most closely. A bundle holds the sum
/// of the directions of its hair and the area of that hair.
struct Flow(HashMap<[i32; 3], [(Vec3, f32); 6]>);

impl Flow {
    /// `along` holds the direction of each vertex, as long as the area around it.
    fn new(positions: &[Vec3], along: &[Vec3]) -> Self {
        let mut cells = HashMap::new();
        for (&p, &v) in positions.iter().zip(along) {
            let axis = v.abs().max_position();
            let bundle = axis * 2 + usize::from(v[axis] < 0.0);
            for (cell, share) in Self::around(p) {
                let cell: &mut [(Vec3, f32); 6] = cells.entry(cell).or_default();
                cell[bundle].0 += v * share;
                cell[bundle].1 += v.length() * share;
            }
        }
        Self(cells)
    }

    /// The eight cells around a point and the share of each.
    fn around(p: Vec3) -> impl Iterator<Item = ([i32; 3], f32)> {
        let at = p / FLOW_CELL;
        let (low, f) = (at.floor(), at - at.floor());
        (0..8).map(move |corner| {
            let bit = [corner & 1, corner >> 1 & 1, corner >> 2];
            let share = |axis: usize| {
                if bit[axis] == 1 {
                    f[axis]
                } else {
                    1.0 - f[axis]
                }
            };
            let cell = [0, 1, 2].map(|axis| (low[axis] as i32).wrapping_add(bit[axis]));
            (cell, share(0) * share(1) * share(2))
        })
    }

    /// The direction of a fiber at `p`, turned toward the hair around it that runs a
    /// similar way, and the share of the hair around it that runs along it. The two sides
    /// of a part do not turn each other. Where the hair has no common direction, the fiber
    /// keeps its own.
    fn turn(&self, p: Vec3, along: Vec3) -> (Vec3, f32) {
        let mut bundles = [(Vec3::ZERO, 0.0f32); 6];
        for (cell, share) in Self::around(p) {
            for (to, from) in bundles
                .iter_mut()
                .zip(self.0.get(&cell).into_iter().flatten())
            {
                to.0 += from.0 * share;
                to.1 += from.1 * share;
            }
        }
        let (mut sum, mut area) = (Vec3::ZERO, 0.0);
        let (mut parallel, mut whole) = (0.0, 0.0);
        for (bundle, extent) in bundles {
            let cos = bundle.normalize_or_zero().dot(along);
            let like = cos.max(0.0).powi(2);
            sum += bundle * like;
            area += extent * like;
            parallel += extent * cos * cos;
            whole += extent;
        }
        let share = if whole > 0.0 { parallel / whole } else { 1.0 };
        let Some(mean) = sum.try_normalize() else {
            return (along, share);
        };
        let agree = smooth(0.5, 0.85, sum.length() / area);
        let angle = along.dot(mean).clamp(-1.0, 1.0).acos();
        let kept = LARGEST_TURN * (angle / LARGEST_TURN).tanh();
        let turned = angle + (kept - angle) * agree;
        let side = mean.cross(along).cross(mean).try_normalize();
        let turned = side.map_or(along, |side| mean * turned.cos() + side * turned.sin());
        (turned, share)
    }
}

/// Where the middle of a tail or a braid lies: the sum of the positions of bound hair in
/// each cell of a grid, and their number.
struct Volume(HashMap<[i32; 3], (Vec3, f32)>);

impl Volume {
    fn new(positions: impl Iterator<Item = Vec3>) -> Self {
        let mut cells = HashMap::new();
        for p in positions {
            let cell: &mut (Vec3, f32) = cells.entry(Self::cell(p)).or_default();
            cell.0 += p;
            cell.1 += 1.0;
        }
        Self(cells)
    }

    fn cell(p: Vec3) -> [i32; 3] {
        (p / VOLUME_CELL).floor().to_array().map(|v| v as i32)
    }

    /// The direction from the middle of the bound hair near `p` to `p`, across `along`. In
    /// the middle itself, `normal` decides.
    fn out(&self, p: Vec3, along: Vec3, normal: Vec3) -> Vec3 {
        let [x, y, z] = Self::cell(p);
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        for i in 0..27 {
            let at = [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1];
            let cell = [x, y, z];
            let cell = [0, 1, 2].map(|axis| cell[axis].wrapping_add(at[axis]));
            if let Some(&(positions, count)) = self.0.get(&cell) {
                // A smooth weight, so that the direction has no steps between cells.
                let far = (positions / count).distance(p) / (1.5 * VOLUME_CELL);
                let share = (1.0 - far * far).max(0.0).powi(2);
                sum += positions * share;
                all += count * share;
            }
        }
        let away = if all > 0.0 { p - sum / all } else { Vec3::ZERO };
        (away.reject_from(along) + normal * 0.002).normalize_or(normal)
    }
}

/// The shell of the hair: a sphere through the roots, and a vertical cylinder of the
/// same radius below its center.
#[derive(Clone, Copy, Debug)]
struct Shell {
    center: Vec3,
    radius: f32,
}

impl Shell {
    /// The sphere that best fits the roots, if they describe one the size of a head.
    fn fit(roots: &[Vec3]) -> Option<Self> {
        if roots.len() < 8 {
            return None;
        }
        // |p|^2 = 2 c . p + k, with k = r^2 - |c|^2, in the least squares sense.
        let mut a = [[0.0f64; 5]; 4];
        for p in roots {
            let row = [2.0 * p.x as f64, 2.0 * p.y as f64, 2.0 * p.z as f64, 1.0];
            let b = p.length_squared() as f64;
            for i in 0..4 {
                for j in 0..4 {
                    a[i][j] += row[i] * row[j];
                }
                a[i][4] += row[i] * b;
            }
        }
        for col in 0..4 {
            let pivot = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
            a.swap(col, pivot);
            if a[col][col].abs() < 1e-12 {
                return None;
            }
            for row in 0..4 {
                if row != col {
                    let f = a[row][col] / a[col][col];
                    for k in col..5 {
                        a[row][k] -= f * a[col][k];
                    }
                }
            }
        }
        let x = [0, 1, 2, 3].map(|i| a[i][4] / a[i][i]);
        let center = Vec3::new(x[0] as f32, x[1] as f32, x[2] as f32);
        let radius = (x[3] as f32 + center.length_squared()).max(0.0).sqrt();
        (0.04..0.25)
            .contains(&radius)
            .then_some(Self { center, radius })
    }

    /// The axis point of the shell nearest to a position.
    fn axis(self, p: Vec3) -> Vec3 {
        Vec3::new(self.center.x, p.y.min(self.center.y), self.center.z)
    }

    /// The direction away from the hair and what carries it. Hair below the jaw lies on the
    /// chest, the shoulders and the back, which are together much wider than deep.
    fn out(self, p: Vec3) -> Vec3 {
        let mut out = p - self.axis(p);
        let low = (self.center.y - p.y) / self.radius;
        out.x *= 1.0 - (1.0 - TORSO) * smooth(JAW.0, JAW.1, low);
        out
    }

    /// The place of a position on the shell: its direction around the vertical axis, from 0
    /// to 1, and its distance from the top along the outline, in meters.
    fn place(self, p: Vec3) -> (f32, f32) {
        let d = p - self.axis(p);
        let turn = d.z.atan2(d.x) / TAU + 0.5;
        // Along the sphere from the top to the equator, then down the cylinder.
        let below = if p.y >= self.center.y {
            let up = (d.y / d.length().max(1e-6)).clamp(-1.0, 1.0);
            self.radius * up.acos()
        } else {
            self.radius * FRAC_PI_2 + (self.center.y - p.y)
        };
        (turn, below)
    }

    /// The height of a position above the shell, in meters.
    fn height(self, p: Vec3) -> f32 {
        p.distance(self.axis(p)) - self.radius
    }
}

/// The cells of a map of the shell, row after row from the top of the head.
struct Cells {
    radius: f32,
    /// The number of cells around the vertical axis.
    across: usize,
    rows: usize,
}

impl Cells {
    /// The width of the cells of a row, which shrinks toward the top of the head.
    fn width(&self, row: usize) -> f32 {
        let below = (row as f32 + 0.5) * CELL;
        let around = TAU * self.radius * (below / self.radius).min(FRAC_PI_2).sin();
        around / self.across as f32
    }

    /// The cell of a place on the shell.
    fn at(&self, (turn, below): (f32, f32)) -> usize {
        let row = ((below / CELL) as usize).min(self.rows - 1);
        row * self.across + ((turn * self.across as f32) as usize).min(self.across - 1)
    }

    /// For each cell, `take` the values of `map` in all the cells within `reach` of it.
    /// The lowest row has empty cells below it.
    fn around<M: Copy + Default, T: Copy>(
        &self,
        map: &[M],
        reach: f32,
        start: T,
        take: impl Fn(T, M) -> T,
    ) -> Vec<T> {
        let mut out = Vec::with_capacity(map.len());
        let high = (reach / CELL) as usize;
        for row in 0..self.rows {
            // How far each row around this one reaches to the sides.
            let sides = (row.saturating_sub(high)..=row + high)
                .map(|r| {
                    let up = (r as f32 - row as f32) * CELL;
                    let side = (reach * reach - up * up).max(0.0).sqrt();
                    let wide = side / self.width(r.min(self.rows - 1));
                    (r, (wide as usize).min(self.across / 2))
                })
                .collect::<Vec<_>>();
            for column in 0..self.across {
                let mut value = start;
                for &(r, wide) in &sides {
                    let first = column + self.across - wide;
                    for c in first..=first + 2 * wide {
                        let cell = map.get(r * self.across + c % self.across);
                        value = take(value, cell.copied().unwrap_or_default());
                    }
                }
                out.push(value);
            }
        }
        out
    }
}

/// What the hair looks like from outside, on a map of the shell.
struct HairMap {
    shell: Shell,
    cells: Cells,
    /// The height of the outer hair above the shell. A few strips lie higher.
    outer: Vec<f32>,
    /// The share of the surface around each cell that has no hair: 0 inside the hair, one
    /// half on a straight edge.
    bare: Vec<f32>,
}

impl HairMap {
    /// `cover` gives the share of its surface that the strip of a vertex covers.
    fn new(shell: Shell, geometry: &RenderGeometry, cover: impl Fn(usize) -> f32) -> Self {
        let positions = &geometry.positions;
        let places = positions
            .iter()
            .map(|&p| (shell.place(p), shell.height(p)))
            .collect::<Vec<_>>();
        let lowest = places.iter().map(|p| p.0.1).fold(0.0, f32::max).min(LOWEST);
        let cells = Cells {
            radius: shell.radius,
            across: (TAU * shell.radius / CELL).ceil() as usize,
            rows: (lowest / CELL) as usize + 1,
        };
        // The area of the hair in each cell, and the sums of its heights and of their
        // squares over that area.
        let mut sums = vec![[0.0f32; 3]; cells.across * cells.rows];
        for triangle in geometry.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| i as usize);
            if a.max(b).max(c) >= places.len() {
                continue;
            }
            let (e1, e2) = (positions[b] - positions[a], positions[c] - positions[a]);
            let longest = e1.length().max(e2.length()).max(e1.distance(e2));
            let steps = (longest / CELL).ceil().clamp(1.0, 64.0) as usize;
            let samples = (steps * (steps + 1) / 2) as f32;
            let area = 0.5 * e1.cross(e2).length() * cover(a) / samples;
            // Between the corners, take the short way around the axis.
            let ((turn, below), height) = places[a];
            let from = |i: usize| {
                let ((t, b), h) = places[i];
                let t = t - turn;
                (t - t.round(), b - below, h - height)
            };
            let (b, c) = (from(b), from(c));
            for i in 0..steps {
                for j in 0..steps - i {
                    let s = (i as f32 + 1.0 / 3.0) / steps as f32;
                    let t = (j as f32 + 1.0 / 3.0) / steps as f32;
                    let turn = (turn + b.0 * s + c.0 * t).rem_euclid(1.0);
                    let below = below + b.1 * s + c.1 * t;
                    let height = height + b.2 * s + c.2 * t;
                    let sum = &mut sums[cells.at((turn, below))];
                    sum[0] += area;
                    sum[1] += area * height;
                    sum[2] += area * height * height;
                }
            }
        }
        // Most of the hair around a cell lies below its mean height plus the deviation: four
        // fifths of it where the hair is evenly thick.
        let outer = cells
            .around(&sums, ABOVE, [0.0; 3], |a, b: [f32; 3]| {
                [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
            })
            .into_iter()
            .map(|[area, sum, squares]| {
                let mean = sum / area.max(1e-12);
                mean + (squares / area.max(1e-12) - mean * mean).max(0.0).sqrt()
            })
            .collect();
        // A few flyaways do not make hair.
        let hair = sums
            .iter()
            .enumerate()
            .map(|(i, sum)| smooth(0.25, 0.6, sum[0] / (cells.width(i / cells.across) * CELL)))
            .collect::<Vec<_>>();
        // Grow the hair and shrink it again by the same distance: this closes the part and
        // the gaps between locks.
        let grown = cells.around(&hair, 0.5 * EDGE_GAP, 0.0, f32::max);
        let closed = cells.around(&grown, 0.5 * EDGE_GAP, 1.0, f32::min);
        let reach = EDGE_BAND / BAND_IN_REACH;
        let bare = cells
            .around(&closed, reach, (0.0, 0.0), |(sum, n), v: f32| {
                (sum + v, n + 1.0)
            })
            .into_iter()
            .map(|(sum, n): (f32, f32)| 1.0 - sum / n)
            .collect();
        Self {
            shell,
            cells,
            outer,
            bare,
        }
    }

    /// The share of light that reaches a position through the hair above it.
    fn light(&self, p: Vec3) -> f32 {
        let outer = self.outer[self.cells.at(self.shell.place(p))];
        let depth = (outer - self.shell.height(p)).max(0.0);
        0.5f32.powf(depth / HALF_DEPTH)
    }

    /// How close a position lies to the edge of the hair: 1 on the edge, 0 from
    /// `EDGE_BAND` inside it. The hair of the position runs along `along`. Where it points
    /// out of the hair, it has no edge but ends in its own tips.
    fn edge(&self, p: Vec3, along: Vec3) -> f32 {
        let across = self.cells.across;
        let (turn, below) = self.shell.place(p);
        let at = |column: i64, row: usize| {
            let column = column.rem_euclid(across as i64) as usize;
            self.bare[row.min(self.cells.rows - 1) * across + column]
        };
        // The bare share a number of cells to the side and below.
        let share = |side: f32, down: f32| {
            let x = turn * across as f32 - 0.5 + side;
            let y = (below / CELL - 0.5 + down).max(0.0);
            let (column, row) = (x.floor() as i64, y as usize);
            let (fx, fy) = (x - x.floor(), y.fract());
            let line = |row: usize| at(column, row) * (1.0 - fx) + at(column + 1, row) * fx;
            line(row) * (1.0 - fy) + line(row + 1) * fy
        };
        // Beside a straight edge, the bare share of a disk falls almost evenly with the
        // distance: from one half to a tenth at 0.69 of its radius.
        let edge = ((share(0.0, 0.0) - 0.1) / 0.38).clamp(0.0, 1.0);
        if edge == 0.0 {
            return 0.0;
        }
        let out = (p - self.shell.axis(p)).normalize_or(Vec3::Y);
        let around = Vec3::NEG_Y.cross(out).normalize_or(Vec3::X);
        let down = out.cross(around).normalize_or(Vec3::NEG_Y);
        let wide = CELL / self.cells.width((below / CELL) as usize).max(1e-4);
        let bare = around * (share(wide, 0.0) - share(-wide, 0.0))
            + down * (share(0.0, 1.0) - share(0.0, -1.0));
        let outward = along.dot(bare.normalize_or_zero());
        // Hair that grows from the edge into the hair starts in points of its own.
        edge * (1.0 - smooth(0.15, 0.6, outward)) * (1.0 - 0.6 * smooth(0.3, 0.8, -outward))
    }
}

/// The directions of growing U and growing V at each vertex, from its triangles.
fn gradients(geometry: &RenderGeometry) -> (Vec<Vec3>, Vec<Vec3>) {
    let count = geometry.positions.len();
    let mut along_u = vec![Vec3::ZERO; count];
    let mut along_v = vec![Vec3::ZERO; count];
    for triangle in geometry.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| i as usize);
        if a.max(b).max(c) >= count {
            continue;
        }
        let (p, uv) = (&geometry.positions, &geometry.uvs);
        let (e1, e2) = (p[b] - p[a], p[c] - p[a]);
        let (d1, d2): (Vec2, Vec2) = (uv[b] - uv[a], uv[c] - uv[a]);
        let r = d1.x * d2.y - d2.x * d1.y;
        if r.abs() < 1e-12 {
            continue;
        }
        let du = (e1 * d2.y - e2 * d1.y) / r;
        let dv = (e2 * d1.x - e1 * d2.x) / r;
        // Weight by the area of the triangle, as unit gradients of a sliver are noise.
        let area = e1.cross(e2).length();
        for i in [a, b, c] {
            along_u[i] += du.normalize_or_zero() * area;
            along_v[i] += dv.normalize_or_zero() * area;
        }
    }
    (along_u, along_v)
}

/// The connected pieces of the surface, each as its vertices, in the order of their
/// first vertex.
fn pieces(geometry: &RenderGeometry) -> Vec<Vec<usize>> {
    let count = geometry.positions.len();
    let mut parent = (0..count).collect::<Vec<_>>();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for triangle in geometry.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| i as usize);
        if a.max(b).max(c) >= count {
            continue;
        }
        for (x, y) in [(a, b), (b, c)] {
            let (rx, ry) = (find(&mut parent, x), find(&mut parent, y));
            if rx != ry {
                // The smaller root keeps pieces in the order of their first vertex.
                parent[rx.max(ry)] = rx.min(ry);
            }
        }
    }
    let mut index = vec![usize::MAX; count];
    let mut pieces: Vec<Vec<usize>> = Vec::new();
    for i in 0..count {
        let root = find(&mut parent, i);
        if index[root] == usize::MAX {
            index[root] = pieces.len();
            pieces.push(Vec::new());
        }
        pieces[index[root]].push(i);
    }
    pieces
}

/// 0 below `low`, 1 above `high`, and a smooth step between them.
pub(crate) fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A value from 0 to 1 for each integer.
fn hash(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth value noise from 0 to 1, with one random value at each integer point.
fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let s = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let corner = |dx: i32, dy: i32, dz: i32| {
        let x = (cell.x as i32).wrapping_add(dx) as u32;
        let y = (cell.y as i32).wrapping_add(dy) as u32;
        let z = (cell.z as i32).wrapping_add(dz) as u32;
        hash(
            x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ z.wrapping_mul(0xcb1a_b31f),
        )
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), s.x);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), s.x);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), s.x);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), s.x);
    lerp(lerp(x00, x10, s.y), lerp(x01, x11, s.y), s.z)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An atlas with one tile.
    fn one_tile() -> FiberImages {
        FiberImages::empty((64, 64), vec![[0, 0, 64, 64]])
    }

    /// A strip of `n` cross sections that grows down and bends to +z, with U across it
    /// from -x to +x and V from the root to the tip.
    fn strip(geometry: &mut RenderGeometry, origin: Vec3, n: usize, flip: bool) {
        let first = geometry.positions.len() as u32;
        for k in 0..n {
            let t = k as f32 / (n - 1) as f32;
            let center = origin + Vec3::new(0.0, -0.1 * t, 0.02 * t * t);
            for edge in [-1.0f32, 1.0] {
                geometry.positions.push(center + Vec3::X * (0.004 * edge));
                geometry.normals.push(Vec3::Z);
                let u = if flip { -edge } else { edge };
                geometry.uvs.push(Vec2::new(0.5 + 0.5 * u, t));
            }
        }
        for k in 0..n as u32 - 1 {
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| first + k * 2 + i);
            geometry.indices.extend([a, c, b, b, c, d]);
        }
        geometry
            .render_to_logical
            .extend(first..geometry.positions.len() as u32);
    }

    #[test]
    fn the_frame_follows_the_texture_and_its_handedness() {
        let mut geometry = RenderGeometry::default();
        strip(&mut geometry, Vec3::ZERO, 6, false);
        strip(&mut geometry, Vec3::new(0.5, 0.0, 0.0), 6, true);
        let attributes = strand_attributes(&geometry, &one_tile());
        for (i, t) in attributes.tangents.iter().enumerate() {
            let tangent = Vec3::new(t[0], t[1], t[2]);
            let normal = geometry.normals[i];
            assert!((tangent.length() - 1.0).abs() < 1e-4);
            assert!(tangent.dot(normal).abs() < 1e-4);
            // +U runs along +x on the first strip and along -x on the mirrored one.
            let sign = if i < 12 { 1.0 } else { -1.0 };
            assert!(tangent.dot(Vec3::X) * sign > 0.99, "{i}: {tangent}");
            // In both cases cross(normal, tangent) * w points down the strip, to the tip.
            let along = normal.cross(tangent) * t[3];
            assert!(along.dot(-Vec3::Y) > 0.9, "{i}: {along}");
        }
    }

    #[test]
    fn strips_turn_toward_the_hair_around_them() {
        // Two sheets of parallel strips that grow apart from a part at x = 0, and two
        // strips on top of the right sheet: one at 40 degrees to it, one across it.
        let mut geometry = RenderGeometry::default();
        let mut add = |origin: Vec3, turn: f32| {
            let first = geometry.positions.len();
            strip(&mut geometry, Vec3::ZERO, 12, false);
            // The strip grows along -y. Turn it around z, then move its middle.
            let spin = human_core::Quat::from_rotation_z(turn);
            for i in first..geometry.positions.len() {
                let p = geometry.positions[i] + Vec3::Y * 0.05;
                geometry.positions[i] = origin + spin * Vec3::new(p.x, p.y, 0.0);
            }
            first..geometry.positions.len()
        };
        let quarter = std::f32::consts::FRAC_PI_2;
        for k in 0..20 {
            let y = 0.004 * k as f32;
            add(Vec3::new(0.052, y, 0.0), quarter);
            add(Vec3::new(-0.052, y, 0.0), -quarter);
        }
        let slanted = add(Vec3::new(0.05, 0.04, 0.002), quarter - 0.7);
        let across = add(Vec3::new(0.02, 0.04, 0.002), 0.0);
        let a = strand_attributes(&geometry, &one_tile());
        let along = |i: usize| {
            let t = a.tangents[i];
            a.normals[i].cross(Vec3::new(t[0], t[1], t[2])) * t[3]
        };
        // Each side of the part keeps its own direction, even beside the part.
        for i in 0..40 * 24 {
            let side = if (i / 24) % 2 == 0 {
                Vec3::X
            } else {
                Vec3::NEG_X
            };
            assert!(along(i).dot(side) > 0.99, "{i}: {}", along(i));
        }
        // The slanted strip keeps its side but less than half of its angle. It is a good part
        // of the hair in its own cells, so the flow there leans toward it as well.
        for i in slanted.skip(6).take(12) {
            let angle = along(i).dot(Vec3::X).acos();
            assert!(angle > 0.03 && angle < 0.35, "{i}: {angle}");
            assert!(along(i).y < 0.0);
        }
        // The frames stay orthonormal.
        for (n, t) in a.normals.iter().zip(&a.tangents) {
            let t = Vec3::new(t[0], t[1], t[2]);
            assert!((n.length() - 1.0).abs() < 1e-4 && n.dot(t).abs() < 1e-4);
        }
        // A strip across the others has no similar hair to follow, and keeps little shine.
        let shine = |i: usize| Vec3::new(a.shells[i][0], a.shells[i][1], a.shells[i][2]).length();
        for i in across.skip(6).take(12) {
            assert!(along(i).dot(Vec3::NEG_Y) > 0.99, "{}", along(i));
            assert!(shine(i) < 0.4, "{}", shine(i));
        }
        assert!((shine(12) - 1.0).abs() < 0.05, "{}", shine(12));
    }

    #[test]
    fn distances_grow_from_each_root_and_groups_are_per_strip() {
        let mut geometry = RenderGeometry::default();
        strip(&mut geometry, Vec3::ZERO, 6, false);
        strip(&mut geometry, Vec3::new(0.004, 0.0, 0.0), 4, false);
        strip(&mut geometry, Vec3::new(0.6, 0.0, 0.0), 6, false);
        let a = strand_attributes(&geometry, &one_tile());
        let strands = a.places.iter().zip(&a.strands);
        let strands = strands.map(|(&p, &s)| Strand::unpack([p, s]));
        let strands = strands.collect::<Vec<_>>();
        assert!(strands[0].down.abs() < 1e-5);
        assert_eq!(strands[0].down, strands[1].down);
        assert!(strands[0].across < 1e-3 && strands[1].across > 0.999);
        let length = strands[11].down * strands[11].length;
        assert!(length > 0.1 && length < 0.11, "{length}");
        assert!(strands.windows(2).take(11).all(|w| w[1].down >= w[0].down));
        // The second strip starts at its own root.
        assert!(strands[12].down.abs() < 1e-5);
        // Each strip has one group value. Neighbours are close, far strips differ.
        for range in [0..12, 12..20, 20..32] {
            let group = strands[range.start].group;
            assert!(strands[range].iter().all(|s| s.group == group));
        }
        assert!((strands[0].group - strands[12].group).abs() < 0.25);
        assert_eq!(
            a,
            strand_attributes(&geometry, &one_tile()),
            "the values are repeatable"
        );
    }

    #[test]
    fn each_strip_names_its_tile() {
        let atlas = FiberImages::empty((128, 64), vec![[0, 0, 48, 64], [64, 0, 64, 64]]);
        let mut geometry = RenderGeometry::default();
        for (k, (left, width)) in [(0.0, 0.375), (0.5, 0.5)].into_iter().enumerate() {
            strip(
                &mut geometry,
                Vec3::new(0.1 * k as f32, 0.0, 0.0),
                6,
                k == 1,
            );
            for uv in &mut geometry.uvs[k * 12..] {
                uv.x = left + uv.x * width;
            }
        }
        let a = strand_attributes(&geometry, &atlas);
        for (i, (&place, &strand)) in a.places.iter().zip(&a.strands).enumerate() {
            assert_eq!(Strand::unpack([place, strand]).tile, i / 12);
        }
    }

    #[test]
    fn packed_strands_keep_their_values_between_two_vertices() {
        for (group, length) in [(0.0, 0.006), (0.013, 0.02), (0.5, 0.3), (0.999, 0.9)] {
            for tile in [0, 3, 11] {
                let end = |across, width, down, edge| Strand {
                    across,
                    width,
                    down,
                    length,
                    group,
                    tile,
                    edge,
                };
                // From one corner of a piece that gets narrow to the corner across it.
                let (a, b) = (
                    end(1.0, 1.0, 0.0, 1.0).pack(),
                    end(1.0, 0.2, 0.8, 0.0).pack(),
                );
                for k in 0..=100 {
                    let t = k as f32 / 100.0;
                    let mixed = [0, 1].map(|p| [0, 1].map(|c| a[p][c] + (b[p][c] - a[p][c]) * t));
                    let strand = Strand::unpack(mixed);
                    assert_eq!(strand.tile, tile);
                    assert!((strand.group - group).abs() <= 0.5 / GROUPS + 1e-6);
                    assert!((strand.length / length - 1.0).abs() < 0.03, "{strand:?}");
                    // The edge of the strip stays its edge.
                    assert!((strand.across - 1.0).abs() < 1e-3, "{strand:?}");
                    assert!((strand.down - 0.8 * t).abs() < 2e-5);
                    assert!((strand.edge - (1.0 - t)).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn the_shell_points_away_from_the_head_and_darkens_buried_strips() {
        // Strips rooted side by side on a head of radius 0.09 m, an outer layer lying on
        // it and a second layer 12 mm below the first in the same directions.
        let mut geometry = RenderGeometry::default();
        let center = Vec3::new(0.0, 1.6, 0.0);
        let mut place = |radius: f32, turn: f32, rise: f32| {
            let out = Vec3::new(turn.cos() * rise.cos(), rise.sin(), turn.sin() * rise.cos());
            let first = geometry.positions.len();
            strip(&mut geometry, center + out * radius, 4, false);
            for i in first..geometry.positions.len() {
                geometry.normals[i] = out;
            }
        };
        for k in 0..48 {
            let turn = k as f32 * 0.131;
            place(0.09, turn, 0.6);
            place(0.09, turn + 0.065, 1.0);
            place(0.078, turn, 0.6);
        }
        let a = strand_attributes(&geometry, &one_tile());
        let shell = Shell::fit(&[]);
        assert!(shell.is_none(), "no roots, no shell");
        for (i, s) in a.shells.iter().enumerate() {
            let t = a.tangents[i];
            let tangent = Vec3::new(t[0], t[1], t[2]);
            let normal = geometry.normals[i];
            let b = normal.cross(tangent) * t[3];
            let out = (tangent * s[0] + b * s[1] + normal * s[2]).normalize();
            let p = geometry.positions[i];
            // The shell normal points away from the head, wherever the strip points.
            assert!(out.dot(p - Vec3::new(0.0, p.y.min(1.6), 0.0)) > 0.0, "{i}");
            assert!((0.0..=1.0).contains(&s[3]));
        }
        let light = |strip: usize| a.shells[strip * 8][3];
        // The outer strips take the light, the buried ones less of it.
        assert!(light(0) > 0.9, "{}", light(0));
        assert!(light(2) < 0.5 * light(0), "{} {}", light(2), light(0));
    }

    #[test]
    fn a_distant_vertex_does_not_grow_the_map() {
        // A damaged file can hold any finite position.
        let mut geometry = RenderGeometry::default();
        for k in 0..12 {
            let turn = k as f32 * 0.5;
            let rise = 0.3 + 0.1 * k as f32;
            let out = Vec3::new(turn.cos() * rise.cos(), rise.sin(), turn.sin() * rise.cos());
            strip(&mut geometry, Vec3::Y * 1.6 + out * 0.09, 4, false);
        }
        for far in [Vec3::new(0.0, -1e9, 0.0), Vec3::new(1e12, 0.0, -1e12)] {
            // The tip of a strip, so the roots still describe a head.
            geometry.positions[7] = far;
            let a = strand_attributes(&geometry, &one_tile());
            assert!(a.shells.iter().flatten().all(|v| v.is_finite()));
            assert!(a.strands.iter().flatten().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn the_map_finds_the_edge_of_the_hair_but_not_the_part() {
        // A patch of hair on a head, 6 mm wide strips side by side, that ends at
        // x = -0.05 and x = 0.05 and has a part of 8 mm at x = 0.
        let shell = Shell {
            center: Vec3::new(0.0, 1.5, 0.0),
            radius: 0.09,
        };
        let mut geometry = RenderGeometry::default();
        let on = |x: f32, y: f32| Vec3::new(x, 1.5 + y, (0.09f32.powi(2) - x * x).sqrt());
        for k in 0..16 {
            let x = -0.05 + 0.006 * k as f32 + if k < 8 { 0.0 } else { 0.004 };
            let first = geometry.positions.len() as u32;
            for (x, y) in [(x, 0.0), (x + 0.006, 0.0), (x, -0.12), (x + 0.006, -0.12)] {
                geometry.positions.push(on(x, y));
            }
            let quad = [0, 2, 1, 1, 2, 3].map(|i| first + i);
            geometry.indices.extend(quad);
        }
        let near = |cover: f32| {
            let map = HairMap::new(shell, &geometry, |_| cover);
            move |x: f32| map.edge(on(x, -0.06), Vec3::NEG_Y)
        };
        let hair = near(0.7);
        for edge in [-0.05f32, 0.05] {
            let inside = |d: f32| hair(edge - d.copysign(edge));
            assert!(inside(0.0) > 0.75, "{edge}: {}", inside(0.0));
            let half = inside(0.4 * EDGE_BAND);
            assert!(half > 0.3 && half < 0.9, "{edge}: {half}");
            let past = inside(1.6 * EDGE_BAND);
            assert!(past < 0.05, "{edge}: {past}");
        }
        for x in [-0.006, 0.0, 0.006] {
            assert!(hair(x) < 0.05, "the part at {x}: {}", hair(x));
        }
        // Flyaways cover too little of the skin to count as hair.
        assert!(near(0.1)(0.02) > 0.95);
    }
}

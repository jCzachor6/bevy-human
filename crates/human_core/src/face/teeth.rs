//! The teeth and the gums.
//!
//! The program `teeth.ips` lists the crowns of both arches, and `scripts/build-ips.sh` keeps the lists of
//! a few variants in this crate. This module sets the crowns side by side on the upper arch of the
//! fitted head, lofts each of them from its rings, and lays the gum around their necks. The
//! lower arch follows the upper one: its front teeth stand behind the upper front teeth.
use super::{Surface, error, grid, group, strands};
use crate::{
    HumanResult, Quat, Vec2, Vec3,
    geometry::BaseModel,
    lod::DetailLevel,
    profile::hm08::{LOWER_TEETH, UPPER_TEETH},
    recipe::{Face, FaceInput},
};
use std::{
    f32::consts::{PI, TAU},
    sync::OnceLock,
};

/// The teeth of one half of an arch.
const TEETH: usize = 7;
const RINGS: usize = 10;
/// The vertices of a ring. The first half is the side of the lip.
const AROUND: usize = 16;
const CROWN: usize = RINGS * AROUND + 1;
/// The columns of the gum for each tooth, and its rows on each side of the teeth.
const COLUMNS: usize = 6;
const ROWS: usize = 5;
const GUM_COLUMNS: usize = 2 * TEETH * COLUMNS + 1;
const VERTICES: usize = 2 * (2 * TEETH * CROWN + 2 * ROWS * GUM_COLUMNS);

/// The length of one half of the arch that the crowns are made for, in millimeters.
const HALF_ARCH: f32 = 61.;
/// How far the lower front teeth and the lower molars stand behind the upper ones, in millimeters.
const OVERJET: [f32; 2] = [3.3, 2.2];
/// The part of its width after which the next crown begins: neighbors touch each other.
const CONTACT: f32 = 0.965;
/// The jaws of a calm face hang a little apart behind closed lips: the lower teeth end this far below
/// the edge of the upper ones.
const APART: f32 = 0.6;

/// One crown. The lengths are in millimeters and the angles in radians.
#[derive(Clone, Copy, Debug, Default)]
struct Crown {
    width: f32,
    height: f32,
    depth: f32,
    /// How much shorter it is than the first tooth.
    lift: f32,
    kind: usize,
    /// How far it stands out of the arch.
    out: f32,
    lean: f32,
    turn: f32,
}

/// The lists of one variant.
#[derive(Debug, Default)]
struct Shapes {
    crowns: Vec<Crown>,
    /// Ten rings for each kind of tooth: the height, half of the width, the front and the back, as
    /// shares of the crown.
    rings: Vec<[f32; 4]>,
    /// For each kind: the number of points of its edge, how far the edge goes back at the side of the
    /// middle of the face and at the other side, and the exponent of its outline.
    edges: Vec<[f32; 4]>,
    /// For each kind: how near to the front its sides touch the next crowns.
    sides: Vec<f32>,
    /// For each arch: how far the gum reaches between two crowns, the thickness of its margin,
    /// its height, and how far it swells over the roots.
    gums: Vec<[f32; 4]>,
}

fn shapes(variant: usize) -> &'static Shapes {
    static SHAPES: OnceLock<[Shapes; strands::VARIANTS]> = OnceLock::new();
    let all = SHAPES.get_or_init(|| {
        let table = include_str!("../../programs/teeth.shapes");
        let [
            mut crowns,
            mut places,
            mut rings,
            mut edges,
            mut sides,
            mut gums,
        ] = ["crowns", "places", "rings", "edges", "sides", "gums"]
            .map(|name| strands::lists(table, name));
        let four = |row: &Vec<f32>| [row[0], row[1], row[2], row[3]];
        std::array::from_fn(|variant| {
            let places = std::mem::take(&mut places[variant]);
            Shapes {
                crowns: std::mem::take(&mut crowns[variant])
                    .iter()
                    .zip(&places)
                    .map(|(size, place)| Crown {
                        width: size[0] / 100.,
                        height: size[1] / 100.,
                        depth: size[2] / 100.,
                        lift: size[3] / 100.,
                        kind: place[0] as usize,
                        out: place[1] / 100.,
                        lean: (place[2] / 10.).to_radians(),
                        turn: (place[3] / 10.).to_radians(),
                    })
                    .collect(),
                rings: std::mem::take(&mut rings[variant])
                    .iter()
                    .map(|row| four(row).map(|v| v / 1000.))
                    .collect(),
                edges: std::mem::take(&mut edges[variant])
                    .iter()
                    .map(|row| [row[0], row[1] / 100., row[2] / 100., row[3] / 100.])
                    .collect(),
                sides: std::mem::take(&mut sides[variant])
                    .iter()
                    .map(|row| row[0] / 1000.)
                    .collect(),
                gums: std::mem::take(&mut gums[variant])
                    .iter()
                    .map(|row| four(row).map(|v| v / 100.))
                    .collect(),
            }
        })
    });
    &all[variant % strands::VARIANTS]
}

/// One half of an arch seen from below: the line along the front of its teeth, from the middle to the back.
struct Line {
    points: Vec<Vec3>,
    lengths: Vec<f32>,
}

impl Line {
    fn new(points: Vec<Vec3>) -> Self {
        let mut lengths = vec![0.];
        for pair in points.windows(2) {
            lengths.push(lengths[lengths.len() - 1] + pair[0].distance(pair[1]));
        }
        Self { points, lengths }
    }

    /// A smooth line through a few points. The other half of the arch is its mirror image, so it is square
    /// to the middle of the face.
    fn through(points: &[Vec3]) -> Self {
        const STEPS: usize = 8;
        let last = points.len() - 1;
        let at = |i: isize| match i {
            -1 => Vec3::new(2. * points[0].x - points[1].x, 0., points[1].z),
            i if i as usize > last => 2. * points[last] - points[last - 1],
            i => points[i as usize],
        };
        let mut out = Vec::with_capacity(last * STEPS + 1);
        for i in 0..last as isize {
            let [a, b, c, d] = [-1, 0, 1, 2].map(|k| at(i + k));
            for step in 0..STEPS {
                let t = step as f32 / STEPS as f32;
                out.push(
                    0.5 * (2. * b
                        + (c - a) * t
                        + (2. * a - 5. * b + 4. * c - d) * (t * t)
                        + (3. * b - a - 3. * c + d) * (t * t * t)),
                );
            }
        }
        out.push(points[last]);
        Self::new(out)
    }

    fn length(&self) -> f32 {
        self.lengths[self.lengths.len() - 1]
    }

    /// The place and the direction at a length from the middle. The line goes on straight behind its end.
    fn at(&self, length: f32) -> (Vec3, Vec3) {
        let next = self.lengths.partition_point(|l| *l <= length);
        let next = next.clamp(1, self.points.len() - 1);
        let [a, b] = [next - 1, next].map(|i| self.points[i]);
        let along = (b - a).normalize_or(Vec3::X);
        (a + along * (length - self.lengths[next - 1]), along)
    }

    /// The line at a distance inside this one, which changes from its start to its end.
    fn inside(&self, side: f32, [start, end]: [f32; 2]) -> Self {
        let count = self.points.len();
        let points = (0..count)
            .map(|i| {
                let along = self.points[(i + 1).min(count - 1)] - self.points[i.saturating_sub(1)];
                // The first direction is that of the smooth line across the middle.
                let along = if i == 0 { Vec3::X * side } else { along };
                let out = outward(along.normalize_or(Vec3::X), side);
                let share = self.lengths[i] / self.length();
                self.points[i] - out * (start + (end - start) * share)
            })
            .collect();
        Self::new(points)
    }
}

/// The direction to the lips at a place of an arch. `side` is 1 for the left half.
fn outward(along: Vec3, side: f32) -> Vec3 {
    along.cross(Vec3::Y) * side
}

/// A crown on its place: its neck and the directions along the arch, to the lips and to the edge.
struct Stand {
    neck: Vec3,
    along: Vec3,
    out: Vec3,
    down: Vec3,
    /// Half of the width, the height and half of the depth in meters.
    size: Vec3,
    kind: usize,
    /// How near to the front the sides touch the next crowns.
    sides: f32,
}

impl Stand {
    /// `tip` is the height of the edge of the first tooth, and `up` the direction to the gum.
    fn new(
        crown: &Crown,
        sides: f32,
        line: &Line,
        length: f32,
        side: f32,
        [tip, up, mm]: [f32; 3],
    ) -> Self {
        let mm = 0.001 * mm;
        let size = mm * Vec3::new(0.5 * crown.width, crown.height, 0.5 * crown.depth);
        let (place, along) = line.at(length);
        let out = outward(along, side);
        // The line touches the crown where its front stands out most.
        let middle = place + out * (mm * crown.out - size.z);
        // A lean turns the edge to the lips, about the middle of the crown.
        let lean = Quat::from_axis_angle(along * side, -up * crown.lean);
        let down = lean * (Vec3::NEG_Y * up);
        let turn = Quat::from_axis_angle(down, crown.turn * side);
        let level = Vec3::new(down.x, 0., down.z) * (0.5 * size.y);
        let edge = Vec3::new(middle.x, tip + up * mm * crown.lift, middle.z) + level;
        Self {
            neck: edge - down * size.y,
            along: turn * along,
            out: turn * (lean * out),
            down,
            size,
            kind: crown.kind,
            sides,
        }
    }

    /// The surface at a ring. `across` runs from the side of the middle of the face (-1) to that of the
    /// next tooth (1), and `front` from the tongue (-1) to the lips (1).
    fn point(&self, ring: &[f32; 4], across: f32, front: f32, back: f32) -> Vec3 {
        let [height, half, lips, tongue] = *ring;
        // The widest place lies near the lips, so the lines between two teeth are shallow.
        let side = self.sides * lips;
        let reach = if front > 0. { lips } else { tongue + 2. * side };
        let out = side + front * (reach - side);
        self.neck
            + self.along * (across * half * self.size.x)
            + self.out * (out * self.size.z)
            + self.down * (height * self.size.y - back)
    }
}

/// How far the edge of a crown goes back at a place across it, from the side of the middle of the face (-1)
/// to the other one: not at its points, and all the way between and beside them.
fn edge([points, near, far, _]: [f32; 4], across: f32) -> f32 {
    let way = if across < 0. { near } else { far };
    way * match points as u32 {
        0 => across.powi(4),
        1 => across.abs().powf(1.4),
        _ => 1. - (PI * across).sin().abs(),
    }
}

/// How worn the teeth are, from 0 to 1: see [`resolved`](super::resolved).
fn wear(face: &Face) -> f32 {
    match face.teeth.inputs.get("wear") {
        Some(FaceInput::Number(wear)) => *wear as f32,
        _ => 0.,
    }
}

/// The numbers that change the mesh.
pub(super) fn values(face: &Face) -> Vec<(&'static str, f32)> {
    vec![("wear", wear(face))]
}

pub(super) fn build(model: &BaseModel, positions: &[Vec3], face: &Face) -> HumanResult<Surface> {
    let seed = super::FaceKind::Teeth.seed(face) as usize;
    let wear = wear(face);
    // Each half of the mouth has teeth of its own.
    let shapes = [0, 1].map(|half| shapes(seed + half));
    let (columns, tip) = arch(model, positions)?;
    let middle = columns.len() / 2;
    // The halves from the middle to the back, the right one first.
    let halves = [-1f32, 1.].map(|side| {
        let mut half: Vec<Vec3> = if side < 0. {
            columns[..=middle].iter().rev().copied().collect()
        } else {
            columns[middle..].to_vec()
        };
        half.iter_mut().for_each(|p| p.y = 0.);
        Line::through(&half)
    });
    let mm = 0.5 * (halves[0].length() + halves[1].length()) * 1000. / HALF_ARCH;
    let mut surface = Surface::default();
    let mut stands = Vec::with_capacity(4 * TEETH);
    for (jaw, name) in [UPPER_TEETH, LOWER_TEETH].into_iter().enumerate() {
        // The helper of an arch goes with its bone: all vertices of the arch take the same one.
        let source = group(model, name)?;
        let source = *source
            .iter()
            .min_by(|a, b| {
                let x = |i: u32| model.logical_positions[i as usize].x.abs();
                x(**a).total_cmp(&x(**b))
            })
            .expect("a group is not empty");
        let up = if jaw == 0 { 1. } else { -1. };
        let tip = tip - 0.001 * mm * if jaw == 0 { 0. } else { APART };
        for ((line, side), shapes) in halves.iter().zip([-1f32, 1.]).zip(shapes) {
            let inside = OVERJET.map(|way| 0.001 * mm * way);
            let line = if jaw == 0 {
                line.inside(side, [0.; 2])
            } else {
                line.inside(side, inside)
            };
            // The first teeth of both halves press against each other in the middle.
            let mut length = -0.0002 * mm;
            for (k, crown) in shapes.crowns[jaw * TEETH..][..TEETH].iter().enumerate() {
                let width = 0.001 * mm * crown.width;
                let place = length + 0.5 * CONTACT * width;
                // Long use takes a part of the edge away. The tooth grows after it.
                let crown = Crown {
                    height: crown.height * (1. - 0.08 * wear),
                    ..*crown
                };
                let sides = shapes.sides[crown.kind];
                let stand = Stand::new(&crown, sides, &line, place, side, [tip, up, mm]);
                length += CONTACT * width;
                loft(&mut surface, shapes, &stand, [jaw, k], wear, source);
                stands.push(stand);
            }
        }
    }
    for jaw in 0..2 {
        // From the last tooth of the right half over the middle to the last one of the left half.
        let [right, left] = [0, 1].map(|half| &stands[(2 * jaw + half) * TEETH..][..TEETH]);
        let source = surface.sources[jaw * 2 * TEETH * CROWN];
        gum(&mut surface, shapes[0], [right, left], jaw, mm, source);
    }
    surface.smooth(0);
    Ok(surface)
}

/// The front line of the upper arch from the right end to the left end, and the height of its edge in the
/// middle. The helper of the arch has three rows on the outside, from the gum to the edge,
/// and one inside.
pub(crate) fn arch(model: &BaseModel, positions: &[Vec3]) -> HumanResult<(Vec<Vec3>, f32)> {
    let mut rows = grid(model, UPPER_TEETH)?;
    // Columns run along the arch: there are more of them than rows.
    if rows.len() > rows[0].len() {
        rows = (0..rows[0].len())
            .map(|column| rows.iter().map(|row| row[column]).collect())
            .collect();
    }
    let columns = rows[0].len();
    if rows.len() != 4 || columns < 5 || columns.is_multiple_of(2) {
        return Err(error(format!(
            "the group {UPPER_TEETH} is not a strip of four rows"
        )));
    }
    // The inside is the narrowest row. It is the last row.
    let rest = &model.logical_positions;
    let width = |row: &Vec<u32>| {
        let x = row.iter().map(|vertex| rest[*vertex as usize].x.abs());
        x.fold(0f32, f32::max)
    };
    if width(&rows[0]) < width(&rows[3]) {
        rows.reverse();
    }
    let at = |row: usize, column: usize| positions[rows[row][column] as usize];
    let mut line: Vec<Vec3> = (0..columns)
        .map(|column| (0..3).map(|row| at(row, column)).sum::<Vec3>() / 3.)
        .collect();
    if line[0].x > line[columns - 1].x {
        line.reverse();
    }
    Ok((line, at(2, columns / 2).y))
}

/// The rings of one crown, closed at the biting face.
fn loft(
    surface: &mut Surface,
    shapes: &Shapes,
    stand: &Stand,
    [jaw, place]: [usize; 2],
    wear: f32,
    source: u32,
) {
    let first = surface.positions.len();
    let first_index = surface.indices.len();
    let rings = &shapes.rings[stand.kind * RINGS..][..RINGS];
    let own = shapes.edges[stand.kind];
    let square = own[3];
    let uv = |across: f32, height: f32| {
        // The side of the middle of the face is the right edge of the cell.
        let u = (TEETH - place) as f32 + 0.5 - 0.46 * across;
        let v = jaw as f32 + 0.016 + 0.968 * height.clamp(0., 1.);
        Vec2::new(u / 8., v / 2.)
    };
    for ring in rings {
        let edge_share = strands::smooth(0.45, 1., ring[0]);
        for i in 0..AROUND {
            let (sin, cos) = (TAU * i as f32 / AROUND as f32).sin_cos();
            let round = |v: f32| v.signum() * v.abs().powf(2. / square);
            let (across, front) = (round(cos), if sin.abs() < 1e-5 { 0. } else { round(sin) });
            // The list has the way for a crown of 10 mm, and a worn edge is flat.
            let way = edge(own, across * ring[1]) * edge_share * (1. - 0.6 * wear);
            let way = 0.1 * way * stand.size.y;
            surface.push(
                stand.point(ring, across, front, way),
                uv(across * ring[1], ring[0]),
                source,
            );
        }
    }
    let last = first + (RINGS - 1) * AROUND;
    let middle = surface.positions[last..].iter().sum::<Vec3>() / AROUND as f32;
    let cap = surface.push(middle, uv(0., rings[RINGS - 1][0]), source);
    for ring in 0..RINGS - 1 {
        for i in 0..AROUND {
            let at = |ring: usize, i: usize| (first + ring * AROUND + i % AROUND) as u32;
            let [a, b, c, d] = [
                at(ring, i),
                at(ring, i + 1),
                at(ring + 1, i + 1),
                at(ring + 1, i),
            ];
            surface.indices.extend([a, b, c, a, c, d]);
        }
    }
    for i in 0..AROUND {
        let at = |i: usize| (last + i % AROUND) as u32;
        surface.indices.extend([at(i), at(i + 1), cap]);
    }
    // The halves of the arch and both arches are mirror images: turn the triangles to the outside.
    let centre = surface.positions[first..].iter().sum::<Vec3>() / CROWN as f32;
    let volume: f32 = surface.indices[first_index..]
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| surface.positions[i as usize] - centre);
            a.dot(b.cross(c))
        })
        .sum();
    if volume < 0. {
        super::flip(&mut surface.indices, first_index);
    }
}

/// The gum of one arch: a sheet on the side of the lips and one on the side of the tongue.
fn gum(
    surface: &mut Surface,
    shapes: &Shapes,
    [right, left]: [&[Stand]; 2],
    jaw: usize,
    mm: f32,
    source: u32,
) {
    let [between, margin, height, swell] = shapes.gums[jaw].map(|v| v * 0.001 * mm);
    // The stands in the order of the columns, and whether their way along the arch is the way of the columns.
    let row: Vec<(&Stand, f32)> = right
        .iter()
        .rev()
        .map(|stand| (stand, -1.))
        .chain(left.iter().map(|stand| (stand, 1.)))
        .collect();
    for front in [1f32, -1.] {
        // Height over the margin of the neck, distance from the crown, and the place in the image.
        let column = |stand: &Stand, across: f32| -> [Vec3; ROWS] {
            let ring = &shapes.rings[stand.kind * RINGS + 1];
            let side = across.abs();
            // The gum goes over the neck of a crown and fills the space between two crowns, as far
            // to the front as they touch each other.
            let rise = between * side.powf(2.4);
            let touch = if front > 0. { stand.sides + 0.08 } else { 0.38 };
            let bow = 1. - (1. - touch) * side.powf(2.6);
            let reach = if front > 0. { ring[2] } else { ring[3] } * stand.size.z;
            let at = |down: f32, out: f32| {
                stand.neck
                    + stand.along * (across * stand.size.x)
                    + stand.out * (front * out)
                    + stand.down * down
            };
            [
                at(rise + 0.35 * margin, reach * bow + 0.10 * margin),
                at(rise - 1.1 * margin, reach * bow + margin),
                at(
                    0.3 * rise - 0.32 * height,
                    reach * (0.55 + 0.45 * bow) + swell * (1. - side) + 0.6 * margin,
                ),
                at(-0.66 * height, reach * 0.86 + 0.2 * margin),
                at(-height, reach * 0.45),
            ]
        };
        let first = surface.positions.len();
        let mut columns: Vec<[Vec3; ROWS]> = Vec::with_capacity(GUM_COLUMNS);
        for (i, (stand, way)) in row.iter().enumerate() {
            for step in 0..COLUMNS {
                let across = 2. * step as f32 / COLUMNS as f32 - 1.;
                let mut own = column(stand, way * across);
                if step == 0
                    && let Some((before, way)) = i.checked_sub(1).map(|i| row[i])
                {
                    // Two crowns share the gum between them.
                    let other = column(before, way);
                    own.iter_mut()
                        .zip(other)
                        .for_each(|(a, b)| *a = 0.5 * (*a + b));
                }
                columns.push(own);
            }
        }
        let (last, way) = row[row.len() - 1];
        columns.push(column(last, way));
        for (level, v) in [0.012, 0.07, 0.26, 0.62, 0.97].into_iter().enumerate() {
            for (i, column) in columns.iter().enumerate() {
                // The picture of the gum goes back and forth, so it has no seam.
                let u = 0.5 - 0.42 * (PI * i as f32 / COLUMNS as f32).cos();
                surface.push(column[level], Vec2::new(u / 8., v), source);
            }
        }
        let first_index = surface.indices.len();
        for level in 0..ROWS - 1 {
            for i in 0..GUM_COLUMNS - 1 {
                let a = (first + level * GUM_COLUMNS + i) as u32;
                let (b, c, d) = (a + 1, a + GUM_COLUMNS as u32 + 1, a + GUM_COLUMNS as u32);
                surface.indices.extend([a, b, c, a, c, d]);
            }
        }
        if (front > 0.) != (jaw == 0) {
            super::flip(&mut surface.indices, first_index);
        }
    }
}

/// The triangles at a level of detail, over the vertices of the full mesh. The back of the crowns and the
/// gum of the tongue are the first to go. `None` for another mesh.
pub(crate) fn reduced(vertices: usize, indices: &[u32], level: DetailLevel) -> Option<Vec<u32>> {
    if vertices != VERTICES {
        return None;
    }
    // The rings, the vertices around a ring, and the teeth of a half that stay.
    let (rings, around, teeth): (&[usize], &[usize], usize) = match level {
        DetailLevel::L0 => return Some(indices.to_vec()),
        DetailLevel::L1 => (&[1, 4, 7, 9], &[0, 1, 3, 4, 5, 7, 8, 11, 13], TEETH),
        DetailLevel::L2 => (&[1, 5, 8], &[0, 3, 5, 8], 5),
        DetailLevel::L3 => (&[1, 8], &[0, 4, 8], 3),
    };
    let closed = level == DetailLevel::L1;
    let mut out = Vec::new();
    for tooth in (0..4 * TEETH).filter(|tooth| tooth % TEETH < teeth) {
        let first = (tooth * CROWN) as u32;
        // The first triangle of the full crown tells which way its triangles turn.
        let turned = {
            let crown = &indices[tooth * (RINGS * AROUND * 6 - AROUND * 3)..][..3];
            crown[1] != first + 1
        };
        let mut push = |triangle: [u32; 3]| {
            let [a, b, c] = triangle;
            out.extend(if turned { [a, c, b] } else { [a, b, c] });
        };
        let at = |ring: usize, i: usize| {
            first + (rings[ring] * AROUND + around[i % around.len()]) as u32
        };
        let steps = around.len() - usize::from(!closed);
        for i in 0..steps {
            for ring in 0..rings.len() - 1 {
                let [a, b, c, d] = [
                    at(ring, i),
                    at(ring, i + 1),
                    at(ring + 1, i + 1),
                    at(ring + 1, i),
                ];
                push([a, b, c]);
                push([a, c, d]);
            }
            if closed {
                push([
                    at(rings.len() - 1, i),
                    at(rings.len() - 1, i + 1),
                    first + CROWN as u32 - 1,
                ]);
            }
        }
    }
    if level <= DetailLevel::L2 {
        // The gum of the lips.
        let step = if level == DetailLevel::L1 { 3 } else { COLUMNS };
        for jaw in 0..2 {
            let first = 4 * TEETH * CROWN + 2 * jaw * ROWS * GUM_COLUMNS;
            for pair in [0, 2, 4].windows(2) {
                for i in (0..GUM_COLUMNS - 1).step_by(step) {
                    let at = |row: usize, i: usize| (first + row * GUM_COLUMNS + i) as u32;
                    let [a, b, c, d] = [
                        at(pair[0], i),
                        at(pair[0], i + step),
                        at(pair[1], i + step),
                        at(pair[1], i),
                    ];
                    let quad = [a, b, c, a, c, d];
                    let turned = [a, c, b, a, d, c];
                    out.extend(if jaw == 0 { quad } else { turned });
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AssetId, ContentDigest,
        geometry::{Corner, Polygon},
        lod::{SurfaceKind, reduce},
    };

    /// Helper strips of four rows by nine columns around a parabola, as deep as an arch of teeth.
    fn mouth() -> BaseModel {
        let (mut positions, mut polygons) = (Vec::new(), Vec::new());
        let mut groups = std::collections::BTreeMap::new();
        for (name, up) in [(UPPER_TEETH, 1f32), (LOWER_TEETH, -1.)] {
            let first = positions.len() as u32;
            for (out, rise) in [(1., 0.016), (1., 0.008), (1., 0.), (0.7, 0.008)] {
                for column in -4i32..=4 {
                    let x = 0.0075 * column as f32;
                    let z = 0.1 - 55. * x * x;
                    positions.push(Vec3::new(out * x, 1.6 + up * rise, z - 0.02 * (1. - out)));
                }
            }
            for row in 0..3 {
                for column in 0..8 {
                    let a = first + row * 9 + column;
                    polygons.push(Polygon {
                        corners: [a, a + 1, a + 10, a + 9]
                            .map(|logical_vertex| Corner {
                                logical_vertex,
                                uv: 0,
                            })
                            .to_vec(),
                        group: name.to_owned(),
                    });
                }
            }
            groups.insert(name.to_owned(), (first..first + 36).collect());
        }
        BaseModel {
            id: AssetId::new("test.pack/models/base").unwrap(),
            digest: ContentDigest([0; 32]),
            logical_positions: positions,
            uvs: vec![Vec2::ZERO],
            polygons,
            groups,
            visible_body_vertices: Vec::new(),
        }
    }

    #[test]
    fn the_lists_have_fourteen_crowns_and_ten_rings_for_each_kind() {
        for variant in 0..strands::VARIANTS {
            let shapes = shapes(variant);
            assert_eq!(shapes.crowns.len(), 2 * TEETH);
            assert_eq!((shapes.edges.len(), shapes.sides.len()), (5, 5));
            assert_eq!((shapes.rings.len(), shapes.gums.len()), (5 * RINGS, 2));
            assert!(shapes.crowns.iter().all(|crown| crown.kind < 5));
        }
    }

    #[test]
    fn the_crowns_stand_side_by_side_and_the_lower_ones_behind_the_upper_ones() {
        let model = mouth();
        let surface = build(&model, &model.logical_positions, &Face::default()).unwrap();
        assert_eq!(surface.positions.len(), VERTICES);
        assert!(surface.normals.iter().all(|n| n.is_normalized()));
        let middle = |jaw: usize, half: usize, k: usize| {
            let first = ((2 * jaw + half) * TEETH + k) * CROWN;
            surface.positions[first..first + CROWN].iter().sum::<Vec3>() / CROWN as f32
        };
        for jaw in 0..2 {
            for (half, side) in [-1f32, 1.].into_iter().enumerate() {
                for k in 0..TEETH - 1 {
                    let [a, b] = [k, k + 1].map(|k| middle(jaw, half, k));
                    assert!(side * a.x > 0.);
                    let gap = Vec2::new(a.x - b.x, a.z - b.z).length();
                    assert!((0.004..0.012).contains(&gap), "{jaw} {k}: {gap}");
                }
            }
        }
        let tip = |jaw: usize| surface.positions[2 * jaw * TEETH * CROWN + CROWN - 1];
        assert!((tip(1).y - tip(0).y).abs() < 0.0015 && tip(1).z < tip(0).z - 0.0015);
        // Another seed gives other teeth, and a helper of another shape is an error.
        let face = Face {
            seed: 1,
            ..Face::default()
        };
        let other = build(&model, &model.logical_positions, &face).unwrap();
        assert_ne!(surface.positions, other.positions);
        let mut bad = model.clone();
        bad.polygons.truncate(8);
        assert!(build(&bad, &bad.logical_positions, &face).is_err());
    }

    #[test]
    fn every_level_of_detail_keeps_the_front_teeth_and_the_way_they_face() {
        let model = mouth();
        let surface = build(&model, &model.logical_positions, &Face::default()).unwrap();
        let geometry = surface
            .finish(super::super::FaceKind::Teeth, Vec::new())
            .geometry;
        let kind = SurfaceKind::Face(super::super::FaceKind::Teeth);
        let mut last = usize::MAX;
        for level in DetailLevel::ALL {
            let g = reduce(&geometry, &[], kind, level).unwrap().geometry;
            assert!(g.indices.len() < last, "{level:?}");
            last = g.indices.len();
            let front = (0..g.positions.len())
                .max_by(|a, b| g.positions[*a].z.total_cmp(&g.positions[*b].z))
                .unwrap();
            assert!(g.normals[front].z > 0.7, "{level:?}: {}", g.normals[front]);
        }
    }
}

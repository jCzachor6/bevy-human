//! Eyes, eyelashes and eyebrows built in code on the fitted body.
//!
//! One image paints each part. The image shows the part on the right side of the
//! character, seen from the front: its right edge is at the nose. Each part is built
//! on the right side with that image and again on the left side with the mirror image.
//! Each side is built on its own anchors, so a face that is not symmetric keeps its
//! shape. The base model supplies only anchors: the eye helper spheres give the place
//! and size of the eyes, the lash helper strips give the lid lines, and the skin above
//! the eye carries the brow.

use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::{BaseModel, Polygon, RenderGeometry},
    recipe::{Face, FacePart},
    rig::Influence,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// The package name of the parts and materials that this module makes.
pub const PACKAGE: &str = "human.face";
/// Iris radius in the eye image, as a part of the image width. `pupil.ips` draws an
/// iris of 40 pixels on a canvas of 256.
pub const IRIS_UV_RADIUS: f32 = 40.0 / 256.0;
/// Angle from the gaze axis that the iris covers on the eyeball, in radians.
const IRIS_ANGLE: f32 = 0.5;
/// The brow patch on the rest body, in meters: from the face centre outward, and above
/// the eye centre.
const BROW_NEAR: f32 = 0.006;
const BROW_WIDTH: f32 = 0.056;
const BROW_LOW: f32 = 0.010;
/// The brow image is 256 by 96 pixels.
const BROW_HEIGHT: f32 = BROW_WIDTH * 96.0 / 256.0;
/// Distance of the brow shell from the skin.
const BROW_LIFT: f32 = 0.0006;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FaceKind {
    Eyes,
    Lashes,
    Eyebrows,
}

/// The value that a recipe can give to one input of a face part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputKind {
    /// A colour as `#rrggbb`.
    Color,
    /// A number in an inclusive range.
    Number { min: f64, max: f64 },
}

const fn number(min: f64, max: f64) -> InputKind {
    InputKind::Number { min, max }
}

// These tables agree with the inputs that the programs in `assets/ips` declare.
// A test of the `human_face` crate compares them.
const EYE_INPUTS: &[(&str, InputKind)] =
    &[("iris", InputKind::Color), ("pupil", number(0.15, 0.8))];
const LASH_INPUTS: &[(&str, InputKind)] = &[
    ("tint", InputKind::Color),
    ("length", number(0.5, 1.2)),
    ("fullness", number(0.5, 1.5)),
];
const BROW_INPUTS: &[(&str, InputKind)] = &[
    ("tint", InputKind::Color),
    ("thickness", number(0.5, 1.5)),
    ("arch", number(0.3, 1.5)),
];

/// The compiled Infinite Props program that paints one part. The sources are in
/// `assets/ips` of the repository; `scripts/build-ips.sh` compiles them. This crate
/// does not run a program: the crate `human_face` does.
pub fn program(kind: FaceKind) -> &'static [u8] {
    match kind {
        FaceKind::Eyes => include_bytes!("../programs/pupil.iprop"),
        FaceKind::Lashes => include_bytes!("../programs/lashes.iprop"),
        FaceKind::Eyebrows => include_bytes!("../programs/eyebrows.iprop"),
    }
}

/// The content digest of the compiled program of one part. It is part of the build
/// key of each human that has the part, as the content digest of each package is.
pub fn program_digest(kind: FaceKind) -> ContentDigest {
    static DIGESTS: OnceLock<[ContentDigest; 3]> = OnceLock::new();
    DIGESTS.get_or_init(|| FaceKind::ALL.map(|kind| ContentDigest::of(program(kind))))
        [kind as usize]
}

/// Read a colour as `#rrggbb`.
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut color = [0; 3];
    for (index, channel) in color.iter_mut().enumerate() {
        *channel = u8::from_str_radix(&digits[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(color)
}

impl FaceKind {
    pub const ALL: [Self; 3] = [Self::Eyes, Self::Lashes, Self::Eyebrows];

    pub fn name(self) -> &'static str {
        match self {
            Self::Eyes => "eyes",
            Self::Lashes => "lashes",
            Self::Eyebrows => "eyebrows",
        }
    }

    /// The identifier of the generated part.
    pub fn asset(self) -> AssetId {
        AssetId::new(format!("{PACKAGE}/parts/{}", self.name())).expect("constant identifier")
    }

    /// The identifier of the generated material. No package holds it.
    pub fn material(self) -> AssetId {
        AssetId::new(format!("{PACKAGE}/materials/{}", self.name())).expect("constant identifier")
    }

    pub fn from_material(id: &AssetId) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| &kind.material() == id)
    }

    pub fn part(self, face: &Face) -> &FacePart {
        match self {
            Self::Eyes => &face.eyes,
            Self::Lashes => &face.lashes,
            Self::Eyebrows => &face.eyebrows,
        }
    }

    /// The seed of this part: its own, or the seed of the face.
    pub fn seed(self, face: &Face) -> u32 {
        self.part(face).seed.unwrap_or(face.seed)
    }

    /// The inputs that a recipe can set for this part, by name. The part rolls each
    /// input that the recipe does not set from its seed.
    pub fn inputs(self) -> &'static [(&'static str, InputKind)] {
        match self {
            Self::Eyes => EYE_INPUTS,
            Self::Lashes => LASH_INPUTS,
            Self::Eyebrows => BROW_INPUTS,
        }
    }
}

fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanIncompatibleAsset, "/face", message)
}

/// Right is the side of negative X.
const SIDES: [(&str, f32); 2] = [("r", -1.0), ("l", 1.0)];

#[derive(Default)]
struct Surface {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    /// The body vertex each surface vertex takes its skin weights from.
    sources: Vec<u32>,
}

impl Surface {
    fn push(&mut self, position: Vec3, uv: Vec2, source: u32) -> u32 {
        self.positions.push(position);
        self.uvs.push(uv);
        self.sources.push(source);
        self.positions.len() as u32 - 1
    }

    /// Area-weighted normals of the vertices from `first` on.
    fn smooth(&mut self, first: usize) {
        self.normals.resize(self.positions.len(), Vec3::ZERO);
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| index as usize);
            if a < first {
                continue;
            }
            let face = (self.positions[b] - self.positions[a])
                .cross(self.positions[c] - self.positions[a]);
            for index in [a, b, c] {
                self.normals[index] += face;
            }
        }
        for normal in &mut self.normals[first..] {
            *normal = normal.normalize_or(Vec3::Z);
        }
    }

    fn part(
        self,
        kind: FaceKind,
        weights: Option<&[Vec<Influence>]>,
    ) -> HumanResult<GeneratedPart> {
        let skin_weights = match weights {
            Some(weights) => self
                .sources
                .iter()
                .map(|source| {
                    weights
                        .get(*source as usize)
                        .cloned()
                        .ok_or_else(|| error("a face anchor has no skin weights"))
                })
                .collect::<HumanResult<Vec<_>>>()?,
            None => Vec::new(),
        };
        let count = self.positions.len() as u32;
        Ok(GeneratedPart {
            asset: kind.asset(),
            material: kind.material(),
            geometry: RenderGeometry {
                positions: self.positions,
                normals: self.normals,
                uvs: self.uvs,
                indices: self.indices,
                render_to_logical: (0..count).collect(),
            },
            skin_weights,
        })
    }
}

/// True when the model has the anchors of the face parts.
pub fn supported(model: &BaseModel) -> bool {
    SIDES
        .iter()
        .all(|(side, _)| model.groups.contains_key(&format!("helper-{side}-eye")))
}

/// Build the enabled face parts on the fitted body. `positions` are the fitted logical
/// positions; `weights` are the logical influences of a fitted rig.
pub fn build(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
) -> HumanResult<Vec<GeneratedPart>> {
    if positions.len() != model.logical_positions.len() {
        return Err(error("the fitted body does not match the base model"));
    }
    let mut parts = Vec::new();
    if face.eyes.enabled {
        parts.push(eyes(model, positions)?.part(FaceKind::Eyes, weights)?);
    }
    if face.lashes.enabled {
        parts.push(lashes(model, positions)?.part(FaceKind::Lashes, weights)?);
    }
    if face.eyebrows.enabled {
        parts.push(eyebrows(model, positions)?.part(FaceKind::Eyebrows, weights)?);
    }
    Ok(parts)
}

fn group<'a>(model: &'a BaseModel, name: &str) -> HumanResult<&'a [u32]> {
    model
        .groups
        .get(name)
        .map(Vec::as_slice)
        .filter(|vertices| !vertices.is_empty())
        .ok_or_else(|| error(format!("the base model has no group {name}")))
}

fn mean(positions: &[Vec3], vertices: &[u32]) -> Vec3 {
    vertices
        .iter()
        .map(|index| positions[*index as usize])
        .sum::<Vec3>()
        / vertices.len() as f32
}

/// One sphere for each eye, with more rings at the front. The image centre is on the
/// gaze axis.
fn eyes(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Surface> {
    const RINGS: usize = 12;
    const SEGMENTS: usize = 20;
    let mut surface = Surface::default();
    for (side, sign) in SIDES {
        let helper = group(model, &format!("helper-{side}-eye"))?;
        let center = mean(positions, helper);
        let radius = helper
            .iter()
            .map(|index| positions[*index as usize].distance(center))
            .sum::<f32>()
            / helper.len() as f32;
        // All vertices of one helper have the same skin weights; the first names them.
        let pole = helper[0];
        // The eyes look straight to the front in the rest pose.
        let axis = Vec3::Z;
        let right = Vec3::Y.cross(axis).normalize_or(Vec3::X);
        let up = axis.cross(right);
        let first = surface.positions.len();
        let vertex = |surface: &mut Surface, angle: f32, turn: f32| {
            let direction =
                axis * angle.cos() + (right * turn.cos() + up * turn.sin()) * angle.sin();
            // The iris takes `IRIS_UV_RADIUS` of the image; the white takes the rest.
            let reach = if angle <= IRIS_ANGLE {
                angle / IRIS_ANGLE * IRIS_UV_RADIUS
            } else {
                IRIS_UV_RADIUS
                    + ((angle - IRIS_ANGLE) / (1.7 - IRIS_ANGLE)).min(1.0) * (0.5 - IRIS_UV_RADIUS)
            };
            // `right` is the direction of +X, which is the right of the image for an
            // observer in front. The left eye shows the mirror image.
            let uv = Vec2::new(0.5 - sign * reach * turn.cos(), 0.5 - reach * turn.sin());
            surface.push(center + direction * radius, uv, pole)
        };
        let front = vertex(&mut surface, 0.0, 0.0);
        let mut rings = Vec::new();
        for ring in 1..RINGS {
            let angle = std::f32::consts::PI * (ring as f32 / RINGS as f32).powf(1.5);
            rings.push(
                (0..SEGMENTS)
                    .map(|segment| {
                        let turn = std::f32::consts::TAU * segment as f32 / SEGMENTS as f32;
                        vertex(&mut surface, angle, turn)
                    })
                    .collect::<Vec<_>>(),
            );
        }
        let back = vertex(&mut surface, std::f32::consts::PI, 0.0);
        for segment in 0..SEGMENTS {
            let next = (segment + 1) % SEGMENTS;
            surface
                .indices
                .extend([front, rings[0][segment], rings[0][next]]);
            for pair in rings.windows(2) {
                let (a, b, c, d) = (
                    pair[0][segment],
                    pair[0][next],
                    pair[1][next],
                    pair[1][segment],
                );
                surface.indices.extend([a, d, c, a, c, b]);
            }
            let last = &rings[RINGS - 2];
            surface.indices.extend([last[segment], back, last[next]]);
        }
        for index in first..surface.positions.len() {
            surface
                .normals
                .push((surface.positions[index] - center).normalize_or(Vec3::Z));
        }
    }
    Ok(surface)
}

/// The quads of a group as a grid of vertices, by walking from one corner.
fn grid(model: &BaseModel, name: &str) -> HumanResult<Vec<Vec<u32>>> {
    let bad = || error(format!("the group {name} is not a grid of quads"));
    let quads: Vec<[u32; 4]> = model
        .polygons
        .iter()
        .filter(|polygon| polygon.group == name)
        .map(|polygon: &Polygon| {
            let corners: Vec<u32> = polygon.corners.iter().map(|c| c.logical_vertex).collect();
            <[u32; 4]>::try_from(corners).map_err(|_| bad())
        })
        .collect::<HumanResult<_>>()?;
    if quads.is_empty() {
        return Err(error(format!("the base model has no group {name}")));
    }
    let mut uses: BTreeMap<u32, usize> = BTreeMap::new();
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (index, quad) in quads.iter().enumerate() {
        for corner in 0..4 {
            *uses.entry(quad[corner]).or_default() += 1;
            let (a, b) = (quad[corner], quad[(corner + 1) % 4]);
            edges.entry((a.min(b), a.max(b))).or_default().push(index);
        }
    }
    let start = *uses
        .iter()
        .find(|(_, count)| **count == 1)
        .ok_or_else(bad)?
        .0;
    // The first row runs along the boundary from one corner to the next corner.
    let boundary = |a: u32, b: u32| {
        edges
            .get(&(a.min(b), a.max(b)))
            .is_some_and(|q| q.len() == 1)
    };
    let neighbours = |vertex: u32| {
        edges
            .keys()
            .filter(move |(a, b)| *a == vertex || *b == vertex)
            .map(move |(a, b)| if *a == vertex { *b } else { *a })
    };
    let mut row = vec![start];
    let mut current = neighbours(start)
        .find(|next| boundary(start, *next))
        .ok_or_else(bad)?;
    loop {
        row.push(current);
        if uses[&current] == 1 {
            break;
        }
        let previous = row[row.len() - 2];
        current = neighbours(current)
            .find(|next| *next != previous && boundary(current, *next) && !row.contains(next))
            .ok_or_else(bad)?;
        if row.len() > quads.len() + 1 {
            return Err(bad());
        }
    }
    // Each next row lies across the unused quads of the row before it.
    let mut used = BTreeSet::new();
    let mut rows = vec![row];
    while used.len() < quads.len() {
        let row = rows.last().expect("one row");
        let mut next = vec![0u32; row.len()];
        for column in 0..row.len() - 1 {
            let (a, b) = (row[column], row[column + 1]);
            let quad = edges[&(a.min(b), a.max(b))]
                .iter()
                .copied()
                .find(|index| !used.contains(index))
                .ok_or_else(bad)?;
            used.insert(quad);
            let corners = quads[quad];
            let at = corners.iter().position(|v| *v == a).ok_or_else(bad)?;
            let (across_a, across_b) = if corners[(at + 1) % 4] == b {
                (corners[(at + 3) % 4], corners[(at + 2) % 4])
            } else {
                (corners[(at + 1) % 4], corners[(at + 2) % 4])
            };
            next[column] = across_a;
            next[column + 1] = across_b;
        }
        rows.push(next);
        if rows.len() > quads.len() + 1 {
            return Err(bad());
        }
    }
    Ok(rows)
}

/// The two lash strips of each eye. The root row of each strip maps to the middle of
/// the image; the upper lashes use the top half, the lower lashes the bottom half.
/// The inner corner of each eye is at the right edge of the image.
fn lashes(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Surface> {
    let rest = &model.logical_positions;
    let mut surface = Surface::default();
    for (side, _) in SIDES {
        let eye = mean(rest, group(model, &format!("helper-{side}-eye"))?);
        let mut strips = Vec::new();
        for strip in 1..=2 {
            let mut rows = grid(model, &format!("helper-{side}-eyelashes-{strip}"))?;
            // Columns run along the lid: there are more of them than rows.
            if rows.len() > rows[0].len() {
                rows = (0..rows[0].len())
                    .map(|column| rows.iter().map(|row| row[column]).collect())
                    .collect();
            }
            // The root row is the row nearer to the eye.
            let near = |row: &Vec<u32>| mean(rest, row).distance(eye);
            if near(rows.last().expect("rows")) < near(&rows[0]) {
                rows.reverse();
            }
            // The first column is at the inner corner, nearer to the face centre.
            let last = rows[0].len() - 1;
            if rest[rows[0][0] as usize].x.abs() > rest[rows[0][last] as usize].x.abs() {
                for row in &mut rows {
                    row.reverse();
                }
            }
            let height = mean(rest, &rows[0]).y;
            strips.push((height, rows));
        }
        strips.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (index, (_, rows)) in strips.iter().enumerate() {
            let upper = index == 0;
            let first = surface.positions.len();
            let columns = rows[0].len();
            for (row_index, row) in rows.iter().enumerate() {
                let t = row_index as f32 / (rows.len() - 1) as f32;
                for (column, vertex) in row.iter().enumerate() {
                    // Columns run from the inner corner to the outer corner.
                    let u = 1.0 - column as f32 / (columns - 1) as f32;
                    let v = if upper {
                        0.488 - t * 0.46
                    } else {
                        0.516 + t * 0.45
                    };
                    surface.push(positions[*vertex as usize], Vec2::new(u, v), *vertex);
                }
            }
            for row in 0..rows.len() - 1 {
                for column in 0..columns - 1 {
                    let a = (first + row * columns + column) as u32;
                    let (b, c, d) = (a + 1, a + columns as u32 + 1, a + columns as u32);
                    surface.indices.extend([a, b, c, a, c, d]);
                }
            }
            surface.smooth(first);
        }
    }
    Ok(surface)
}

/// A thin shell over the skin above each eye. The image maps flat onto the rest body,
/// so it follows the skin through each body shape and pose. The inner end of each brow
/// is at the right edge of the image.
fn eyebrows(model: &BaseModel, positions: &[Vec3]) -> HumanResult<Surface> {
    let rest = &model.logical_positions;
    let mut surface = Surface::default();
    for (side, sign) in SIDES {
        let eye = mean(rest, group(model, &format!("helper-{side}-eye"))?);
        let place = |point: Vec3| {
            Vec2::new(
                1.0 - (point.x * sign - BROW_NEAR) / BROW_WIDTH,
                1.0 - (point.y - eye.y - BROW_LOW) / BROW_HEIGHT,
            )
        };
        let first = surface.positions.len();
        let mut local: BTreeMap<u32, u32> = BTreeMap::new();
        for polygon in model.polygons.iter().filter(|p| p.group == "body") {
            let corners: Vec<u32> = polygon.corners.iter().map(|c| c.logical_vertex).collect();
            let middle = mean(rest, &corners);
            let uv = place(middle);
            let inside = (-0.08..=1.08).contains(&uv.x)
                && (-0.2..=1.2).contains(&uv.y)
                && middle.z > eye.z - 0.02
                && corners.iter().all(|c| rest[*c as usize].x * sign > 0.0);
            if !inside {
                continue;
            }
            let ids: Vec<u32> = corners
                .iter()
                .map(|corner| {
                    *local.entry(*corner).or_insert_with(|| {
                        surface.push(
                            positions[*corner as usize],
                            place(rest[*corner as usize]),
                            *corner,
                        )
                    })
                })
                .collect();
            for corner in 1..ids.len() - 1 {
                surface
                    .indices
                    .extend([ids[0], ids[corner], ids[corner + 1]]);
            }
        }
        if local.is_empty() {
            return Err(error(
                "the base model has no skin above the eye for the brow",
            ));
        }
        surface.smooth(first);
        for index in first..surface.positions.len() {
            let normal = surface.normals[index];
            surface.positions[index] += normal * BROW_LIFT;
        }
    }
    Ok(surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContentDigest, geometry::Corner};

    fn model(
        positions: Vec<Vec3>,
        polygons: Vec<Polygon>,
        groups: &[(&str, Vec<u32>)],
    ) -> BaseModel {
        BaseModel {
            id: AssetId::new("test.pack/models/base").unwrap(),
            digest: ContentDigest([0; 32]),
            logical_positions: positions,
            uvs: vec![Vec2::ZERO],
            polygons,
            groups: groups
                .iter()
                .map(|(name, vertices)| ((*name).to_owned(), vertices.clone()))
                .collect(),
            visible_body_vertices: Vec::new(),
        }
    }

    fn quad(group: &str, corners: [u32; 4]) -> Polygon {
        Polygon {
            corners: corners
                .iter()
                .map(|vertex| Corner {
                    logical_vertex: *vertex,
                    uv: 0,
                })
                .collect(),
            group: group.to_owned(),
        }
    }

    #[test]
    fn part_and_material_identifiers_are_valid_and_distinct() {
        for kind in FaceKind::ALL {
            assert_eq!(FaceKind::from_material(&kind.material()), Some(kind));
            assert_eq!(FaceKind::from_material(&kind.asset()), None);
            assert_eq!(kind.asset().package(), PACKAGE);
        }
        let face = Face {
            seed: 3,
            ..Face::default()
        };
        assert_eq!(FaceKind::Eyes.seed(&face), 3);
        let mut own = face.clone();
        own.lashes.seed = Some(8);
        assert_eq!(FaceKind::Lashes.seed(&own), 8);
        assert_eq!(FaceKind::Eyebrows.seed(&own), 3);
    }

    /// Vertices 0..12 in a 3 by 4 grid; the quads are listed out of order and with
    /// mixed winding, as an imported mesh can have them.
    #[test]
    fn a_group_of_quads_is_walked_as_a_grid() {
        let at = |row: u32, column: u32| row * 4 + column;
        let mut polygons = Vec::new();
        for (row, column) in [(1, 2), (0, 0), (1, 0), (0, 2), (0, 1), (1, 1)] {
            let mut corners = [
                at(row, column),
                at(row, column + 1),
                at(row + 1, column + 1),
                at(row + 1, column),
            ];
            if (row + column) % 2 == 1 {
                corners.reverse();
            }
            polygons.push(quad("strip", corners));
        }
        let base = model(vec![Vec3::ZERO; 12], polygons, &[]);
        let rows = grid(&base, "strip").expect("grid");
        let (long, short) = (rows.len().max(rows[0].len()), rows.len().min(rows[0].len()));
        assert_eq!((long, short), (4, 3));
        let mut seen: Vec<u32> = rows.iter().flatten().copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..12).collect::<Vec<_>>());
        // Neighbours in the result are neighbours in the source grid.
        let place = |vertex: u32| ((vertex / 4) as i32, (vertex % 4) as i32);
        for row in &rows {
            for pair in row.windows(2) {
                let (a, b) = (place(pair[0]), place(pair[1]));
                assert_eq!((a.0 - b.0).abs() + (a.1 - b.1).abs(), 1);
            }
        }
        assert!(grid(&base, "absent").is_err());
        let triangle = Polygon {
            corners: quad("bad", [0, 1, 2, 3]).corners[..3].to_vec(),
            group: "bad".into(),
        };
        assert!(grid(&model(vec![Vec3::ZERO; 4], vec![triangle], &[]), "bad").is_err());
    }

    #[test]
    fn each_eye_is_a_ball_on_its_helper_with_the_gaze_axis_at_the_image_centre() {
        // Six points on a sphere of radius 0.012 around each eye centre.
        let ball = |center: Vec3| {
            [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z]
                .map(|axis| center + axis * 0.012)
        };
        let right = Vec3::new(-0.03, 1.6, 0.1);
        let left = Vec3::new(0.03, 1.6, 0.1);
        let positions: Vec<Vec3> = ball(right).into_iter().chain(ball(left)).collect();
        let base = model(
            positions.clone(),
            Vec::new(),
            &[
                ("helper-r-eye", (0..6).collect()),
                ("helper-l-eye", (6..12).collect()),
            ],
        );
        assert!(supported(&base));
        let surface = eyes(&base, &positions).expect("eyes");
        let half = surface.positions.len() / 2;
        for (first, center, source) in [(0, right, 0), (half, left, 6)] {
            // The first vertex is the front pole: straight ahead, at the image centre.
            assert!(surface.positions[first].distance(center + Vec3::Z * 0.012) < 1e-6);
            assert_eq!(surface.uvs[first], Vec2::splat(0.5));
            for index in first..first + half {
                assert!((surface.positions[index].distance(center) - 0.012).abs() < 1e-6);
                assert!((surface.normals[index].length() - 1.0).abs() < 1e-5);
                assert_eq!(surface.sources[index], source);
                assert!((0.0..=1.0).contains(&surface.uvs[index].x));
                assert!((0.0..=1.0).contains(&surface.uvs[index].y));
            }
        }
        // Each triangle faces out of its ball.
        for triangle in surface.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| surface.positions[index as usize]);
            let center = if triangle[0] < half as u32 {
                right
            } else {
                left
            };
            assert!((b - a).cross(c - a).dot((a + b + c) / 3.0 - center) > 0.0);
        }
        // A vertex toward the character's left of the right eye is on the image side
        // that the same vertex of the left eye mirrors.
        for index in 0..half {
            assert!((surface.uvs[index].x + surface.uvs[index + half].x - 1.0).abs() < 1e-6);
        }
        // The edge of the iris is at its fixed radius in the image.
        let ring = surface
            .uvs
            .iter()
            .map(|uv| (*uv - Vec2::splat(0.5)).length())
            .fold(0.0f32, f32::max);
        assert!(ring <= 0.5 + 1e-6 && ring > IRIS_UV_RADIUS);
        assert!(!supported(&model(
            positions,
            Vec::new(),
            &[("helper-r-eye", vec![0])]
        )));
    }
}

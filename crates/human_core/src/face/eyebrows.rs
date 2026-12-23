//! The brows. The program `eyebrows.ips` lists the hairs of a brow; this module plants them on
//! the fitted skin above each eye. Below the hairs lies a bed: a strip on the skin with the shade
//! between the hairs. From afar the bed alone is the brow.
use super::strands::{
    Knot, Layout, Lists, Strip, VARIANTS, interpolate_weights, lists, samples, smooth, tone_row,
};
use super::{FaceKind, SIDES, Surface, error, group, mean};
use crate::{
    HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::BaseModel,
    recipe::{Face, FaceInput},
    refine,
    rig::Influence,
};
use glam::Mat2;
use std::sync::OnceLock;

const KNOTS: usize = 5;
const BED: Strip = Strip {
    size: (28, 6),
    far: (4, 3),
};
pub(crate) const LAYOUT: Layout = Layout {
    strips: &[BED],
    knots: KNOTS as u32,
};
/// The part of the brow that the image of the bed shows: from the nose to the tail, and from the
/// middle to each side. The brow itself reaches from 0 to 1 and from -1 to 1.
const BED_ALONG: [f32; 2] = [-0.05, 1.07];
const BED_ACROSS: f32 = 128.0 / 88.0;
/// The share of the listed hairs that a brow of the fullness 1 has.
const USUAL: f32 = 0.84;

fn table(name: &str) -> Lists {
    lists(include_str!("../../programs/eyebrows.hairs"), name)
}

/// The shape of both brows after defaults.
#[derive(Clone, Copy, Debug)]
pub struct BrowShape {
    pub thickness: f32,
    pub arch: f32,
    /// How high the brow sits, from -1 to 1.
    pub height: f32,
    pub fullness: f32,
    /// The share of gray hairs.
    pub gray: f32,
    seed: u32,
}

impl BrowShape {
    pub fn from_face(face: &Face) -> Self {
        let input = |name: &str, default| match face.eyebrows.inputs.get(name) {
            Some(FaceInput::Number(value)) => *value as f32,
            _ => default,
        };
        Self {
            thickness: input("thickness", 1.0),
            arch: input("arch", 1.0),
            height: input("height", 0.0),
            fullness: input("fullness", 1.0),
            gray: input("gray", 0.0),
            seed: FaceKind::Eyebrows.seed(face),
        }
    }

    /// The numbers that change the mesh.
    pub(crate) fn values(self) -> Vec<(&'static str, f32)> {
        vec![
            ("thickness", self.thickness),
            ("arch", self.arch),
            ("height", self.height),
            ("fullness", self.fullness),
            ("gray", self.gray),
        ]
    }
}

/// The line of a brow in the front view of the reference head, in millimeters from the middle of
/// the face and from the middle of the eye.
struct Line {
    /// The middle of the brow and half of its height, at even steps.
    stations: Vec<Vec3>,
}

impl Line {
    fn new(shape: BrowShape, side: usize) -> Self {
        static LINES: OnceLock<Lists> = OnceLock::new();
        let lines = LINES.get_or_init(|| table("line"));
        // No face is the same on both sides.
        let r = samples(shape.seed, side as u8);
        let rise = 3.0 * shape.height + 0.9 * (r[0] - 0.5);
        let arch = shape.arch * (1.0 + 0.16 * (r[1] - 0.5));
        let stations = lines[shape.seed as usize % VARIANTS].iter().map(|row| {
            let [x, y, half, lift] = [0, 1, 2, 3].map(|i| row[i] * 0.001);
            Vec3::new(x, y + rise + arch * lift, half * shape.thickness)
        });
        Self {
            stations: stations.collect(),
        }
    }

    /// The middle of the brow, the direction to its tail and half of its height at a place along
    /// it. Past both ends the line goes straight on.
    fn at(&self, x: f32) -> (Vec2, Vec2, f32) {
        let last = self.stations.len() - 1;
        let place = x * last as f32;
        let i = (place.max(0.0) as usize).min(last - 1);
        let t = place - i as f32;
        let station = |k: usize| self.stations[k.min(last)];
        let slope = |k: usize| {
            let (a, b) = (station(k.saturating_sub(1)), station(k + 1));
            (b - a).truncate().normalize_or(Vec2::X)
        };
        let p = station(i).lerp(station(i + 1), t);
        let along = slope(i).lerp(slope(i + 1), t.clamp(0.0, 1.0)).normalize();
        (p.truncate(), along, p.z.max(0.0))
    }

    fn place(&self, x: f32, y: f32) -> Vec2 {
        let (middle, along, half) = self.at(x);
        middle + along.perp() * (y * half)
    }
}

/// Points of the front view on the fitted skin. Each point keeps its place between the vertices
/// of the reference head, so positions and joint influences take the same three weights.
struct Skin {
    triangles: Vec<Triangle>,
    /// The triangles that touch each cell of a grid over the view.
    cells: Vec<Vec<u16>>,
    normals: Vec<Vec3>,
}

struct Triangle {
    indices: [usize; 3],
    origin: Vec2,
    inverse: Mat2,
}

type Anchor = ([usize; 3], [f32; 3]);

impl Skin {
    /// The view beside the middle of the face and above the eye, in millimeters.
    const VIEW: Vec2 = Vec2::new(75.0, 45.0);
    const CELL: f32 = 2.5;
    const COLUMNS: usize = 30;
    const ROWS: usize = 18;

    fn above_eye(
        model: &BaseModel,
        positions: &[Vec3],
        side: &str,
        sign: f32,
    ) -> HumanResult<Self> {
        let rest = &model.logical_positions;
        let eye = mean(rest, group(model, side)?);
        let local = |i: usize| Vec2::new(sign * rest[i].x, rest[i].y - eye.y) * 1000.0;
        let mut skin = Self {
            triangles: Vec::new(),
            cells: vec![Vec::new(); Self::COLUMNS * Self::ROWS],
            normals: vec![Vec3::ZERO; positions.len()],
        };
        for polygon in model
            .polygons
            .iter()
            .filter(|p| p.group == crate::profile::hm08::BODY)
        {
            let corner = |k: usize| polygon.corners[k].logical_vertex as usize;
            if !(0..polygon.corners.len()).any(|k| {
                let p = local(corner(k));
                p.cmpge(Vec2::ZERO).all()
                    && p.cmplt(Self::VIEW).all()
                    && rest[corner(k)].z > eye.z - 0.035
            }) {
                continue;
            }
            for k in 1..polygon.corners.len() - 1 {
                let indices = [corner(0), corner(k), corner(k + 1)];
                let [a, b, c] = indices.map(|i| positions[i]);
                let normal = (b - a).cross(c - a);
                for i in indices {
                    skin.normals[i] += normal;
                }
                let view = indices.map(local);
                let basis = Mat2::from_cols(view[1] - view[0], view[2] - view[0]);
                // Leave out what the front view does not show, as the back of the eyelid.
                if sign * basis.determinant() > 1e-6 {
                    skin.insert(
                        Triangle {
                            indices,
                            origin: view[0],
                            inverse: basis.inverse(),
                        },
                        view,
                    );
                }
            }
        }
        for normal in &mut skin.normals {
            *normal = normal.normalize_or(Vec3::Z);
        }
        Ok(skin)
    }

    fn insert(&mut self, triangle: Triangle, view: [Vec2; 3]) {
        let last = Vec2::new(Self::COLUMNS as f32, Self::ROWS as f32) - 1.0;
        let cell = |p: Vec2| {
            (p / Self::CELL)
                .floor()
                .clamp(Vec2::ZERO, last)
                .as_usizevec2()
        };
        let low = cell(view[0].min(view[1]).min(view[2]));
        let high = cell(view[0].max(view[1]).max(view[2]));
        let id = self.triangles.len() as u16;
        for row in low.y..=high.y {
            for column in low.x..=high.x {
                self.cells[row * Self::COLUMNS + column].push(id);
            }
        }
        self.triangles.push(triangle);
    }

    fn anchor(&self, point: Vec2) -> HumanResult<Anchor> {
        let point = point.clamp(Vec2::splat(0.01), Self::VIEW - 0.01);
        let cell = (point / Self::CELL).as_usizevec2();
        for &id in &self.cells[cell.y * Self::COLUMNS + cell.x] {
            let triangle = &self.triangles[id as usize];
            let q = triangle.inverse * (point - triangle.origin);
            let w = Vec3::new(1.0 - q.x - q.y, q.x, q.y);
            if w.min_element() >= -1e-4 {
                let w = w.max(Vec3::ZERO);
                return Ok((triangle.indices, (w / w.element_sum()).to_array()));
            }
        }
        Err(error(
            "the base model has no skin above the eye for the brow",
        ))
    }
}

fn blend(values: &[Vec3], (ids, factors): &Anchor) -> Vec3 {
    ids.iter().zip(factors).map(|(&i, &w)| values[i] * w).sum()
}

pub(super) fn build(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
) -> HumanResult<GeneratedPart> {
    static HAIRS: OnceLock<Lists> = OnceLock::new();
    let hairs = HAIRS.get_or_init(|| table("hairs"));
    let shape = BrowShape::from_face(face);
    // Both sides have the same number of hairs, so that a detail level knows the layout.
    let listed = hairs.iter().map(Vec::len).min().unwrap_or(0);
    let count = ((listed as f32 * USUAL * shape.fullness) as usize).min(listed);
    let mut surface = Surface::default();
    let mut skin_weights = Vec::new();
    for (index, (side, sign)) in SIDES.into_iter().enumerate() {
        let skin = Skin::above_eye(model, positions, side, sign)?;
        let line = Line::new(shape, index);
        let mut influence = |anchor: &Anchor, copies: usize| -> HumanResult<()> {
            if let Some(weights) = weights {
                let blended = interpolate_weights(weights, anchor.0, anchor.1, skin_weights.len())?;
                skin_weights.extend(std::iter::repeat_n(blended, copies));
            }
            Ok(())
        };

        // The bed. Its columns run to the left in the front view of both sides, so all its
        // triangles have the same order.
        let first = surface.positions.len() as u32;
        let (columns, rows) = BED.size;
        for row in 0..=rows {
            let v = row as f32 / rows as f32;
            for column in 0..=columns {
                let u = column as f32 / columns as f32;
                let u = if sign < 0.0 { u } else { 1.0 - u };
                let x = BED_ALONG[0] + (BED_ALONG[1] - BED_ALONG[0]) * u;
                let anchor = skin.anchor(line.place(x, BED_ACROSS * (1.0 - 2.0 * v)))?;
                let normal = blend(&skin.normals, &anchor).normalize_or(Vec3::Z);
                let place = refine::between(anchor.0, anchor.1, positions, &skin.normals);
                surface.positions.push(place + normal * 0.0002);
                surface.normals.push(normal);
                surface.uvs.push(Vec2::new(u, 0.5 * v));
                influence(&anchor, 1)?;
            }
        }
        surface.grid(first, BED.size);

        let variant = (shape.seed as usize + index) % VARIANTS;
        for hair in hairs[variant].iter().take(count) {
            let hair: [f32; 8] = std::array::from_fn(|i| hair[i]);
            let [x, y, angle, length, turn, lift, width, tone] = hair;
            let (_, along, _) = line.at(x * 0.001);
            let mut at = line.place(x * 0.001, y * 0.001);
            let first = along.to_angle() + (angle * 0.1).to_radians();
            let turn = (turn * 0.1).to_radians();
            // Thick brows also have longer hairs.
            let step = length * 0.001 * (0.8 + 0.2 * shape.thickness) / (KNOTS - 1) as f32;
            let mut places = [(Vec3::ZERO, Vec3::Z); KNOTS];
            for (k, place) in places.iter_mut().enumerate() {
                let t = k as f32 / (KNOTS - 1) as f32;
                let anchor = skin.anchor(at)?;
                let normal = blend(&skin.normals, &anchor).normalize_or(Vec3::Z);
                // The hair leaves the skin steeply and lies down to its tip.
                let height = 0.15 + lift * 0.001 * t * (1.75 - 0.75 * t);
                let on_skin = refine::between(anchor.0, anchor.1, positions, &skin.normals);
                *place = (on_skin + normal * (height * 0.001), normal);
                influence(&anchor, 2)?;
                at += Vec2::from_angle(first + turn * (t + 0.5 / (KNOTS - 1) as f32)) * step;
            }
            let knots: [Knot; KNOTS] = std::array::from_fn(|k| {
                let t = k as f32 / (KNOTS - 1) as f32;
                let (place, normal) = places[k];
                let along = places[(k + 1).min(KNOTS - 1)].0 - places[k.saturating_sub(1)].0;
                let half = 0.5e-6 * width * (1.0 - 0.8 * smooth(0.25, 1.05, t));
                Knot {
                    place,
                    side: normal.cross(along).normalize_or(Vec3::X) * half,
                    normal,
                }
            });
            surface.ribbon(&knots, tone_row(tone * 0.001, shape.gray));
        }
    }
    Ok(surface.finish(FaceKind::Eyebrows, skin_weights))
}

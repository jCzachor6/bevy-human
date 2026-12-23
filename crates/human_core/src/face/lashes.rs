//! The lashes, and what the lids do to the eye below them.
//!
//! The program `lashes.ips` lists the hairs of both lids; this module grows them on the edge of
//! the fitted lids. Four strips belong to the part as well: the shade of each lid on the eye, the
//! dark line of the roots, and the tears on the lower lid. Hairs and strips are bound to the edge
//! of their lid, so they go with it in a blink. The eye turns below them.
use super::strands::{Knot, Layout, Lists, VARIANTS, interpolate_weights, lists, smooth, tone_row};
use super::{FaceKind, SIDES, Surface, error, globe, group};
use crate::{
    HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::BaseModel,
    recipe::{Face, FaceInput},
    rig::Influence,
};
use std::sync::OnceLock;

/// The knots of a hair, and the columns and rows of the strips.
const KNOTS: usize = 7;
const UPPER_SHADE: (u32, u32) = (24, 6);
const LOWER_SHADE: (u32, u32) = (24, 4);
const ROOT_LINE: (u32, u32) = (24, 2);
const TEARS: (u32, u32) = (24, 2);
pub(crate) const LAYOUT: Layout = Layout {
    strips: &[
        (UPPER_SHADE, (4, 3)),
        (LOWER_SHADE, (4, 4)),
        (ROOT_LINE, (4, 1)),
        // Nobody sees the tears from afar.
        (TEARS, (0, 0)),
    ],
    knots: KNOTS as u32,
};
/// The rows of the image that belong to each strip, as parts of its height.
const UPPER_SHADE_V: [f32; 2] = [0.0, 0.243];
const LOWER_SHADE_V: [f32; 2] = [0.25, 0.367];
const ROOT_LINE_V: [f32; 2] = [0.375, 0.4375];
const TEARS_V: [f32; 2] = [0.45, 0.49];
/// The first rows of both shades: they lie on the edges of the lids.
pub(super) const EDGES_V: [f32; 2] = [UPPER_SHADE_V[0], LOWER_SHADE_V[0]];
/// The share of the listed hairs that a lid of the fullness 1 has.
const USUAL: f32 = 0.74;
/// The length of the longest upper and lower lashes in radii of the eye.
const REACH: [f32; 2] = [0.66, 0.36];
/// The strips on the eye keep above the cornea, which passes below them when the eye turns.
const OVER_CORNEA: f32 = 1.0 + super::CORNEA_HEIGHT + 0.008;

/// The shape of the lashes of both eyes after defaults.
#[derive(Clone, Copy, Debug)]
pub struct LashShape {
    pub length: f32,
    pub fullness: f32,
    /// How much of the lower lashes there is, from 0 to 1.5.
    pub lower: f32,
    seed: u32,
}

impl LashShape {
    pub fn from_face(face: &Face) -> Self {
        let input = |name: &str, default| match face.lashes.inputs.get(name) {
            Some(FaceInput::Number(n)) => *n as f32,
            _ => default,
        };
        Self {
            length: input("length", 1.0),
            fullness: input("fullness", 1.0),
            lower: input("lower", 0.7),
            seed: FaceKind::Lashes.seed(face),
        }
    }

    /// The numbers that change the mesh.
    pub(crate) fn values(self) -> Vec<(&'static str, f32)> {
        vec![
            ("length", self.length),
            ("fullness", self.fullness),
            ("lower", self.lower),
        ]
    }
}

/// One fitted lid. Its columns run from the nose to the temple.
struct Lid<'a> {
    rings: &'a [Vec<usize>],
    columns: Vec<usize>,
    /// The share of the length of the lash line at each column.
    shares: Vec<f32>,
    positions: &'a [Vec3],
}

/// A place between two columns of a lid.
#[derive(Clone, Copy)]
struct Place {
    column: usize,
    t: f32,
}

/// The rings of the lid: the contact with the eye, the shelf of the margin, the roots of the
/// lashes and the first skin above them.
const CONTACT: usize = 1;
const SHELF: usize = 2;
const ROOTS: usize = 3;
const SKIN: usize = 4;

impl<'a> Lid<'a> {
    fn new(rings: &'a [Vec<usize>], columns: Vec<usize>, positions: &'a [Vec3]) -> Self {
        let mut shares = vec![0.0];
        for pair in columns.windows(2) {
            let [a, b] = [pair[0], pair[1]].map(|i| positions[rings[ROOTS][i]]);
            shares.push(shares[shares.len() - 1] + a.distance(b));
        }
        let length = shares[shares.len() - 1].max(1e-9);
        shares.iter_mut().for_each(|s| *s /= length);
        Self {
            rings,
            columns,
            shares,
            positions,
        }
    }

    fn at(&self, u: f32) -> Place {
        let last = self.columns.len() - 1;
        let column = self.shares.partition_point(|s| *s < u).clamp(1, last) - 1;
        let [a, b] = [self.shares[column], self.shares[column + 1]];
        Place {
            column,
            t: ((u - a) / (b - a).max(1e-9)).clamp(0.0, 1.0),
        }
    }

    fn vertices(&self, ring: usize, place: Place) -> [usize; 2] {
        [place.column, place.column + 1].map(|c| self.rings[ring][self.columns[c]])
    }

    fn point(&self, ring: usize, place: Place) -> Vec3 {
        let [a, b] = self.vertices(ring, place).map(|i| self.positions[i]);
        a.lerp(b, place.t)
    }

    /// The direction to the temple along a ring.
    fn along(&self, ring: usize, u: f32) -> Vec3 {
        let [a, b] = [u - 0.05, u + 0.05].map(|u| self.point(ring, self.at(u.clamp(0.0, 1.0))));
        (b - a).normalize_or(Vec3::X)
    }
}

/// A vertex of a strip: its place, its normal and its row in the image.
type Point = (Vec3, Vec3, f32);

struct Part<'a> {
    surface: Surface,
    skin: Vec<Vec<Influence>>,
    weights: Option<&'a [Vec<Influence>]>,
}

impl Part<'_> {
    /// Everything at one place of a lid moves with the roots of the lashes there.
    fn bind(&mut self, lid: &Lid<'_>, place: Place, copies: usize) -> HumanResult<()> {
        if let Some(weights) = self.weights {
            let ids = lid.vertices(ROOTS, place);
            let blended =
                interpolate_weights(weights, ids, [1.0 - place.t, place.t], self.skin.len())?;
            self.skin.extend(std::iter::repeat_n(blended, copies));
        }
        Ok(())
    }

    /// A strip along a lid. `up` tells whether its rows run up in the front view: then the
    /// columns run the other way, so that the front of the strip looks out of the face.
    fn strip(
        &mut self,
        lid: &Lid<'_>,
        size: (u32, u32),
        (sign, up): (f32, bool),
        point: impl Fn(f32, u32) -> Point,
    ) -> HumanResult<()> {
        let first = self.surface.positions.len() as u32;
        for row in 0..=size.1 {
            for column in 0..=size.0 {
                let u = column as f32 / size.0 as f32;
                let u = if (sign < 0.0) != up { u } else { 1.0 - u };
                let (position, normal, v) = point(u, row);
                self.surface.positions.push(position);
                self.surface.normals.push(normal);
                self.surface.uvs.push(Vec2::new(u, v));
                self.bind(lid, lid.at(u), 1)?;
            }
        }
        self.surface.grid(first, size);
        Ok(())
    }
}

/// The eye below the lids.
#[derive(Clone, Copy)]
struct Ball {
    center: Vec3,
    radius: f32,
}

impl Ball {
    /// The direction from the contact of a lid over the ball to the other lid, and how far that
    /// is in radii.
    fn across(self, lid: &Lid<'_>, other: &Lid<'_>, u: f32) -> (Vec3, Vec3, f32) {
        let [from, to] = [lid, other].map(|lid| lid.point(CONTACT, lid.at(u)));
        let out = (from - self.center).normalize_or(Vec3::Z);
        let way = (to - from) / self.radius;
        let gap = way.length();
        // At a corner both lids meet, and only the frame of the lid gives a direction.
        let square = lid.along(CONTACT, u).cross(out);
        let square = square * (way.dot(square) + 1e-4).signum();
        let way = (way + square * 0.05).reject_from_normalized(out);
        (out, way.normalize_or(square), gap)
    }

    /// The shade of a lid on the eye. It starts on the shelf of the lid, so no light shows
    /// between both.
    fn shade(self, lid: &Lid<'_>, other: &Lid<'_>, (u, row): (f32, u32), spec: Shade) -> Point {
        let (out, way, gap) = self.across(lid, other, u);
        let t = row.saturating_sub(1) as f32 / (spec.rows - 1) as f32;
        let v = spec.v[0] + (spec.v[1] - spec.v[0]) * t;
        if row == 0 {
            let shelf = lid.point(SHELF, lid.at(u));
            return (shelf + out * (0.004 * self.radius), out, v);
        }
        // Near a corner the shade of one lid ends at the other lid.
        let angle = t * spec.reach.min(0.85 * gap + 0.02);
        let height = 1.05 + (OVER_CORNEA - 1.05) * smooth(0.0, 0.10, angle);
        let direction = out * angle.cos() + way * angle.sin();
        (
            self.center + direction * (height * self.radius),
            direction,
            v,
        )
    }
}

#[derive(Clone, Copy)]
struct Shade {
    rows: u32,
    /// How far the shade reaches over the eye, as an angle.
    reach: f32,
    v: [f32; 2],
}

fn table() -> &'static [Lists; 2] {
    static HAIRS: OnceLock<[Lists; 2]> = OnceLock::new();
    HAIRS.get_or_init(|| {
        ["upper", "lower"].map(|name| lists(include_str!("../../programs/lashes.hairs"), name))
    })
}

pub(super) fn build(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
) -> HumanResult<GeneratedPart> {
    let rest = crate::skin::rest_face(model)
        .ok_or_else(|| error("the base model has no known eyelids for the lashes"))?;
    let shape = LashShape::from_face(face);
    let mut part = Part {
        surface: Surface::default(),
        skin: Vec::new(),
        weights,
    };
    // Both eyes have the same number of hairs, so that a detail level knows the layout.
    let counts = [0, 1].map(|lid| {
        let listed = table()[lid].iter().map(Vec::len).min().unwrap_or(0);
        let share = USUAL * shape.fullness * if lid == 0 { 1.0 } else { shape.lower.min(1.0) };
        ((listed as f32 * share) as usize).min(listed)
    });
    for (side, (name, sign)) in SIDES.into_iter().enumerate() {
        let (center, radius) = globe(positions, group(model, name)?);
        let ball = Ball { center, radius };
        let (rings, columns) = rest.lid_columns(side);
        let [upper, lower] = columns.map(|columns| Lid::new(rings, columns, positions));

        let spec = Shade {
            rows: UPPER_SHADE.1,
            reach: 0.44,
            v: UPPER_SHADE_V,
        };
        part.strip(&upper, UPPER_SHADE, (sign, false), |u, row| {
            ball.shade(&upper, &lower, (u, row), spec)
        })?;
        let spec = Shade {
            rows: LOWER_SHADE.1,
            reach: 0.16,
            v: LOWER_SHADE_V,
        };
        part.strip(&lower, LOWER_SHADE, (sign, true), |u, row| {
            ball.shade(&lower, &upper, (u, row), spec)
        })?;

        // The line of the roots lies on the skin along the edge of the upper lid.
        part.strip(&upper, ROOT_LINE, (sign, true), |u, row| {
            let place = upper.at(u);
            let [shelf, roots, skin] = [SHELF, ROOTS, SKIN].map(|ring| upper.point(ring, place));
            let out = (roots - center).normalize_or(Vec3::Z);
            let (point, t) = match row {
                0 => (shelf.lerp(roots, 0.5), 0.0),
                1 => (roots, 0.45),
                _ => (roots.lerp(skin, 0.7), 1.0),
            };
            let v = ROOT_LINE_V[0] + (ROOT_LINE_V[1] - ROOT_LINE_V[0]) * t;
            (point + out * (0.004 * radius), out, v)
        })?;

        // Tears fill the corner between the eye and the shelf of the lower lid. Their surface
        // turns from the eye to the lid, so it catches light from every side in one thin line.
        part.strip(&lower, TEARS, (sign, false), |u, row| {
            let (out, way, _) = ball.across(&lower, &upper, u);
            let shelf = lower.point(SHELF, lower.at(u));
            let on_eye = out * 0.035_f32.cos() + way * 0.035_f32.sin();
            let t = row as f32 / TEARS.1 as f32;
            let v = TEARS_V[0] + (TEARS_V[1] - TEARS_V[0]) * t;
            let inner = center + on_eye * (1.012 * radius);
            let outer = shelf - way * (0.004 * radius) + out * (0.006 * radius);
            // Tears are hollow between their two edges.
            let hollow = (out + way) * (-0.006 * radius * 4.0 * t * (1.0 - t));
            let turn = 0.15 + 1.1 * t;
            let normal = on_eye * turn.cos() + way * turn.sin();
            (inner.lerp(outer, t) + hollow, normal.normalize_or(out), v)
        })?;

        for (index, lid) in [&upper, &lower].into_iter().enumerate() {
            let above = index == 0;
            let up = if above { Vec3::Y } else { Vec3::NEG_Y };
            let few = if above { 1.0 } else { 0.5 + 0.5 * shape.lower };
            let variant = (shape.seed as usize + side) % VARIANTS;
            for hair in table()[index][variant].iter().take(counts[index]) {
                let hair: [f32; 8] = std::array::from_fn(|i| hair[i]);
                let [u, length, lean, turn, rise, row, width, tone] = hair;
                // No lash grows on the corner with the tear duct.
                let place = lid.at(0.10 + 0.885e-3 * u);
                let root = lid
                    .point(ROOTS, place)
                    .lerp(lid.point(SKIN, place), 0.08 + 0.42e-3 * row);
                let out = (root - center).normalize_or(Vec3::Z);
                // Lashes grow to the front, and at the temple to the side as well.
                let front = (Vec3::Z + Vec3::X * (0.75 * out.x)).normalize();
                let up = (up - front * front.dot(up)).normalize();
                let side = Vec3::X * sign;
                let side = (side - front * front.dot(side)).normalize();
                let lean = (lean * 0.1).to_radians();
                let reach = REACH[index] * shape.length * few * radius;
                let step = length * 0.001 * reach / (KNOTS - 1) as f32;
                let mut at = root - out * (0.012 * radius);
                let normal = (front + up * 0.4).normalize();
                let knots: [Knot; KNOTS] = std::array::from_fn(|k| {
                    let t = k as f32 / (KNOTS - 1) as f32;
                    let half = 0.5e-6 * width * few * (1.0 - 0.86 * smooth(0.15, 1.05, t));
                    let ahead = t + 0.5 / (KNOTS - 1) as f32;
                    // The root is straight, and the tip has most of the curl.
                    let angle = (0.1 * (rise + turn * ahead.powf(1.4))).to_radians();
                    let direction =
                        (front * angle.cos() + up * angle.sin()) * lean.cos() + side * lean.sin();
                    let place = at;
                    at += direction * step;
                    Knot {
                        place,
                        side: direction.cross(Vec3::Z).normalize_or(Vec3::X) * half,
                        normal,
                    }
                });
                part.surface.ribbon(&knots, tone_row(tone * 0.001, 0.0));
                part.bind(lid, place, 2 * KNOTS)?;
            }
        }
    }
    Ok(part.surface.finish(FaceKind::Lashes, part.skin))
}

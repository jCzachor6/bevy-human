//! The lashes, and what the lids do to the eye below them.
//!
//! The program `lashes.ips` lists the hairs of both lids; this module grows them on the edge of
//! the fitted lids. Four strips belong to the part as well: the shade of each lid on the eye, the
//! dark line of the roots, and the tears on the lower lid. Hairs and strips are bound to the edge
//! of their lid, so they go with it in a blink. The eye turns below them.
use super::lids::{Lid, Place, SHELF, Skin};
use super::strands::{
    Knot, Layout, Lists, Strip, VARIANTS, interpolate_weights, lists, smooth, tone_row,
};
use super::{FaceKind, SIDES, Surface, error, globe, group};
use crate::{
    HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::BaseModel,
    recipe::{Face, FaceInput},
    rig::Influence,
};
use std::sync::OnceLock;

const KNOTS: usize = 7;
const UPPER_SHADE: Strip = Strip {
    size: (24, 6),
    far: (4, 3),
};
const LOWER_SHADE: Strip = Strip {
    size: (24, 4),
    far: (4, 4),
};
const ROOT_LINE: Strip = Strip {
    size: (28, 4),
    far: (2, 2),
};
/// Nobody sees the tears from afar.
const TEARS: Strip = Strip {
    size: (24, 2),
    far: (0, 0),
};
pub(crate) const LAYOUT: Layout = Layout {
    strips: &[UPPER_SHADE, LOWER_SHADE, ROOT_LINE, TEARS],
    knots: KNOTS as u32,
};
/// The rows of the image that belong to each strip, as parts of its height.
const UPPER_SHADE_V: [f32; 2] = [0.0, 0.243];
const LOWER_SHADE_V: [f32; 2] = [0.25, 0.367];
const ROOT_LINE_V: [f32; 2] = [0.376, 0.4365];
const TEARS_V: [f32; 2] = [0.45, 0.49];
/// The fullness of a lid with all listed hairs.
const FULLEST: f32 = 1.5;
/// The length of the longest upper and lower lashes in meters. Large eyes have no longer ones.
const REACH: [f32; 2] = [0.0088, 0.0048];
/// The strips on the eye keep above the cornea, which passes below them when the eye turns.
const OVER_CORNEA: f32 = 1.0 + super::CORNEA_HEIGHT + 0.008;
/// How high the line of the roots lies over the skin, in meters.
const OVER_SKIN: f32 = 6e-5;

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

    /// How far the line of the upper roots goes up the lid where it is the widest, in meters.
    /// From the distance of a portrait this line is the lashes: dense, long lashes shade a wide
    /// one, and those of most men a thin one.
    fn line(self) -> f32 {
        1e-3 * (self.length * self.fullness).powf(1.3).min(1.5)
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
            let (ids, shares) = lid.roots(place);
            let blended = interpolate_weights(weights, ids, shares, self.skin.len())?;
            self.skin.extend(std::iter::repeat_n(blended, copies));
        }
        Ok(())
    }

    /// A strip along a lid. `up` tells whether its rows run up in the front view: then the
    /// columns run the other way, so that the front of the strip looks out of the face.
    fn strip(
        &mut self,
        lid: &Lid<'_>,
        Strip { size, .. }: Strip,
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
    fn contact(self, lid: &Lid<'_>, u: f32) -> (Vec3, f32) {
        lid.contact(lid.at(u), self.center, self.radius)
    }

    /// The view from a place of a lid over the ball to the other lid.
    fn across(self, lid: &Lid<'_>, other: &Lid<'_>, u: f32) -> Across {
        let (from, _) = self.contact(lid, u);
        // A strip ends before the first place without contact, so it does not bridge the gap.
        let touch = [-0.035, 0.0, 0.035]
            .map(|step| self.contact(lid, (u + step).clamp(0.0, 1.0)).1)
            .into_iter()
            .fold(1.0, f32::min);
        let out = (from - self.center).normalize_or(Vec3::Z);
        let gap = from.distance(self.contact(other, u).0) / self.radius;
        // Both lids meet at a corner. The direction there is that of the place beside it.
        let beside = u.clamp(0.06, 0.94);
        let way = self.contact(other, beside).0 - self.contact(lid, beside).0;
        let way = way.reject_from_normalized(out);
        Across {
            out,
            way: way.normalize_or(lid.along(u).cross(out)),
            gap,
            touch,
        }
    }

    /// The shade of a lid on the eye. It starts on the shelf of the lid, so no light shows
    /// between both.
    fn shade(self, lid: &Lid<'_>, other: &Lid<'_>, (u, row): (f32, u32), spec: Shade) -> Point {
        let Across {
            out,
            way,
            gap,
            touch,
        } = self.across(lid, other, u);
        let t = row.saturating_sub(1) as f32 / (spec.rows - 1) as f32;
        let v = spec.v[0] + (spec.v[1] - spec.v[0]) * t;
        let shelf = lid.point(SHELF, lid.at(u)) + out * (0.004 * self.radius);
        if row == 0 {
            return (shelf, out, v);
        }
        // Near a corner the shade of one lid ends at the other lid.
        let angle = t * spec.reach.min(0.85 * gap + 0.02);
        let height = 1.05 + (OVER_CORNEA - 1.05) * smooth(0.0, 0.10, angle);
        let direction = out * angle.cos() + way * angle.sin();
        let point = self.center + direction * (height * self.radius);
        (shelf.lerp(point, touch), direction, v)
    }
}

/// The directions at a place of a lid, from the middle of the ball.
struct Across {
    /// Through the contact of the lid, and square to that to the other lid.
    out: Vec3,
    way: Vec3,
    /// How far the other lid is, in radii.
    gap: f32,
    /// How much the lid touches the eye, from 0 to 1. Before both corners the lids leave the ball,
    /// and a mound of skin fills the space between them. A strip that goes from the ball to the
    /// lid ends there.
    touch: f32,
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
        let share = (shape.fullness / FULLEST).powf(1.7);
        let share = share * if lid == 0 { 1.0 } else { shape.lower.min(1.0) };
        ((listed as f32 * share) as usize).min(listed)
    });
    for (side, (name, sign)) in SIDES.into_iter().enumerate() {
        let (center, radius) = globe(positions, group(model, name)?);
        let ball = Ball { center, radius };
        let (rings, columns) = rest.lid_columns(side);
        let skin = Skin::new(rings, positions, center);
        let [upper, lower] = columns.map(|columns| Lid::new(&skin, rings, &columns));

        let spec = Shade {
            rows: UPPER_SHADE.size.1,
            reach: 0.50,
            v: UPPER_SHADE_V,
        };
        part.strip(&upper, UPPER_SHADE, (sign, false), |u, row| {
            ball.shade(&upper, &lower, (u, row), spec)
        })?;
        let spec = Shade {
            rows: LOWER_SHADE.size.1,
            reach: 0.16,
            v: LOWER_SHADE_V,
        };
        part.strip(&lower, LOWER_SHADE, (sign, true), |u, row| {
            ball.shade(&lower, &upper, (u, row), spec)
        })?;

        // The line of the roots lies on the skin along the edge of the upper lid. It covers the
        // free margin, which the lashes keep in the shade, and goes up the lid. It is the widest
        // over the outer half.
        part.strip(&upper, ROOT_LINE, (sign, true), |u, row| {
            let place = upper.at(u);
            let wide = shape.line() * (0.28 + 0.72 * smooth(0.04, 0.68, u));
            let (ring, t) = match row {
                0 => (SHELF - 0.2, 0.0),
                _ => {
                    let share = (row - 1) as f32 / (ROOT_LINE.size.1 - 1) as f32;
                    (upper.above(place, wide * share), 0.3 + 0.7 * share)
                }
            };
            let (point, normal) = upper.skin(ring, place);
            let v = ROOT_LINE_V[0] + (ROOT_LINE_V[1] - ROOT_LINE_V[0]) * t;
            (point + normal * OVER_SKIN, normal, v)
        })?;

        // Tears fill the corner between the eye and the shelf of the lower lid. Their surface
        // turns from the eye to the lid, so it catches light from every side in one thin line.
        part.strip(&lower, TEARS, (sign, false), |u, row| {
            let Across {
                out, way, touch, ..
            } = ball.across(&lower, &upper, u);
            let shelf = lower.point(SHELF, lower.at(u));
            let on_eye = out * 0.035_f32.cos() + way * 0.035_f32.sin();
            let t = row as f32 / TEARS.size.1 as f32;
            let v = TEARS_V[0] + (TEARS_V[1] - TEARS_V[0]) * t;
            let outer = shelf - way * (0.004 * radius) + out * (0.006 * radius);
            // A wide film would mirror a whole window. It is less than a millimetre wide.
            let film = center + on_eye * (1.012 * radius) - outer;
            let inner = outer + film.clamp_length_max(0.85e-3) * touch;
            // Tears are hollow between their two edges.
            let hollow = (out + way) * (-0.006 * radius * 4.0 * t * (1.0 - t));
            let turn = 0.15 + 1.1 * t;
            let normal = on_eye * turn.cos() + way * turn.sin();
            (inner.lerp(outer, t) + hollow, normal.normalize_or(out), v)
        })?;

        // Full lashes are thicker as well.
        let thick = 0.72 + 0.28 * shape.fullness;
        for (index, lid) in [&upper, &lower].into_iter().enumerate() {
            let above = index == 0;
            let up = if above { Vec3::Y } else { Vec3::NEG_Y };
            let few = if above { 1.0 } else { 0.5 + 0.5 * shape.lower };
            let variant = (shape.seed as usize + side) % VARIANTS;
            for hair in table()[index][variant].iter().take(counts[index]) {
                let hair: [f32; 8] = std::array::from_fn(|i| hair[i]);
                let [u, length, lean, turn, rise, row, width, tone] = hair;
                // No lash grows on the corner with the tear duct.
                let place = lid.at(0.08 + 0.905e-3 * u);
                // The roots stand in a few rows, half a millimetre deep.
                let ring = lid.above(place, 0.5e-6 * row);
                let (root, normal) = lid.skin(ring, place);
                let out = (root - center).normalize_or(Vec3::Z);
                // Lashes grow to the front, and at the temple to the side as well.
                let front = (Vec3::Z + Vec3::X * (0.75 * out.x)).normalize();
                let up = (up - front * front.dot(up)).normalize();
                let side = Vec3::X * sign;
                let side = (side - front * front.dot(side)).normalize();
                let lean = (lean * 0.1).to_radians();
                let reach = REACH[index] * shape.length * few;
                let step = length * 0.001 * reach / (KNOTS - 1) as f32;
                let mut at = root - normal * 1.2e-4;
                let normal = (front + up * 0.4).normalize();
                let knots: [Knot; KNOTS] = std::array::from_fn(|k| {
                    let t = k as f32 / (KNOTS - 1) as f32;
                    let half = 0.5e-6 * width * few * thick * (1.0 - 0.86 * smooth(0.15, 1.05, t));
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
                part.surface.ribbon(&knots, tone_row(tone * 0.001));
                part.bind(lid, place, 2 * KNOTS)?;
            }
        }
    }
    Ok(part.surface.finish(FaceKind::Lashes, part.skin))
}

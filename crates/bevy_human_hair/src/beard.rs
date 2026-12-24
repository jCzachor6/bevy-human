//! The beard on a fitted face.
//!
//! A program draws a beard on the chart of the lower face ([`BeardChart`]), which is the skin
//! of the reference head unrolled flat. The first knots of a hair are places on that chart and
//! heights above the skin there, so a beard lies on every jaw. Then the hair leaves the skin and
//! goes on straight, in the frame of the place where it left. Long hair hangs: its last knots
//! are places below the chin, in the axes of the head.
//!
//! The bones of the jaw and the lips move the skin. Each point of a hair takes the influences
//! of the skin below it, so the beard follows every expression.
use crate::{
    Guide, GuideBinding, GuideLayout, ScalpInput,
    chart::{Root, barycentric, influences, nearest},
    contact::{Contact, Side},
    error,
    paths::Path,
    strips::smooth,
};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3, hair::BeardChart, rig::Influence};
use std::collections::HashMap;

/// The lowest point of the chin, in the middle.
const CHIN: usize = 5296;
/// The cells of the grid that finds the triangle of a place, along each side of the chart.
const CELLS: usize = 32;
/// The clearance of a root above the skin, and the least height of hair that left it, in head
/// widths.
const ROOT_GAP: f32 = 0.0006;
const CLEAR: f32 = 0.004;
/// How firmly a strip keeps its side to the outside.
const HOLD: f32 = 0.45;
/// How far the drawn skin leaves a triangle of the logical mesh, toward the planes that touch
/// the skin at the corners.
const ROUND: f32 = 0.75;

/// A place on the skin, and the frame of the chart there.
struct Place {
    face: usize,
    weights: [f32; 3],
    point: Vec3,
    normal: Vec3,
    /// The steps along the skin for a step of one along each axis of the chart. They are not at
    /// right angles where the chart is sheared.
    across: Vec3,
    down: Vec3,
}

impl Place {
    /// A step along the skin in the direction of a step on the chart, and as long as it.
    fn step(&self, way: Vec2) -> Vec3 {
        (self.across * way.x + self.down * way.y).normalize_or_zero() * way.length()
    }
}

/// The normal of a vertex, and the steps for the axes of the chart, summed over its triangles.
#[derive(Clone, Copy, Default)]
struct Frame {
    normal: Vec3,
    across: Vec3,
    down: Vec3,
}

/// The skin of the lower face.
pub(crate) struct Jaw<'a> {
    input: ScalpInput<'a>,
    /// The triangles on the chart: the number of each in the input, and its corners.
    faces: Vec<(u32, [Vec2; 3])>,
    /// The faces that touch each cell of the unit square of the chart.
    cells: Vec<Vec<u32>>,
    frames: HashMap<u32, Frame>,
    chin: Vec3,
    width: f32,
}

impl<'a> Jaw<'a> {
    pub fn new(input: ScalpInput<'a>) -> HumanResult<Self> {
        input.check()?;
        let missing = || error(ErrorCode::HumanGeometry, "expected the hm08 logical head");
        let chin = *input.positions.get(CHIN).ok_or_else(missing)?;
        let chart = BeardChart::hm08();
        let mut faces = Vec::new();
        let mut frames = HashMap::<u32, Frame>::new();
        for (i, tri) in input.triangles.iter().enumerate() {
            let [Some(a), Some(b), Some(c)] = tri.map(|id| chart.place(id)) else {
                continue;
            };
            let (e, f) = (b - a, c - a);
            let area = e.perp_dot(f);
            if area.abs() < 1e-9 {
                continue;
            }
            // The steps on the skin for the axes of the chart, from two edges of both.
            let [p, q, r] = tri.map(|id| input.positions[id as usize]);
            let across = ((q - p) * f.y - (r - p) * e.y) / area;
            let down = ((r - p) * e.x - (q - p) * f.x) / area;
            for id in *tri {
                let frame = frames.entry(id).or_default();
                frame.normal += (q - p).cross(r - p);
                frame.across += across * area.abs();
                frame.down += down * area.abs();
            }
            faces.push((i as u32, [a, b, c]));
        }
        if faces.is_empty() {
            return Err(missing());
        }
        let mut cells = vec![Vec::new(); CELLS * CELLS];
        for (k, (_, corners)) in faces.iter().enumerate() {
            let [a, b, c] = corners.map(|p| BeardChart::to_unit(p) * CELLS as f32);
            let cell = |v: f32| (v.max(0.0) as usize).min(CELLS - 1);
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            for y in cell(low.y)..=cell(high.y) {
                for x in cell(low.x)..=cell(high.x) {
                    cells[y * CELLS + x].push(k as u32);
                }
            }
        }
        Ok(Self {
            width: input.landmarks.head_width(),
            input,
            faces,
            cells,
            frames,
            chin,
        })
    }

    /// The triangle at a place, and the weights of its corners. `None` beside the chart.
    fn find(&self, place: Vec2) -> Option<(usize, [f32; 3])> {
        let unit = BeardChart::to_unit(place) * CELLS as f32;
        let inside = unit.cmpge(Vec2::ZERO).all() && unit.cmplt(Vec2::splat(CELLS as f32)).all();
        let cell = inside.then(|| &self.cells[unit.y as usize * CELLS + unit.x as usize]);
        cell.into_iter().flatten().find_map(|&k| {
            let corners = self.faces[k as usize].1;
            Some((k as usize, barycentric(corners, place)?))
        })
    }

    /// The skin at a place of the chart, or the nearest skin for a place beside it.
    fn at(&self, place: Vec2) -> Place {
        self.on(self.find(place).unwrap_or_else(|| {
            let all = self
                .faces
                .iter()
                .map(|(_, corners)| nearest(*corners, place));
            let best = all.enumerate().min_by(|a, b| a.1.1.total_cmp(&b.1.1));
            best.map_or((0, [1.0, 0.0, 0.0]), |(k, (weights, _))| (k, weights))
        }))
    }

    /// The skin that a hair meets at a place, `apart` meters along the chart from a place that it
    /// left. `None` beside the chart and across the mouth. The mouth is a narrow hole in the
    /// chart, and the lips lie much farther from each other than their places.
    fn meets(&self, from: &Place, place: Vec2, apart: f32) -> Option<Place> {
        let to = self.on(self.find(place)?);
        let far = to.point.distance(from.point);
        (far < 1.8 * apart + 0.012 * self.width).then_some(to)
    }

    fn on(&self, (face, weights): (usize, [f32; 3])) -> Place {
        let corners = self.corners(face).map(|id| {
            let frame = self.frames[&id];
            let normal = frame.normal.normalize_or_zero();
            (self.input.positions[id as usize], normal, frame)
        });
        let (mut flat, mut normal) = (Vec3::ZERO, Vec3::ZERO);
        let (mut across, mut down) = (Vec3::ZERO, Vec3::ZERO);
        for ((p, n, frame), w) in corners.into_iter().zip(weights) {
            flat += p * w;
            normal += n * w;
            across += frame.across * w;
            down += frame.down * w;
        }
        // The drawn skin is round between the vertices: move the point toward the planes that
        // touch the skin at its corners.
        let mut round = Vec3::ZERO;
        for ((p, n, _), w) in corners.into_iter().zip(weights) {
            round += (flat - n * (flat - p).dot(n)) * w;
        }
        let point = flat.lerp(round, ROUND);
        let normal = normal.normalize_or(Vec3::Z);
        Place {
            face,
            weights,
            point,
            normal,
            across: across.reject_from_normalized(normal),
            down: down.reject_from_normalized(normal),
        }
    }

    fn corners(&self, face: usize) -> [u32; 3] {
        self.input.triangles[self.faces[face].0 as usize]
    }

    fn influences(&self, at: &Place) -> HumanResult<Vec<Influence>> {
        let found = influences(&self.input, self.corners(at.face), at.weights);
        found.ok_or_else(|| error(ErrorCode::HumanRig, "the lower face has no skin weights"))
    }

    pub fn bind(&self, guide: &Guide) -> HumanResult<Root> {
        let at = self.at(BeardChart::from_unit(guide.root.into()));
        Ok(Root {
            weights: self.influences(&at)?,
            binding: GuideBinding {
                guide: guide.id,
                triangle: self.faces[at.face].0,
                barycentric: at.weights,
                vertices: self.corners(at.face),
            },
            point: at.point,
            normal: at.normal,
        })
    }

    /// The paths of the guides, in meters. `body` keeps long hair before the neck and the chest.
    pub fn paths(&self, layout: &GuideLayout, body: &Contact) -> HumanResult<Vec<Path>> {
        let guides = layout.guides().iter();
        let paths = guides.map(|guide| {
            let path = self.path(guide, layout, body)?;
            if path.points.iter().all(|p| p.is_finite()) {
                return Ok(path);
            }
            let problem = format!("guide {} has non-finite fitted knots", guide.id);
            Err(error(ErrorCode::HumanGeometry, problem))
        });
        paths.collect()
    }

    fn path(&self, guide: &Guide, layout: &GuideLayout, body: &Contact) -> HumanResult<Path> {
        let root = BeardChart::from_unit(guide.root.into());
        let knots = layout.knots(guide);
        let count = knots.len();
        let [mut leaves, hangs] = guide
            .free
            .map_or([count; 2], |f| [f.leaves, f.hangs].map(|k| k as usize));
        let mut points = Vec::with_capacity(count);
        let mut facing = Vec::with_capacity(count);
        let mut skins = Vec::with_capacity(count);
        // The last place on the skin, and its offset on the chart.
        let mut last = (self.at(root), Vec2::ZERO);
        for (k, knot) in knots.iter().enumerate() {
            let offset = Vec2::from(knot.offset);
            let up = (ROOT_GAP + knot.lift) * self.width;
            if k > 0 && k < leaves {
                let apart = (offset - last.1).length() * self.width;
                match self.meets(&last.0, root + offset, apart) {
                    Some(skin) => last = (skin, offset),
                    None => leaves = k,
                }
            }
            let (at, from) = &last;
            points.push(if k < hangs {
                let way = (offset - *from) * self.width;
                let point = at.point + at.step(way) + at.normal * up;
                if k < leaves {
                    point
                } else {
                    let skin = self.meets(at, root + offset, way.length());
                    skin.map_or(point, |skin| self.outside(point, &skin))
                }
            } else {
                let way = Vec3::new(offset.x, -offset.y, knot.lift) * self.width;
                body.drape(self.chin + way, Side::Front)
            });
            facing.push((
                if k < hangs {
                    at.normal
                } else {
                    // The strips of a hanging lock show the side away from the neck.
                    Vec3::new(offset.x * 1.6, 0.0, 0.35 + knot.lift.max(0.0)).normalize_or(Vec3::Z)
                },
                HOLD,
            ));
            skins.push(if k < leaves {
                self.influences(at)?
            } else {
                Vec::clone(&skins[k - 1])
            });
        }
        if hangs < count {
            round(&mut points);
        }
        Ok(Path {
            tied: vec![0.0; count],
            facing,
            points,
            skins,
        })
    }

    /// Keep straight hair above the skin that curves toward it. A length on the chart is about
    /// the length on the skin, so the place of a knot on the chart is near its foot.
    fn outside(&self, point: Vec3, skin: &Place) -> Vec3 {
        let way = point - skin.point;
        let short = CLEAR * self.width - way.dot(skin.normal);
        if short > 0.0 && way.length() < 0.2 * self.width {
            point + skin.normal * short
        } else {
            point
        }
    }
}

/// Hair that begins to hang bends in an arc.
fn round(points: &mut [Vec3]) {
    for _ in 0..6 {
        let from = points.to_vec();
        for k in 2..points.len().saturating_sub(1) {
            let (a, b) = (from[k] - from[k - 1], from[k + 1] - from[k]);
            let turn = 1.0 - a.normalize_or_zero().dot(b.normalize_or_zero());
            let share = 0.5 * smooth(0.03, 0.5, turn);
            points[k] = from[k].lerp((from[k - 1] + from[k + 1]) * 0.5, share);
        }
    }
}

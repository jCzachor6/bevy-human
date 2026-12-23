//! The moist margin is part of the continuous hm08 skin, from the inside
//! of the socket to the skin under the lashes. Fit it before rigging so the
//! render, export, and prebuilt paths all use the same surface.
use super::{
    face::{RestFace, smooth},
    layout::eyes,
};
use crate::{
    HumanResult, Mat4, Quat, Vec2, Vec3,
    animation::PoseUnit,
    face::globe,
    geometry::{BaseModel, RenderGeometry},
    profile::ual1::{LID_JOINTS, LID_UNITS},
    refine::Refinement,
    rig::{BoneDefinition, FittedRig, Influence, merge_weights},
};

/// The hm08 loop runs over the upper lid first. The lateral turn of the
/// *visible* edge is two columns past the start of the socket's UV seam.
const OUTER: usize = 2;
const INNER: usize = 16;
const N: usize = eyes::AROUND;
/// Rows of the grid: the free margin has the first four, the lash roots are the last of them.
const ROWS: usize = eyes::RINGS + 1;
const ROOTS: usize = 3;

type Grid = [[Vec3; N]; ROWS];

/// The frame of one eyeball: `x` runs to the nose, `y` up and `z` forward, in units of its radius.
#[derive(Clone, Copy)]
struct Globe {
    center: Vec3,
    radius: f32,
    side: f32,
}

impl Globe {
    fn local(&self, p: Vec3) -> Vec3 {
        let v = (p - self.center) / self.radius;
        Vec3::new(-self.side * v.x, v.y, v.z)
    }

    fn world(&self, v: Vec3) -> Vec3 {
        self.center + self.radius * Vec3::new(-self.side * v.x, v.y, v.z)
    }
}

/// The outline of the open eye as the front view shows it.
///
/// Every macro shape of hm08 has a narrow lens with both corners at the height of the pupil. That
/// reads as the eye of a doll. In a real eye both corners lie below the pupil and beside the ball,
/// the upper lid is an arch that covers the top of the iris, and the lower lid is nearly flat and
/// touches its lower edge. The opening is 29 mm long, 2.5 times as long as the iris is wide.
/// Keep what a body and its modifiers change around the mean of the raw shapes, and give it the
/// proportions of a real eye.
#[derive(Clone, Copy, Debug)]
struct Opening {
    outer: Vec2,
    inner: Vec2,
    /// The height of the arch of each lid over the line between the corners.
    upper: f32,
    lower: f32,
    /// How round the upper arch is. A lower value gives longer, sharper corners.
    round: f32,
}

/// The arch of a lid from the outer corner (0) to the inner corner (1). The upper lid has its top
/// a little to the temple.
fn arch(upper: bool, t: f32, round: f32) -> f32 {
    if upper {
        1. - (2. * t.powf(0.92) - 1.).abs().powf(round)
    } else {
        1. - (2. * t.powf(0.96) - 1.).abs().powf(2.5)
    }
}

impl Opening {
    /// `rim` is the raw edge around the raw eyeball, in its radii. `half_distance` is half the
    /// distance between both eyes in radii of the fitted ball.
    fn measure(rim: &[Vec3; N], half_distance: f32, lid: LidShape) -> Self {
        let at = |curve: &mut dyn Iterator<Item = usize>| {
            let mut last: Option<Vec3> = None;
            for i in curve {
                let p = rim[i % N];
                if let Some(q) = last
                    && (q.x <= 0.) != (p.x <= 0.)
                {
                    return q.lerp(p, q.x / (q.x - p.x)).y;
                }
                last = Some(p);
            }
            0.
        };
        let top = at(&mut (OUTER..=INNER));
        let bottom = at(&mut (INNER..=N + OUTER));
        let (outer, inner) = (rim[OUTER], rim[INNER]);
        // The distance between the inner corners is a little more than the length of one eye.
        let x = [
            -(1.13 + 0.035 * lid.open + 0.42 * (-outer.x - 0.82)).clamp(1.02, 1.24),
            (0.46 * half_distance + 0.3 * (inner.x - 0.72)).clamp(0.92, 1.20),
        ];
        let middle = -0.262 + 0.36 * (0.5 * (outer.y + inner.y) + 0.15);
        let tilt = 0.09 + 0.78 * (outer.y - inner.y);
        let y = [middle + 0.5 * tilt + 0.06 * lid.open, middle - 0.5 * tilt];
        let top = (0.30 + 0.55 * (top - bottom - 0.55)).clamp(0.08, 0.48);
        let bottom = -0.425 + 0.36 * (bottom + 0.36);
        // The fold over an inner corner covers a part of it, and the lid above is lower.
        let top = top - 0.01 * lid.open - lid.fold * (0.04 - 0.02 * lid.open);
        let inner_fold = 0.036 * lid.fold;
        let round = 2.15 - 0.27 * lid.open;
        let pupil = -x[0] / (x[1] - x[0]);
        let line = y[0] + (y[1] - y[0]) * pupil;
        Self {
            outer: Vec2::new(x[0], y[0]),
            inner: Vec2::new(x[1] - inner_fold, y[1] - 0.5 * inner_fold),
            upper: (top - line).max(0.05) / arch(true, pupil, round),
            lower: (line - bottom).max(0.03) / arch(false, pupil, round),
            round,
        }
    }

    fn point(&self, upper: bool, t: f32) -> Vec2 {
        let line = self.outer.lerp(self.inner, t);
        let rise = if upper { self.upper } else { -self.lower };
        line + Vec2::Y * (rise * arch(upper, t, self.round))
    }

    /// The point at a share of the length of one lid, from the outer corner.
    fn along(&self, upper: bool, share: f32) -> Vec2 {
        const STEPS: usize = 48;
        let points: [Vec2; STEPS + 1] = std::array::from_fn(|i| {
            // The lids are steep at both corners: sample them more closely there.
            let t = i as f32 / STEPS as f32;
            self.point(upper, 0.5 - 0.5 * (std::f32::consts::PI * t).cos())
        });
        let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        let mut left = share * length;
        for pair in points.windows(2) {
            let step = pair[0].distance(pair[1]);
            if left <= step {
                return pair[0].lerp(pair[1], left / step.max(1e-9));
            }
            left -= step;
        }
        points[STEPS]
    }
}

/// The share of the length of its lid at which each column stands in the base model. The paint of
/// the lids uses the same measure, so it does not stretch when the opening changes.
fn shares(rest: &[Vec3; N]) -> [f32; N] {
    let mut shares = [0.; N];
    for lid in [OUTER..=INNER, INNER..=N + OUTER] {
        let columns: Vec<usize> = lid.map(|i| i % N).collect();
        let mut length = vec![0.];
        for pair in columns.windows(2) {
            length.push(length[length.len() - 1] + rest[pair[0]].distance(rest[pair[1]]));
        }
        let all = length[length.len() - 1];
        let upper = columns[0] == OUTER;
        for (&i, l) in columns.iter().zip(length) {
            shares[i] = if upper { l / all } else { 1. - l / all };
        }
    }
    shares
}

/// The depth of the raw skin at a place of the front view, for a vertex that slides over it.
fn depth(raw: &Grid, at: Vec2) -> Option<f32> {
    for row in ROOTS..ROWS - 1 {
        for i in 0..N {
            let j = (i + 1) % N;
            let quad = [raw[row][i], raw[row][j], raw[row + 1][j], raw[row + 1][i]];
            for [a, b, c] in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                let (u, v, p) = ((b - a).truncate(), (c - a).truncate(), at - a.truncate());
                let area = u.perp_dot(v);
                if area.abs() < 1e-7 {
                    continue;
                }
                let (s, t) = (p.perp_dot(v) / area, u.perp_dot(p) / area);
                if s >= -1e-4 && t >= -1e-4 && s + t <= 1.0002 {
                    return Some(a.z + s * (b.z - a.z) + t * (c.z - a.z));
                }
            }
        }
    }
    None
}

/// What the raw shape of the lids does not show.
#[derive(Clone, Copy, Debug)]
pub(super) struct LidShape {
    /// The height of the crease of the upper lid. 1 is usual, and 0 is a lid without a crease.
    pub crease: f32,
    /// How much of the inner corner the skin of the upper lid covers, from 0 to 1.
    pub fold: f32,
    /// How open the eye of a woman is beside that of a man, from 0 to 1.
    pub open: f32,
}

impl LidShape {
    /// Many people of East Asian ancestry have a low crease or none, and a fold of skin over the
    /// inner corner of the eye.
    ///
    /// The lid of a woman is a narrow plate below its crease, also with a fold. Her eye is longer,
    /// and its outer corner lies higher.
    pub(super) fn new(asian: f32, woman: f32, crease: f32) -> Self {
        Self {
            crease: (1. - 0.78 * asian - woman * (0.3 - 0.55 * asian) + 0.85 * crease)
                .clamp(0., 1.75),
            fold: asian,
            open: woman,
        }
    }
}

pub(super) fn fit_lids(
    points: &mut [Vec3],
    rings: &[Vec<usize>],
    model: &BaseModel,
    helper: &[u32],
    (raw_center, raw_radius): (Vec3, f32),
    spacing: f32,
    lid: LidShape,
) {
    let (center, radius) = globe(points, helper);
    if radius < 1e-5 || raw_radius < 1e-5 {
        return;
    }
    let side = center.x.signum();
    let globe_frame = Globe {
        center,
        radius,
        side,
    };
    let before = Globe {
        center: raw_center,
        radius: raw_radius,
        side,
    };
    let grid = |frame: Globe| -> Grid {
        std::array::from_fn(|row| std::array::from_fn(|i| frame.local(points[rings[row][i]])))
    };
    let raw = grid(globe_frame);
    let around = grid(before);
    let rest = std::array::from_fn(|i| model.logical_positions[rings[2][i]]);
    let opening = Opening::measure(&around[2], 0.5 * spacing / radius, lid);
    // How far the raw skin over the crease stands out from the raw ball.
    let fullness = around[6].map(|v| smooth((v.length() - 1.15) / 0.17));
    let mut fitted = raw;
    let shares = shares(&rest);
    margin(&mut fitted, &opening, &shares);
    skin(&mut fitted, &raw);
    fold(&mut fitted, &fullness, &shares, lid);
    for (row, ring) in rings.iter().enumerate().take(ROWS) {
        for (i, &vertex) in ring.iter().enumerate() {
            points[vertex] = globe_frame.world(fitted[row][i]);
        }
    }
}

/// The height of the tear film, of the waterline and of the lash roots over the globe.
const FILM: f32 = 0.014;
const SHELF: f32 = 0.052;
const ROLL: f32 = 0.103;
/// The distance of the waterline and of the lash roots from the line of the lid.
const SHELF_OUT: f32 = 0.017;
const ROLL_OUT: f32 = 0.067;

/// The depth of a lid on a sphere of the radius `r`. The corners lie beside the ball: there the
/// lid goes on to the side in place of the back. It leaves the ball sooner at the nose, where
/// the caruncle holds it off.
fn lid_depth(at: Vec2, r: f32) -> f32 {
    let nose = smooth(at.x / (0.6 * r));
    let (bends, ends) = (0.75 - 0.13 * nose, 0.95 - 0.11 * nose);
    let out = at.length() / r;
    let on_ball = if out < bends {
        out
    } else {
        bends + (ends - bends) * ((out - bends) / (ends - bends)).tanh()
    };
    r * (1. - on_ball * on_ball).sqrt()
}

/// The free edge of both lids. The root of the tear film enters the globe, so even the chords
/// between sphere vertices meet the socket. The shelf above it is the waterline: it rolls towards
/// the lash roots and gives the lid its thickness.
///
/// The film ends before the corners of the opening. From there on a small mound fills the space
/// between both lids: it comes out of the ball and rises to the waterline. At the nose it is the
/// caruncle.
fn margin(fitted: &mut Grid, opening: &Opening, shares: &[f32; N]) {
    /// How far the film reaches to the temple, and to the nose on the lower and the upper lid.
    const TEMPLE: f32 = 0.95;
    const NOSE: [f32; 2] = [0.84, 0.90];
    let line: [Vec2; N] = std::array::from_fn(|i| {
        let upper = (OUTER..=INNER).contains(&i);
        opening.along(upper, shares[i])
    });
    for i in 0..N {
        let upper = (OUTER..=INNER).contains(&i);
        let tangent = (line[(i + 1) % N] - line[(i + N - 1) % N]).normalize_or_zero();
        // The loop runs over the top from the temple to the nose, and back below the eye.
        let outward = tangent.perp();
        let lake = smooth((shares[i] - 0.72) / 0.24);
        let lateral = 1. - smooth(shares[i] / 0.16);
        let width = 1. - 0.45 * lateral - 0.25 * lake;
        let turn = if upper { 0.75 } else { 1. };
        let shelf = line[i] + outward * (SHELF_OUT * turn * width);
        let roll = line[i] + outward * (ROLL_OUT * turn * width);
        // Keep the upper roots forward of the lower roots even when the eyelids touch.
        let forward = if upper { 0.012 } else { -0.008 } * (1. - lake) * (1. - lateral);
        let shelf = shelf.extend(lid_depth(shelf, 1. + SHELF * width));
        let roll = roll.extend(lid_depth(roll, 1. + ROLL * width + forward));

        let nose = NOSE[usize::from(upper)];
        let [temple, nose] = [TEMPLE, nose].map(|end| (end * end - line[i].y.powi(2)).sqrt());
        let on_ball = line[i].x.clamp(-temple, nose);
        let beyond = line[i].x - on_ball;
        let mound = smooth(beyond.abs() / 0.12);
        let sphere = |at: Vec2, r: f32| {
            let at = at.clamp_length_max(0.972 * r);
            at.extend((r * r - at.length_squared()).max(0.).sqrt())
        };
        let contact = Vec2::new(on_ball + 0.3 * beyond, line[i].y);
        let inside = contact - outward * ((0.044 + 0.08 * mound) * turn * width);
        let film = sphere(contact, 1. + FILM);
        let crest = contact.extend(film.z.max(shelf.z - 0.075));
        fitted[0][i] = sphere(inside, 0.927);
        fitted[1][i] = film.lerp(crest, mound);
        fitted[2][i] = shelf;
        fitted[3][i] = roll;
    }
}

/// Slide the skin around the eye after its margin. The shift fades out toward the brow and the
/// cheek. A vertex that slides takes the depth of the raw skin at its new place, so the brow
/// bone and the side of the nose keep their shape.
fn skin(fitted: &mut Grid, raw: &Grid) {
    for i in 0..N {
        let shift = fitted[ROOTS][i] - raw[ROOTS][i];
        let edge = fitted[ROOTS][i];
        // An edge that moves into the raw opening finds no skin there. It starts at the raw edge.
        let lift = edge.z - depth(raw, edge.truncate()).unwrap_or(raw[ROOTS][i].z);
        let mut found = [false; ROWS];
        for row in ROOTS + 1..ROWS {
            let share = 1. - smooth((row - ROOTS) as f32 / (ROWS - ROOTS) as f32);
            let from = raw[row][i];
            let at = from.truncate() + shift.truncate() * share;
            let z = depth(raw, at);
            found[row] = z.is_some();
            // The lid follows the globe near its edge.
            fitted[row][i] = at.extend(z.unwrap_or(from.z) + lift * share * share);
        }
        // A deep epicanthic fold doubles back over the tear duct. Lay its rows out in order.
        let (start, end) = (fitted[ROOTS][i], fitted[ROWS - 1][i]);
        let across = (end - start).truncate();
        let span = across.length_squared().max(1e-9);
        let mut last = 0.;
        for (row, ring) in fitted.iter_mut().enumerate().take(ROWS - 1).skip(ROOTS + 1) {
            let v = &mut ring[i];
            let place = (*v - start).truncate().dot(across) / span;
            let least = last + 0.3 * (1. - last) / (ROWS - row) as f32;
            last = place.max(least).min(1. - 0.03 * (ROWS - 1 - row) as f32);
            let moved = last - place;
            // A place without raw skin takes its depth from the rows at both ends.
            let guide = start.z + (end.z - start.z) * last;
            let guided = if found[row] {
                smooth(moved.abs() / 0.12)
            } else {
                1.
            };
            *v += (across * moved).extend((guide - v.z) * guided);
        }
    }
}

/// The crease of the upper lid: a thin plate over the globe from the lash roots to the crease,
/// and above it the skin of the brow, which hangs a little over the crease. hm08 has a plain slope
/// there, which is the shape of a lid without a crease. A low or full brow leaves less room and
/// hides more of the plate.
fn fold(fitted: &mut Grid, fullness: &[f32; N], shares: &[f32; N], lid: LidShape) {
    // Even a lid without a crease follows the plate a little: the raw slope can have dents.
    let creased = 0.4 + 0.6 * smooth((lid.crease - 0.06) / 0.36);
    for i in OUTER + 1..INNER {
        let strength =
            creased * smooth((shares[i] - 0.02) / 0.30) * smooth((0.98 - shares[i]) / 0.30);
        let root = fitted[ROOTS][i];
        let outward = {
            let along = (fitted[ROOTS][i + 1] - fitted[ROOTS][i - 1]).truncate();
            along.normalize_or_zero().perp()
        };
        let place = |v: Vec3| (v - root).truncate().dot(outward);
        let room = place(fitted[ROWS - 1][i]);
        // Fuller lids, as in many East Asian faces, have a lower and softer crease.
        let full = fullness[i] * (1. - 0.5 * lid.open);
        let crease = ((0.225 - 0.105 * full) * lid.crease)
            .min(0.46 * room)
            .max(0.036);
        let hang = 0.07 - 0.02 * full;
        let depth_of = |row: usize| fitted[row][i].length();
        let above = depth_of(8);
        let target = [
            (4, 0.34 * crease, 1.118),
            (5, 0.70 * crease, 1.124),
            (6, crease, 1.112 + 0.045 * full),
            (7, crease + 0.014, (1.104 + hang).min(above)),
        ];
        for (row, along, r) in target {
            let v = fitted[row][i];
            let r = r + 0.6 * full * (v.length() - r).max(0.);
            let at = v.truncate() + outward * (along - place(v));
            let goal = at.extend(lid_depth(at, r));
            fitted[row][i] = v.lerp(goal, strength);
        }
        // Fill the step between the crease and the brow evenly.
        let (low, high) = (fitted[7][i], fitted[10][i]);
        for (row, t) in [(8, 0.36), (9, 0.70)] {
            let v = fitted[row][i];
            let goal = low.lerp(high, t);
            let goal = goal.truncate().extend(goal.z.max(v.z - 0.02));
            fitted[row][i] = v.lerp(goal, 0.6 * strength);
        }
    }
}

impl RestFace {
    /// The rings of vertices around an eye, from the opening to the skin, and the places in a
    /// ring that belong to the upper and to the lower lid, from the nose to the temple.
    pub(crate) fn lid_columns(&self, side: usize) -> (&[Vec<usize>], [Vec<usize>; 2]) {
        let upper = (OUTER..=INNER).rev().collect();
        let lower = (INNER..=N + OUTER).map(|i| i % N).collect();
        (&self.lids[side], [upper, lower])
    }

    /// The tear film is concave in cross section. Follow the normal of the
    /// globe at contact, then turn into the shelf. The wider dry skin uses
    /// the ordinary area normals. Keep both UV copies of the return equal.
    pub(crate) fn margin_normals(
        &self,
        body: &mut RenderGeometry,
        positions: &[Vec3],
        [left, right]: [Vec3; 2],
        finer: Option<&Refinement>,
    ) {
        let mut wet = vec![None; positions.len()];
        for (rings, center) in self.lids.iter().zip([right, left]) {
            let at = |i: usize| positions[rings[1][i]];
            let film = (0..N)
                .map(|i| at(i).distance(center))
                .fold(f32::MAX, f32::min);
            for i in 0..N {
                // The mounds at both corners stand off the ball. They are skin and no film.
                if at(i).distance(center) > 1.02 * film {
                    continue;
                }
                let along = at((i + 1) % N) - at((i + N - 1) % N);
                let radial = (at(i) - center).normalize_or(Vec3::Z);
                let into = -center.x.signum() * along.cross(radial).normalize_or_zero();
                wet[rings[0][i]] = Some(radial);
                wet[rings[1][i]] = Some((radial + 0.71 * into).normalize_or(radial));
            }
        }
        if let Some(finer) = finer {
            // A vertex between the film and the dry skin turns from one to the other.
            for ((film, share), normal) in finer.between(&wet).into_iter().zip(&mut body.normals) {
                if share > 0. {
                    *normal = (film + *normal * (1. - share)).normalize_or(*normal);
                }
            }
            return;
        }
        for (&logical, normal) in body.render_to_logical.iter().zip(&mut body.normals) {
            if let Some(n) = wet[logical as usize] {
                *normal = n;
            }
        }
    }

    /// The vertices whose influences meet at the contact line of a closed eye.
    pub(crate) fn lid_margin(&self) -> impl Iterator<Item = usize> {
        self.lids
            .iter()
            .flat_map(|rings| rings.iter().take(4).flatten().copied())
    }

    /// The source weights vary sharply across the free margin. A blink then
    /// shears the wet edge through the eye and detaches the lash strip.
    /// Rotate each radial section together, with less travel at the corners.
    pub(crate) fn lid_weights(
        &self,
        points: &[Vec3],
        bones: &[BoneDefinition],
        globals: &[Mat4],
        weights: &mut [Vec<Influence>],
    ) -> HumanResult<()> {
        let find = |name| bones.iter().position(|b| b.name == name);
        let Some(head) = find("Head") else {
            return Ok(());
        };
        for (side, rings) in self.lids.iter().enumerate() {
            let [Some(top), Some(bottom)] = LID_JOINTS[side].map(find) else {
                continue;
            };
            let pivot = globals[top].w_axis.truncate();
            let blink = Blink::measure(rings, points, pivot);
            for i in 0..N {
                let upper = (OUTER..=INNER).contains(&i);
                let joint = if upper { top } else { bottom };
                let amount = blink.weight(i, upper);
                let section = [
                    Influence {
                        bone: head as u32,
                        weight: 1. - amount,
                    },
                    Influence {
                        bone: joint as u32,
                        weight: amount,
                    },
                ];
                for (row, ring) in rings.iter().enumerate().take(ROWS - 1) {
                    let vertex = ring[i];
                    // The plate turns with its crease as one piece, so it keeps its height over
                    // the cornea. The skin of the fold above it opens.
                    let fade = smooth((row as f32 - 6.) / 4.);
                    let mut blended = weights[vertex].clone();
                    for old in &mut blended {
                        old.weight *= fade;
                    }
                    blended.extend(section.map(|w| Influence {
                        weight: w.weight * (1. - fade),
                        ..w
                    }));
                    weights[vertex] = merge_weights(blended, vertex)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn fit_closure(&self, rig: &FittedRig, points: &[Vec3], units: &mut [PoseUnit]) {
        for (i, names) in LID_JOINTS.iter().enumerate() {
            let Some(pivot) = rig.rest_point(names[0]) else {
                continue;
            };
            let full = Blink::measure(&self.lids[i], points, pivot).full;
            let Some(close) = units.iter_mut().find(|u| u.id == LID_UNITS[i][2]) else {
                continue;
            };
            for channel in close.positive.iter_mut().filter(|c| c.bone == names[0]) {
                let (axis, angle) = channel.rotation.to_axis_angle();
                if angle > 0. && full > angle {
                    channel.rotation = Quat::from_axis_angle(axis, full);
                }
            }
        }
    }
}

/// The native upper lid closes by about 0.58 rad. Tall or wide eye
/// morphs can require more travel. Fit the rotation and the local share
/// of that rotation together, before the rig signature is computed.
struct Blink {
    angles: [f32; N],
    /// How near a column is to a corner of the opening, from 0 to 1.
    corner: [f32; N],
    full: f32,
}

impl Blink {
    fn measure(rings: &[Vec<usize>], points: &[Vec3], pivot: Vec3) -> Self {
        let place = |row: usize, i: usize| points[rings[row][i]] - pivot;
        let film = (0..N)
            .map(|i| place(1, i).length())
            .fold(f32::MAX, f32::min);
        // The line of the lids, on the film. The film itself ends before the corners.
        let rim: [Vec3; N] = std::array::from_fn(|i| {
            let [shelf, roll] = [place(2, i), place(3, i)];
            let line = shelf - (roll - shelf) * (SHELF_OUT / (ROLL_OUT - SHELF_OUT));
            let at = Vec2::new(-pivot.x.signum() * line.x, line.y) / film;
            at.extend(lid_depth(at, 1.))
        });
        let angles = std::array::from_fn(|i| opening(&rim, i, (OUTER..=INNER).contains(&i)));
        let maximum = angles[OUTER..=INNER].iter().copied().fold(0., f32::max);
        Self {
            corner: rim.map(|v| smooth((v.x.abs() - 0.55) / 0.3)),
            angles,
            full: (maximum + 0.031).clamp(0.58, 1.08),
        }
    }

    fn weight(&self, i: usize, upper: bool) -> f32 {
        let gap = self.angles[i];
        if !upper {
            return (gap / (self.full - 0.09)).min(0.97);
        }
        // Invert the angle of a linear blend between the head and the
        // rotated lid. A small overlap hides the submerged return, and a larger
        // one at the corners the mounds between the lids.
        let overlap = (0.031 + 0.045 * self.corner[i]) * smooth(gap / 0.25);
        let angle = (gap + overlap).min(self.full);
        angle.sin() / (angle.sin() + (self.full - angle).sin())
    }
}

/// Angle between both margins about the lid pivot at the same horizontal
/// position. The two arcs have different spacing and angles on each actor.
fn opening(rim: &[Vec3; N], i: usize, upper: bool) -> f32 {
    let v = rim[i];
    let other = if upper {
        INNER..N + OUTER
    } else {
        OUTER..INNER
    };
    let mut angle = 0.0_f32;
    for j in other {
        let a = rim[j % N];
        let b = rim[(j + 1) % N];
        if (b.x - a.x).abs() < 1e-7 {
            continue;
        }
        let t = (v.x - a.x) / (b.x - a.x);
        if (0.0..=1.0).contains(&t) {
            let p = a.lerp(b, t);
            let gap = v.y.atan2(v.z) - p.y.atan2(p.z);
            angle = angle.max(if upper { gap } else { -gap });
        }
    }
    angle
}

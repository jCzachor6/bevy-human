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
    face::{globe, lash_grid, strands::interpolate_weights},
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
/// reads as the eye of a doll. In a real eye both corners lie below the pupil, the upper lid is a
/// high arch over the top of the iris, and the lower lid is nearly flat and touches its lower edge.
/// Keep what a body and its modifiers change around the mean of the raw shapes, and give it the
/// proportions of a real eye.
#[derive(Clone, Copy, Debug)]
struct Opening {
    outer: Vec2,
    inner: Vec2,
    /// The height of the arch of each lid over the line between the corners.
    upper: f32,
    lower: f32,
}

/// The arch of a lid from the outer corner (0) to the inner corner (1). The upper lid has its top
/// a little to the temple.
fn arch(upper: bool, t: f32) -> f32 {
    if upper {
        1. - (2. * t.powf(0.92) - 1.).abs().powf(2.15)
    } else {
        1. - (2. * t.powf(0.96) - 1.).abs().powf(2.5)
    }
}

impl Opening {
    /// `half_distance` is half the distance between both eyes in radii of the globe.
    fn measure(rim: &[Vec3; N], half_distance: f32) -> Self {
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
        // The distance between the inner corners is close to the width of one eye.
        let reach = (0.66 * half_distance - 0.30).clamp(0.78, 0.96);
        let x = [
            -(0.94 + 0.35 * (-outer.x - 0.82)).clamp(0.80, 0.98),
            (reach + 0.5 * (inner.x - 0.72)).clamp(0.70, 0.98),
        ];
        let middle = -0.225 + 0.3 * (0.5 * (outer.y + inner.y) + 0.15);
        let tilt = 0.075 + 0.65 * (outer.y - inner.y);
        let y = [middle + 0.5 * tilt, middle - 0.5 * tilt];
        let top = (0.29 + 0.6 * (top - bottom - 0.55)).clamp(0.06, 0.46);
        let bottom = -0.385 + 0.3 * (bottom + 0.36);
        let pupil = -x[0] / (x[1] - x[0]);
        let line = y[0] + (y[1] - y[0]) * pupil;
        Self {
            outer: Vec2::new(x[0], y[0]),
            inner: Vec2::new(x[1], y[1]),
            upper: (top - line).max(0.05) / arch(true, pupil),
            lower: (line - bottom).max(0.03) / arch(false, pupil),
        }
    }

    fn point(&self, upper: bool, t: f32) -> Vec2 {
        let line = self.outer.lerp(self.inner, t);
        let rise = if upper { self.upper } else { -self.lower };
        line + Vec2::Y * (rise * arch(upper, t))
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

pub(super) fn fit_lids(
    points: &mut [Vec3],
    rings: &[Vec<usize>],
    model: &BaseModel,
    helper: &[u32],
    spacing: f32,
    lashes: [&str; 2],
) {
    let (center, radius) = globe(points, helper);
    if radius < 1e-5 {
        return;
    }
    let globe_frame = Globe {
        center,
        radius,
        side: center.x.signum(),
    };
    let raw: Grid = std::array::from_fn(|row| {
        std::array::from_fn(|i| globe_frame.local(points[rings[row][i]]))
    });
    let rest = std::array::from_fn(|i| model.logical_positions[rings[2][i]]);
    let opening = Opening::measure(&raw[2], 0.5 * spacing / radius);
    let mut fitted = raw;
    let shares = shares(&rest);
    margin(&mut fitted, &opening, &shares);
    skin(&mut fitted, &raw);
    fold(&mut fitted, &raw, &shares);
    for (row, ring) in rings.iter().enumerate().take(ROWS) {
        for (i, &vertex) in ring.iter().enumerate() {
            points[vertex] = globe_frame.world(fitted[row][i]);
        }
    }
    // The first row casts a soft contact shade on the sphere. The next
    // row is the start of the hairs. Keep both bound to the same section.
    for (strip, name) in lashes.into_iter().enumerate() {
        let upper = strip == 1;
        let Ok(rows) = lash_grid(model, name, globe(&model.logical_positions, helper).0) else {
            continue;
        };
        let root = usize::from(rows.len() > 2);
        for col in 0..rows[0].len() {
            let at = lash_anchor(model, rings, rows[0][col], upper);
            let edge = |row: usize| points[rings[row][at.a]].lerp(points[rings[row][at.b]], at.t);
            let seat = edge(3);
            let contact = edge(1);
            let across = ((seat.x - center.x) / radius).abs();
            let taper = 1. - smooth((across - 0.39) / 0.54);
            let direction = (seat - center).normalize_or(Vec3::Z);
            let shade = if upper { -0.137 } else { 0.084 };
            let shadow =
                (contact - center + Vec3::Y * (shade * radius * taper)).normalize_or(direction);
            let curl = if upper { 0.254 } else { -0.212 };
            let reach = if upper { 0.42 } else { 0.237 };
            let fan = (direction + Vec3::Z * 0.70).normalize_or(Vec3::Z);
            for (row, ids) in rows.iter().enumerate() {
                let p = &mut points[ids[col] as usize];
                if row < root {
                    *p = center + shadow * (1.031 * radius);
                    continue;
                }
                let t = (row - root) as f32 / (rows.len() - 1 - root) as f32;
                // The first part projects forward. Most curl is in the
                // distal half. Sweep the lateral hairs round the globe.
                let out = reach * (1. - (1. - t).powi(2));
                let lift = if upper {
                    curl * (1.14 * t * t - 0.14 * t)
                } else {
                    curl * (0.24 * t + 0.76 * t * t)
                };
                let travel = fan * out + Vec3::Y * (lift - 0.81 * fan.y * out);
                *p = seat + radius * (travel * (0.60 + 0.40 * taper) + 0.0007 * direction);
            }
        }
    }
}

/// The free edge of both lids. The root of the tear film enters the globe, so even the chords
/// between sphere vertices meet the socket. The shelf above it is the waterline: it rolls towards
/// the lash roots and gives the lid its thickness. At the inner corner the film ends before the
/// skin does. The raised tissue between both is the caruncle.
fn margin(fitted: &mut Grid, opening: &Opening, shares: &[f32; N]) {
    const CARUNCLE: f32 = 0.13;
    let film = Opening {
        inner: opening.inner + Vec2::new(-CARUNCLE, 0.012),
        ..*opening
    };
    let along = |shape: &Opening, i: usize| shape.along((OUTER..=INNER).contains(&i), shares[i]);
    let line: [Vec2; N] = std::array::from_fn(|i| along(opening, i));
    for i in 0..N {
        let upper = (OUTER..=INNER).contains(&i);
        let tangent = (line[(i + 1) % N] - line[(i + N - 1) % N]).normalize_or_zero();
        // The loop runs over the top from the temple to the nose, and back below the eye.
        let outward = tangent.perp();
        let lake = smooth((shares[i] - 0.72) / 0.24);
        let lateral = 1. - smooth(shares[i] / 0.16);
        let width = 1. - 0.45 * lateral - 0.25 * lake;
        let turn = if upper { 0.75 } else { 1. };
        let contact = line[i].lerp(along(&film, i), lake);
        let shelf = line[i] + outward * (0.014 * turn * width);
        let roll = line[i] + outward * (0.056 * turn * width);
        // Keep the upper roots forward of the lower roots even when the eyelids touch.
        let forward = if upper { 0.012 } else { -0.008 } * (1. - lake) * (1. - lateral);
        let section = [
            (contact - outward * (0.044 * turn * width), -0.073),
            (contact, 0.014),
            (shelf, 0.052 * width + 0.075 * lake),
            (roll, 0.103 * width + 0.080 * lake + forward),
        ];
        for (row, (at, height)) in section.into_iter().enumerate() {
            let r = 1. + height;
            let at = at.clamp_length_max(0.972 * r);
            fitted[row][i] = at.extend((r * r - at.length_squared()).max(0.).sqrt());
        }
    }
}

/// Slide the skin around the eye after its margin. The shift fades out toward the brow and the
/// cheek. A vertex that slides takes the depth of the raw skin at its new place, so the brow
/// bone and the side of the nose keep their shape.
fn skin(fitted: &mut Grid, raw: &Grid) {
    for i in 0..N {
        let shift = fitted[ROOTS][i] - raw[ROOTS][i];
        let edge = fitted[ROOTS][i];
        let lift = edge.z - depth(raw, edge.truncate()).unwrap_or(raw[ROOTS][i].z + shift.z);
        for row in ROOTS + 1..ROWS {
            let share = 1. - smooth((row - ROOTS) as f32 / (ROWS - ROOTS) as f32);
            let from = raw[row][i];
            let at = from.truncate() + shift.truncate() * share;
            let z = depth(raw, at).unwrap_or(from.z + shift.z * share);
            // The lid follows the globe near its edge.
            fitted[row][i] = at.extend(z + lift * share * share);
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
            let guide = start.z + (end.z - start.z) * last;
            *v += (across * moved).extend((guide - v.z) * smooth(moved.abs() / 0.12));
        }
    }
}

/// The crease of the upper lid: a thin plate over the globe from the lash roots to the crease,
/// and above it the skin of the brow, which hangs a little over the crease. hm08 has a plain slope
/// there. A low or full brow leaves less room and hides more of the plate.
fn fold(fitted: &mut Grid, raw: &Grid, shares: &[f32; N]) {
    for i in OUTER + 1..INNER {
        let strength = smooth((shares[i] - 0.02) / 0.30) * smooth((0.98 - shares[i]) / 0.30);
        let root = fitted[ROOTS][i];
        let outward = {
            let along = (fitted[ROOTS][i + 1] - fitted[ROOTS][i - 1]).truncate();
            along.normalize_or_zero().perp()
        };
        let place = |v: Vec3| (v - root).truncate().dot(outward);
        let room = place(fitted[ROWS - 1][i]);
        // Fuller lids, as in many East Asian faces, have a lower and softer crease.
        let full = smooth((raw[6][i].length() - 1.15) / 0.17);
        let crease = (0.19 - 0.09 * full).min(0.46 * room).max(0.03);
        let hang = 0.07 - 0.02 * full;
        let depth_of = |row: usize| fitted[row][i].length();
        let above = depth_of(8);
        let target = [
            (4, 0.34 * crease, 1.112),
            (5, 0.70 * crease, 1.114),
            (6, crease, 1.094 + 0.05 * full),
            (7, crease + 0.012, (1.094 + hang).min(above)),
        ];
        for (row, along, r) in target {
            let v = fitted[row][i];
            let r = r + 0.6 * full * (v.length() - r).max(0.);
            let at = v.truncate() + outward * (along - place(v));
            let goal = at.extend((r * r - at.length_squared()).max(0.05).sqrt());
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

struct Anchor {
    a: usize,
    b: usize,
    t: f32,
}

/// Match each column once in the base model. The same interpolation anchors
/// both its fitted positions and its joint influences to the rim.
fn lash_anchor(model: &BaseModel, rings: &[Vec<usize>], vertex: u32, upper: bool) -> Anchor {
    let rest = &model.logical_positions;
    let root = rest[vertex as usize].truncate();
    let arc = if upper {
        OUTER..INNER
    } else {
        INNER..N + OUTER
    };
    arc.map(|i| {
        let (a, b) = (i % N, (i + 1) % N);
        let p = rest[rings[2][a]].truncate();
        let v = rest[rings[2][b]].truncate() - p;
        let t = ((root - p).dot(v) / v.length_squared().max(1e-12)).clamp(0., 1.);
        (root.distance_squared(p + t * v), Anchor { a, b, t })
    })
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .unwrap()
    .1
}

impl RestFace {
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
            for i in 0..N {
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
        model: &BaseModel,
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
            let Some(helper) = model
                .groups
                .get(super::SIDES[side].0)
                .filter(|v| !v.is_empty())
            else {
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
                for (row, ring) in rings.iter().take(6).enumerate() {
                    let vertex = ring[i];
                    let fade = smooth((row as f32 - 3.) / 3.);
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

            // Reuse the two adjacent skin weights for the entire length
            // of each lash. Both CPU and four-weight GPU skinning keep them.
            for (strip, name) in super::LASHES[side].iter().enumerate() {
                let Ok(rows) = lash_grid(model, name, globe(&model.logical_positions, helper).0)
                else {
                    continue;
                };
                for (col, &root) in rows[0].iter().enumerate() {
                    let anchor = lash_anchor(model, rings, root, strip == 1);
                    let fixed = interpolate_weights(
                        weights,
                        [rings[3][anchor.a], rings[3][anchor.b]],
                        [1. - anchor.t, anchor.t],
                        root as usize,
                    )?;
                    for row in &rows {
                        weights[row[col] as usize].clone_from(&fixed);
                    }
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
    full: f32,
}

impl Blink {
    fn measure(rings: &[Vec<usize>], points: &[Vec3], pivot: Vec3) -> Self {
        let rim: [Vec3; N] = std::array::from_fn(|i| points[rings[1][i]] - pivot);
        let angles = std::array::from_fn(|i| opening(&rim, i, (OUTER..=INNER).contains(&i)));
        let maximum = angles[OUTER..=INNER].iter().copied().fold(0., f32::max);
        Self {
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
        // rotated lid. A small overlap hides the submerged return.
        let angle = (gap + (gap * 0.095).min(0.031)).min(self.full);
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

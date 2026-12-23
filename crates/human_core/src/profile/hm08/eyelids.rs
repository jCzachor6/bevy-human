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

pub(super) fn fit_lids(
    points: &mut [Vec3],
    rings: &[Vec<usize>],
    model: &BaseModel,
    helper: &[u32],
    lashes: [&str; 2],
) {
    let (center, radius) = globe(points, helper);
    if radius < 1e-5 {
        return;
    }
    let rim = &rings[2];
    let inner = (1..eyes::AROUND)
        .min_by(|a, b| points[rim[*a]].x.abs().total_cmp(&points[rim[*b]].x.abs()))
        .unwrap();
    // Use a point on each lid above/below the centre of the fitted sphere.
    let middle = |arc: &[usize]| {
        let delta = |i: usize| (points[i].x - center.x).abs();
        points[*arc
            .iter()
            .min_by(|a, b| delta(**a).total_cmp(&delta(**b)))
            .unwrap()]
        .y
    };
    let top = middle(&rim[..=inner]);
    let bottom = middle(&rim[inner..]);
    // Shift both lids together. Keep the individual opening and the crease.
    let shift = ((center.y - (top + bottom) * 0.5 - radius * 0.041) * 0.82)
        .clamp(-radius * 0.13, radius * 0.17);
    // Let the upper lid cover the top of the iris in a relaxed gaze. The
    // narrow openings already have this overlap.
    let relax = ((top - bottom) / radius - 0.48).clamp(0., 0.23) * 0.62 * radius;
    let offset = |p: Vec3| {
        let across = (p.x - center.x).abs() / radius;
        let outer = (p.x.abs() - center.x.abs()) / radius;
        let upper = smooth((p.y - bottom) / (top - bottom).max(radius * 0.1));
        let y = shift * (1. - 0.55 * smooth((across - 0.25) / 0.65))
            - relax * upper * (1. - smooth((across - 0.1) / 0.8))
            + radius * 0.093 * smooth((outer + 0.1) / 0.85);
        let z = ((p.z - center.z).powi(2) - 2. * y * (p.y - center.y) - y * y)
            .max(0.)
            .sqrt();
        Vec3::new(
            0.,
            y,
            (z - (p.z - center.z)).clamp(-0.06 * radius, 0.06 * radius),
        )
    };
    for (ring, row) in rings.iter().enumerate() {
        let weight = 1. - smooth((ring as f32 - 2.) / (eyes::RINGS - 2) as f32);
        for &i in row {
            points[i] += offset(points[i]) * weight;
        }
    }
    margin(points, rings, center, radius);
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

// The hm08 loop runs over the upper lid first. The lateral turn of the
// *visible* edge is two columns past the start of the socket's UV seam.
const OUTER: usize = 2;
const INNER: usize = 16;
const N: usize = eyes::AROUND;

/// In units of the individual eye radius. The root of the tear film enters
/// the globe, so even the chords between sphere vertices meet the socket.
/// The shallow ledge above it rolls towards the lash roots. Its projection
/// follows the local outline rather than a horizontal band across the face.
fn margin(points: &mut [Vec3], rings: &[Vec<usize>], center: Vec3, radius: f32) {
    let rim: [Vec3; N] = std::array::from_fn(|i| (points[rings[2][i]] - center) / radius);
    let side = center.x.signum();
    let line: [Vec3; N] = std::array::from_fn(|i| {
        let duct = 1. - smooth((i as f32 - 15.).abs() / 3.8);
        let edge = (points[rings[1][i]] - center) / radius;
        rim[i].lerp(edge, 0.12 + 0.78 * duct)
    });
    for i in 0..N {
        let before = line[(i + N - 1) % N];
        let after = line[(i + 1) % N];
        let tangent = (after - before).truncate().normalize_or_zero();
        let outward = -side * tangent.perp();
        let local = |row: usize| (points[rings[row][i]] - center) / radius;
        let medial = 1. - smooth((i as f32 - 15.).abs() / 3.8);
        let distance = i.abs_diff(OUTER);
        let lateral = 1. - smooth(distance.min(N - distance) as f32 / 4.);
        let width = 1. - 0.51 * lateral;
        let upper = (OUTER..=INNER).contains(&i);
        let turn = if upper { 0.70 } else { 1. };
        let contact = line[i]
            .lerp(0.5 * (before + after), 0.23 + 0.44 * medial)
            .truncate();
        // Keep the medial corner broad. The raised middle of this fold is
        // the caruncle. It returns into the skin at both ends of the loop.
        let shelf = contact + 0.012 * turn * width * outward;
        // The two dry edges meet outside the wet seam. Keep the upper
        // roots forward of the lower roots even when the eyelids touch.
        let roll = contact + 0.059 * turn * width * outward;
        let skin = local(3);
        let upper_bias = if upper { 1. } else { -1. };
        let thickness = ((skin.length() - 1.) * 0.16 + 0.084).clamp(0.091, 0.112)
            + 0.016 * upper_bias * (1. - medial) * (1. - lateral);
        let section = [
            (contact - 0.044 * turn * width * outward, -0.073),
            (contact, 0.016),
            (
                shelf.lerp(rim[i].truncate(), 0.70 * medial),
                0.051 * width + 0.061 * medial + 0.015 * medial * medial,
            ),
            (
                roll.lerp(skin.truncate(), 0.27 + 0.73 * medial),
                thickness * width + 0.050 * medial,
            ),
        ];
        let project = |(xy, height): (Vec2, f32)| {
            let r = 1. + height;
            let xy = xy.clamp_length_max(0.965 * r);
            xy.extend((r * r - xy.length_squared()).max(0.).sqrt())
        };
        let rolled = section.map(project);
        let delta = rolled[3] - skin;
        for (row, p) in rolled.into_iter().enumerate() {
            points[rings[row][i]] = center + p * radius;
        }
        // A deep epicanthic fold can double back over the tear duct.
        // Measure the reversal before fitting the clearance. Spread the
        // turn over the dry rows and keep the rim and cheek fixed.
        let start = points[rings[3][i]];
        let end = points[rings[eyes::RINGS][i]];
        let across = (end - start).truncate().normalize_or_zero();
        let reversal = (points[rings[6][i]] - points[rings[7][i]])
            .truncate()
            .dot(across);
        let soften = smooth(reversal / (0.105 * radius))
            * (1. - smooth(((i as f32 - 15.).abs() - 2.) / 3.5));
        // Carry the change of depth into the fold without a step at the
        // first dry row. Fade to the original shape before the crease.
        for (row, ring) in rings.iter().enumerate().skip(4) {
            let fold = &mut points[ring[i]];
            *fold += delta * (radius * smooth((7. - row as f32) / 4.));
            if soften > 0. {
                let t = (row - 3) as f32 / (eyes::RINGS - 3) as f32;
                let guide = start.lerp(end, t * (0.65 + 0.35 * t));
                *fold += (guide - *fold) * Vec3::new(0.96, 0.96, 0.67) * soften;
            }
            // A low crease or epicanthic fold can cover the lash roots.
            // Keep space for the hairs where the skin projects forward.
            let relative = (*fold - center) / radius - rolled[3];
            let clearance = 0.012 * (row - 3) as f32 + 0.12 * relative.z.max(0.);
            let overlap = (clearance - relative.truncate().dot(outward)).max(0.);
            *fold += outward.extend(0.) * (radius * overlap * smooth((relative.z + 0.02) / 0.05));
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

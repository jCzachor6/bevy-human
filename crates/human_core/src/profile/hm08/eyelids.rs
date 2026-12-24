//! The moist margin is part of the continuous hm08 skin, from the inside
//! of the socket to the skin under the lashes. Fit it before rigging so the
//! render, export, and prebuilt paths all use the same surface.
use super::{
    face::{RestFace, smooth},
    layout::eyes,
};
use crate::{
    HumanResult, Mat4, Quat, Vec3,
    animation::PoseUnit,
    face::globe,
    geometry::RenderGeometry,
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

/// The height of the tear film over the ball.
const FILM: f32 = 0.012;
/// How far the rows from the waterline on stand over the ball at least. The raw edge is thinner in
/// some shapes, and there the ball would come through it.
const THICKNESS: [f32; 5] = [0.028, 0.060, 0.058, 0.048, 0.030];
/// The shortest way on the skin from the film to the waterline, and from there to the lash roots.
const STEPS: [f32; 2] = [0.018, 0.022];

/// Seat the lids of hm08 on the ball. Their line, their opening and their crease are those of the
/// raw shape: a vertex stays where it is, or goes along the skin of its own column to the next free
/// place. Only the root of the lid is new. It enters the ball, so no gap shows between both.
pub(super) fn fit_lids(points: &mut [Vec3], rings: &[Vec<usize>], helper: &[u32]) {
    let (center, radius) = globe(points, helper);
    if radius < 1e-5 {
        return;
    }
    let frame = Globe {
        center,
        radius,
        side: center.x.signum(),
    };
    let skins: [Skin; N] = std::array::from_fn(|i| {
        Skin::new(std::array::from_fn(|row| {
            frame.local(points[rings[row][i]])
        }))
    });
    let film: [Vec3; N] = std::array::from_fn(|i| {
        let line = skins[i].at(skins[i].line);
        line.normalize_or(Vec3::Z) * (1. + FILM)
    });
    for i in 0..N {
        // The loop runs over the top from the temple to the nose, and back below the eye.
        let along = (film[(i + 1) % N] - film[(i + N - 1) % N]).truncate();
        let inside = film[i].truncate() - along.normalize_or_zero().perp() * 0.05;
        let root = inside.extend((0.927_f32.powi(2) - inside.length_squared()).max(0.).sqrt());
        points[rings[0][i]] = frame.world(root);
        points[rings[1][i]] = frame.world(film[i]);
        let mut place = skins[i].line;
        for (k, least) in THICKNESS.into_iter().enumerate() {
            let row = k + 2;
            place = skins[i].places[row].max(place + STEPS.get(k).copied().unwrap_or_default());
            let v = skins[i].at(place);
            points[rings[row][i]] = frame.world(v * ((1. + least) / v.length()).max(1.));
        }
    }
}

/// The skin of one column from the inside of the socket to the brow or the cheek.
struct Skin {
    rows: [Vec3; ROWS],
    /// The way on the skin from the first row to each row.
    places: [f32; ROWS],
    /// The place where the skin comes out of the ball: the line of the lid.
    line: f32,
}

impl Skin {
    fn new(rows: [Vec3; ROWS]) -> Self {
        let mut places = [0.; ROWS];
        for k in 1..ROWS {
            places[k] = places[k - 1] + rows[k].distance(rows[k - 1]);
        }
        let over = rows.map(|v| v.length() - 1.);
        // Beside the tear duct some shapes stand off the ball from the first row on.
        let line = (1..ROWS)
            .find(|k| over[k - 1] < 0. && over[*k] >= 0.)
            .map_or(0., |k| {
                let share = over[k - 1] / (over[k - 1] - over[k]);
                places[k - 1] + share * (places[k] - places[k - 1])
            });
        Self { rows, places, line }
    }

    fn at(&self, place: f32) -> Vec3 {
        let next = self.places[1..ROWS - 1].partition_point(|p| *p < place) + 1;
        let [from, to] = [self.places[next - 1], self.places[next]];
        let share = ((place - from) / (to - from).max(1e-9)).clamp(0., 1.);
        self.rows[next - 1].lerp(self.rows[next], share)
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
        let angle = (gap + 0.031 * smooth(gap / 0.25)).min(self.full);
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

//! A soft bed at the lash roots, small raised fans and individual fine lashes.
//! The bed follows the two helper grids. The raised hairs share the brow
//! atlas layout, with their full length bound to the moving lid at the root.
use super::{
    FaceKind, LASHES, SIDES, Surface, flip, globe, group, lash_grid, mean,
    strands::{Patch, interpolate_weights, samples},
};
use crate::{
    HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::BaseModel,
    recipe::{Face, FaceInput},
    rig::Influence,
};

pub use super::strands::ATLAS;

// Pixel centres. The first row of each grid spans the contact shade.
pub(super) const LASH_TOP: f32 = 76.5 / 512.;
const UPPER_SHADE: f32 = 107.5 / 512.;
const LOWER_SHADE: f32 = 109.5 / 512.;
pub(super) const LASH_BOTTOM: f32 = 117.5 / 512.;

#[derive(Clone, Copy, Debug)]
pub struct LashShape {
    pub length: f32,
    pub fullness: f32,
    seed: u32,
}

impl LashShape {
    pub fn from_face(face: &Face) -> Self {
        let seed = FaceKind::Lashes.seed(face);
        let r = samples(seed, 0, 3);
        let input = |name, start, span, i: usize| match face.lashes.inputs.get(name) {
            Some(FaceInput::Number(n)) => *n as f32,
            _ => start + span * (r[i] + r[i + 1] + r[i + 2]) / 3.,
        };
        Self {
            seed,
            length: input("length", 0.77, 0.39, 0),
            fullness: input("fullness", 0.74, 0.52, 3),
        }
    }

    fn patches(self, upper: bool) -> impl Iterator<Item = (Patch, usize, usize)> {
        let density = (self.fullness - 0.5).clamp(0., 1.);
        let (start, groups, fine, singles) = if upper {
            (0, 23 + (23. * density).round() as usize, 0, 10)
        } else {
            (48, 8 + (8. * density).round() as usize, 10, 6)
        };
        (0..groups)
            .map(move |i| (Patch::Cluster(start + i), i, groups))
            .chain((0..singles).map(move |i| (Patch::Fine(fine + i), i, singles)))
    }
}

/// A root is sampled in arc length along the fitted lid. Keep the two
/// anchors for the rig, even on an asymmetric face.
struct Lid<'a> {
    roots: &'a [u32],
    arc: Vec<f32>,
    center: Vec3,
    radius: f32,
    upper: bool,
}

impl Lid<'_> {
    fn at(&self, u: f32) -> ([usize; 2], [f32; 2]) {
        let along = self.arc[self.arc.len() - 1] * u;
        let b = self
            .arc
            .partition_point(|d| *d < along)
            .clamp(1, self.roots.len() - 1);
        let a = b - 1;
        let t = ((along - self.arc[a]) / (self.arc[b] - self.arc[a]).max(1e-8)).clamp(0., 1.);
        (
            [self.roots[a] as usize, self.roots[b] as usize],
            [1. - t, t],
        )
    }
}

/// Hair direction in the local frame of the follicle. The root projects
/// forward first. The distal end turns up or down and sweeps to the temple.
struct Lash {
    root: Vec3,
    reach: Vec3,
    bend: Vec3,
    across: Vec3,
}

impl Lash {
    fn point(&self, t: f32, across: f32) -> Vec3 {
        let taper = 1. - 0.61 * t * t;
        self.root + self.reach * t + self.bend * (t * t) + self.across * (across * taper)
    }
}

fn hairs(
    surface: &mut Surface,
    skin: &mut Vec<Vec<Influence>>,
    positions: &[Vec3],
    weights: Option<&[Vec<Influence>]>,
    lid: &Lid<'_>,
    shape: LashShape,
    side: usize,
) -> HumanResult<()> {
    let sign = SIDES[side].1;
    let up = if lid.upper { 1. } else { -1. };
    let start = surface.indices.len();
    let first = surface.positions.len();
    for (patch, index, count) in shape.patches(lid.upper) {
        let (key, fine) = match patch {
            Patch::Cluster(i) => (i, false),
            Patch::Fine(i) => (64 + i, true),
            Patch::BrowRoots => unreachable!(),
        };
        // Related density on the two eyes with a different lean and length
        // per side. The tile key is independent of every other strand.
        let r = samples(shape.seed, (key + 1) as u8, 3);
        let jitter = samples(shape.seed, (key + 1) as u8, 4 + side as u8);
        let u = (index as f32 + 0.04 + 0.64 * r[0] + 0.28 * jitter[0]) / count as f32;
        let (ids, factors) = lid.at(0.107 + 0.851 * u);
        let [a, b] = ids.map(|id| positions[id]);
        let root = a.lerp(b, factors[1]);
        let outward = (root - lid.center).normalize_or(Vec3::Z);
        let tangent = (b - a).normalize_or(Vec3::X * sign);
        let forward = (Vec3::Z + 0.89 * Vec3::X * outward.x).normalize();
        let peak = 0.36 + 0.64 * (std::f32::consts::PI * u.powf(1.31)).sin();
        let reach = if lid.upper { 0.498 } else { 0.231 };
        let length = lid.radius
            * reach
            * shape.length
            * peak
            * (0.78 + 0.34 * r[1] + 0.16 * (jitter[1] - 0.5));
        let lean = 0.27 * u - 0.085 + 0.32 * (r[2] - 0.5) + 0.16 * (jitter[2] - 0.5);
        let curl = 0.33 + 0.226 * r[3] + 0.14 * (jitter[3] - 0.5);
        let width = if fine { 0.0075 } else { 0.019 + 0.010 * r[4] };
        // Upper lashes emerge almost horizontally under the fold. A
        // forward arc keeps the tips clear when the lid rolls down.
        let (projection, lift, curl) = if lid.upper {
            (1.21, -0.082, curl + 0.085)
        } else {
            (1.08, 0.27, curl)
        };
        let lash = Lash {
            root: root
                + lid.radius
                    * (outward * (0.010 * r[5] - 0.008) + Vec3::Y * (0.014 * jitter[4] - 0.007)),
            reach: length * (forward * projection + Vec3::Y * up * lift + tangent * lean),
            bend: length * (Vec3::Y * up * curl - forward * 0.29 + tangent * (0.21 * r[6] - 0.11)),
            across: lid.radius * width * (tangent + Vec3::Y * (0.67 * jitter[5] - 0.33)),
        };
        let anchor = weights
            .map(|w| interpolate_weights(w, ids, factors, skin.len()))
            .transpose()?;
        let offset = surface.positions.len() as u32;
        for v in patch.vertices() {
            surface.positions.push(lash.point(v.t, v.across));
            surface.uvs.push(v.atlas);
            if let Some(influences) = &anchor {
                skin.push(influences.clone());
            }
        }
        surface
            .indices
            .extend(patch.triangles().flatten().map(|i| offset + i));
    }
    if sign * up < 0. {
        flip(&mut surface.indices, start);
    }
    surface.smooth(first);
    Ok(())
}

pub(super) fn build(
    model: &BaseModel,
    positions: &[Vec3],
    face: &Face,
    weights: Option<&[Vec<Influence>]>,
) -> HumanResult<GeneratedPart> {
    let mut surface = Surface::default();
    let mut skin = Vec::new();
    let rest = &model.logical_positions;
    let shape = LashShape::from_face(face);
    for (side, (name, _)) in SIDES.into_iter().enumerate() {
        let helper = group(model, name)?;
        let eye = mean(rest, helper);
        let (center, radius) = globe(positions, helper);
        let mut strips = Vec::new();
        for strip in LASHES[side] {
            let rows = lash_grid(model, strip, eye)?;
            strips.push((mean(rest, &rows[0]).y, rows));
        }
        strips.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (index, (_, rows)) in strips.iter().enumerate() {
            let upper = index == 0;
            let first = surface.positions.len();
            let columns = rows[0].len();
            let root = usize::from(rows.len() > 2);
            for (row_index, row) in rows.iter().enumerate() {
                let t = row_index.saturating_sub(root) as f32 / (rows.len() - 1 - root) as f32;
                let v = if row_index < root {
                    if upper { UPPER_SHADE } else { LOWER_SHADE }
                } else if upper {
                    LASH_TOP - t * 70.0 / 512.
                } else {
                    LASH_BOTTOM + t * 70.0 / 512.
                };
                for (column, &id) in row.iter().enumerate() {
                    let u = 1. - column as f32 / (columns - 1) as f32;
                    surface.push(positions[id as usize], Vec2::new(u, v), id);
                    if let Some(w) = weights {
                        skin.push(
                            w.get(id as usize)
                                .ok_or_else(|| super::error("a lash root has no weights"))?
                                .clone(),
                        );
                    }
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
        for (index, (_, rows)) in strips.iter().enumerate() {
            let upper = index == 0;
            let roots = &rows[usize::from(rows.len() > 2)];
            let mut arc = vec![0.];
            for pair in roots.windows(2) {
                let distance = positions[pair[0] as usize].distance(positions[pair[1] as usize]);
                arc.push(arc[arc.len() - 1] + distance);
            }
            let lid = Lid {
                roots,
                arc,
                center,
                radius,
                upper,
            };
            hairs(
                &mut surface,
                &mut skin,
                positions,
                weights,
                &lid,
                shape,
                side,
            )?;
        }
    }
    Ok(surface.finish(FaceKind::Lashes, skin))
}

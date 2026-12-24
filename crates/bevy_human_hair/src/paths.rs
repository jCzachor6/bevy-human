//! The paths of the guides on a fitted head, in meters.
//!
//! The programs draw every guide on one standard head. [`Carry`] moves the drawing to the
//! fitted head, and the body then pushes out what lies inside it. A loose guide is pushed
//! on its own. The guides of a bundle meet at their tie. From there on they are pushed as
//! one piece, so a tail or a braid keeps its section on every body.
use crate::{
    Guide, GuideLayout, Knot,
    build::HairBundle,
    chart::{Carry, HEAD, Root, frame},
    contact::Contact,
    error,
    layout::{FIRST_AXIS, Tie, tile},
    strips::smooth,
};
use human_core::{ErrorCode, HumanResult, Vec3, rig::Influence};
use std::collections::{BTreeMap, BTreeSet};

/// The clearance of a root and of the hair past it above the scalp, in head widths.
const ROOT_GAP: f32 = 0.0025;
const GAP: f32 = 0.003;

/// How firmly a strip turns to the side that it shows, for each point of its path: loose
/// hair follows the head with little force, hair on its way to a tie lies flat on it, and a
/// bundle and a coil hold their strips.
const LOOSE: f32 = 0.18;
const DRAWN: f32 = 0.45;
const HELD: f32 = 0.75;

/// How fast a bundle moves away from the back along its length, in meters per meter.
const LEAD: f32 = 1.1;
/// The length of loose hair that stays on the neck, in meters, and how far longer hair can move
/// away from the body for each meter past it.
const SHORT: f32 = 0.02;
const COLLAR: f32 = 0.45;

/// The path of a guide.
pub(super) struct Path {
    pub points: Vec<Vec3>,
    /// The direction that the strip shows to the outside at each point, and how firmly it
    /// keeps to it, from 0 to 1.
    pub facing: Vec<(Vec3, f32)>,
    /// How far each point follows the axis of its bundle: 0 at the root, 1 from the tie on.
    pub tied: Vec<f32>,
    /// The bone influences of the skin below each point, for hair on a face that moves. Empty
    /// for hair that follows its root.
    pub skins: Vec<Vec<Influence>>,
}

impl Path {
    /// The influences of the skin at a place between two points. `None` for hair that follows
    /// its root.
    pub fn skin(&self, at: f32) -> Option<Vec<Influence>> {
        let last = self.skins.len().checked_sub(1)?;
        let (k, t) = ((at as usize).min(last), at.fract());
        let next = (k + 1).min(last);
        Some(blend(
            [(&self.skins[k][..], 1.0 - t), (&self.skins[next][..], t)].into_iter(),
        ))
    }
}

/// The guides of a layout on a head, and the bundles that gather some of them.
pub(super) fn paths(
    layout: &GuideLayout,
    roots: &[Root],
    carry: &Carry,
    skin: &Contact,
) -> HumanResult<(Vec<Path>, Vec<HairBundle>)> {
    let guides = layout.guides();
    let mut members = BTreeMap::<u32, Vec<usize>>::new();
    let mut paths = Vec::with_capacity(guides.len());
    for (index, (guide, root)) in guides.iter().zip(roots).enumerate() {
        let mut points = carried(guide, layout.knots(guide), root, carry, skin);
        let tied = match guide.tie {
            None => {
                let side = skin.side(points[points.len() - 1]);
                // Only hair that is long enough lies over a collar.
                let drape = |p: Vec3| {
                    let free = COLLAR * (p.distance(root.point) - SHORT).max(0.0);
                    let push = side.map_or(Vec3::ZERO, |side| skin.drape(p, side) - p);
                    p + push.clamp_length_max(free)
                };
                settle(&mut points, skin, root.point, drape);
                // A coil turns as tightly as it is drawn.
                if guide.tile != tile::COIL {
                    let out = |p| side.map_or(p, |side| skin.outside(p, side));
                    round(&mut points, |p| skin.over(out(p), GAP, root.point));
                }
                vec![0.0; points.len()]
            }
            Some(Tie { bundle, knot }) => {
                members.entry(bundle).or_default().push(index);
                let knot = knot as usize;
                settle(&mut points[..knot], skin, root.point, |p| p);
                let mut way = vec![0.0f32];
                for pair in points[..=knot].windows(2) {
                    way.push(way[way.len() - 1] + pair[0].distance(pair[1]));
                }
                let whole = way[knot].max(1e-6);
                (0..points.len())
                    .map(|k| smooth(0.0, 1.0, way.get(k).map_or(1.0, |s| s / whole)))
                    .collect()
            }
        };
        if !points.iter().all(|p| p.is_finite()) {
            return Err(error(
                ErrorCode::HumanGeometry,
                format!("guide {} has non-finite fitted knots", guide.id),
            ));
        }
        paths.push(Path {
            facing: outside(&points, skin),
            tied,
            points,
            skins: Vec::new(),
        });
    }
    let bundles = members
        .into_iter()
        .map(|(id, members)| gather(guides, roots, skin, id, &members, &mut paths))
        .collect();
    Ok((paths, bundles))
}

/// The drawn path of a guide on the fitted head, without contact.
fn carried(guide: &Guide, knots: &[Knot], root: &Root, carry: &Carry, skin: &Contact) -> Vec<Vec3> {
    let (outward, across) = frame(guide.root);
    let start = outward * HEAD;
    // The field is smooth, so it misses the exact place of a root by a little.
    let miss = skin.over(root.point, ROOT_GAP, root.point) - carry.place(start);
    knots
        .iter()
        .map(|knot| {
            let way = across * knot.offset[0]
                + across.cross(outward) * knot.offset[1]
                + outward * knot.lift;
            carry.place(start + way) + miss * (1.0 - smooth(0.0, 0.3, way.length()))
        })
        .collect()
}

/// Push a path out of the body. The knots beside a correction take a part of it: hair bends
/// over an obstacle and has no kink there.
fn settle(points: &mut [Vec3], skin: &Contact, root: Vec3, drape: impl Fn(Vec3) -> Vec3) {
    let mut moves = points
        .iter()
        .map(|&p| skin.over(drape(p), GAP, root) - p)
        .collect::<Vec<_>>();
    moves[0] = Vec3::ZERO;
    for _ in 0..2 {
        let from = moves.clone();
        for k in 1..moves.len() {
            let next = from.get(k + 1).unwrap_or(&from[k]);
            moves[k] = from[k] * 0.5 + (from[k - 1] + *next) * 0.25;
        }
    }
    for (p, way) in points.iter_mut().zip(&moves).skip(1) {
        *p = skin.over(*p + *way, GAP, root);
    }
}

/// Hair bends in an arc. Where a path has a corner, or the body pressed its knots together,
/// spread the corner over the knots beside it. The first segment keeps the direction in which
/// the hair grows.
fn round(points: &mut [Vec3], push: impl Fn(Vec3) -> Vec3) {
    for _ in 0..12 {
        let from = points.to_vec();
        let turn = |k: usize| {
            if k == 0 || k + 1 >= from.len() {
                return 0.0;
            }
            let (a, b) = (from[k] - from[k - 1], from[k + 1] - from[k]);
            1.0 - a.normalize_or_zero().dot(b.normalize_or_zero())
        };
        for k in 2..points.len().saturating_sub(1) {
            let most = turn(k - 1).max(turn(k)).max(turn(k + 1));
            let share = 0.5 * smooth(0.25, 0.8, most);
            if share > 0.0 {
                let middle = (from[k - 1] + from[k + 1]) * 0.5;
                points[k] = push(from[k].lerp(middle, share));
            }
        }
    }
}

/// A strip of loose hair shows the side away from the head. Where it winds as tightly as a
/// coil, it shows the side away from the axis of the coil.
fn outside(points: &[Vec3], skin: &Contact) -> Vec<(Vec3, f32)> {
    (0..points.len())
        .map(|i| {
            let radial = (points[i] - skin.center).normalize_or(Vec3::Y);
            if i == 0 || i + 1 == points.len() {
                return (radial, LOOSE);
            }
            let (a, b) = (points[i] - points[i - 1], points[i + 1] - points[i]);
            // The curvature points to the axis. Its unit is one per head width.
            let bend = (b.normalize_or_zero() - a.normalize_or_zero())
                * (2.0 * skin.width / (a.length() + b.length()).max(1e-6));
            let coil = smooth(6.0, 14.0, bend.length());
            let away = -bend.normalize_or_zero();
            (radial.lerp(away, coil), LOOSE + (HELD - LOOSE) * coil)
        })
        .collect()
}

/// Lay the hair past a tie clear of the body, turn its strips outward, and return the axis
/// that it follows.
fn gather(
    guides: &[Guide],
    roots: &[Root],
    skin: &Contact,
    id: u32,
    members: &[usize],
    paths: &mut [Path],
) -> HairBundle {
    let tie = guides[members[0]].tie.map_or(0, |tie| tie.knot as usize);
    // The longest guides describe the axis. Shorter ones end beside it.
    let longest = |of: &[usize], paths: &[Path]| {
        let most = of.iter().map(|&m| paths[m].points.len()).max();
        let mut of = of.to_vec();
        of.retain(|&m| Some(paths[m].points.len()) == most);
        (of, most.unwrap_or(0))
    };
    let middles = |of: &[usize], paths: &[Path]| {
        let (long, most) = longest(of, paths);
        (tie..most)
            .map(|k| long.iter().map(|&m| paths[m].points[k]).sum::<Vec3>() / long.len() as f32)
            .collect::<Vec<_>>()
    };
    let mut axis = middles(members, paths);
    let radii = (0..axis.len())
        .map(|k| {
            let all = members.iter().filter_map(|&m| paths[m].points.get(tie + k));
            all.map(|p| p.distance(axis[k])).fold(0.0, f32::max)
        })
        .collect::<Vec<_>>();
    // The whole bundle clears the back of the head, the neck and the shoulders at once. A
    // correction of each guide would press its section flat.
    let mut arcs = vec![0.0f32];
    for pair in axis.windows(2) {
        arcs.push(arcs[arcs.len() - 1] + pair[0].distance(pair[1]));
    }
    let needs = axis
        .iter()
        .zip(&radii)
        .map(|(&p, &radius)| skin.behind(p, radius))
        .collect::<Vec<_>>();
    let back = arcs
        .iter()
        .map(|&at| {
            let lead = |(need, arc): (&f32, &f32)| need - LEAD * (arc - at).abs();
            let most = needs.iter().zip(&arcs).map(lead).fold(0.0, f32::max);
            Vec3::NEG_Z * (most * smooth(0.0, 0.3 * skin.width, at))
        })
        .collect::<Vec<_>>();
    for (p, back) in axis.iter_mut().zip(&back) {
        *p += *back;
    }
    for &m in members {
        for (p, back) in paths[m].points[tie..].iter_mut().zip(&back) {
            *p += *back;
        }
    }
    // Each strip shows the side away from the middle of its lock and of the bundle.
    let locks = members
        .iter()
        .map(|&m| guides[m].lock)
        .collect::<BTreeSet<_>>();
    for lock in locks {
        let mut of = members.to_vec();
        of.retain(|&m| guides[m].lock == lock);
        let middles = middles(&of, paths);
        for m in of {
            let path = &mut paths[m];
            for (k, (&p, facing)) in path.points.iter().zip(&mut path.facing).enumerate() {
                let at = k.saturating_sub(tie);
                let own = (p - middles[at]).normalize_or_zero();
                let all = (p - axis[at]).normalize_or_zero();
                let held = smooth(tie as f32 - 3.0, tie as f32 + 1.0, k as f32);
                let radial = (p - skin.center).normalize_or(Vec3::Y);
                *facing = (
                    radial.lerp(own * 0.75 + all * 0.25, held),
                    DRAWN + (HELD - DRAWN) * held,
                );
            }
        }
    }
    let (long, _) = longest(members, paths);
    HairBundle {
        id: FIRST_AXIS + id,
        tie: tie as u32,
        weights: blend(long.iter().map(|&m| (roots[m].weights.as_slice(), 1.0))),
        knots: axis,
        radii,
    }
}

/// The weighted mean of several lists of influences, with a sum of 1.
pub(super) fn blend<'a>(lists: impl Iterator<Item = (&'a [Influence], f32)>) -> Vec<Influence> {
    let mut bones = BTreeMap::new();
    let mut sum = 0.0;
    for (list, share) in lists.filter(|(_, share)| *share > 0.0) {
        for influence in list {
            *bones.entry(influence.bone).or_insert(0.0) += influence.weight * share;
            sum += influence.weight * share;
        }
    }
    bones
        .into_iter()
        .map(|(bone, weight)| Influence {
            bone,
            weight: weight / sum,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ScalpLandmarks, contact::Side};
    use human_core::geometry::RenderGeometry;

    #[test]
    fn a_wave_behind_the_shoulders_stays_where_it_was_draped() {
        // A flat back below a head.
        let corners = [(-0.3, 1.0), (0.3, 1.0), (-0.3, 1.55), (0.3, 1.55)];
        let back = RenderGeometry {
            positions: corners.map(|(x, y)| Vec3::new(x, y, -0.08)).to_vec(),
            indices: vec![0, 2, 1, 1, 2, 3],
            ..Default::default()
        };
        let head = ScalpLandmarks {
            front: Vec3::new(0.0, 1.7, 0.09),
            temples: [Vec3::new(-0.06, 1.68, 0.06), Vec3::new(0.06, 1.68, 0.06)],
            ears: [Vec3::new(-0.075, 1.62, 0.0), Vec3::new(0.075, 1.62, 0.0)],
            crown: Vec3::new(0.0, 1.76, -0.02),
            nape: Vec3::new(0.0, 1.56, -0.08),
        };
        let skin = Contact::new(head, &back).unwrap();
        // A lock that swings from side to side, with a corner at each knot.
        let lock = (0..20).map(|k| {
            let side = if k % 2 == 0 { 0.012 } else { -0.012 };
            Vec3::new(side, 1.5 - 0.012 * k as f32, -0.1)
        });
        let mut points = lock.map(|p| skin.drape(p, Side::Back)).collect::<Vec<_>>();
        let farthest = |points: &[Vec3]| points.iter().map(|p| -p.z).fold(0.0, f32::max);
        let draped = farthest(&points);
        assert!(draped > 0.1, "{draped}");
        round(&mut points, |p| skin.outside(p, Side::Back));
        assert!(farthest(&points) < draped + 1e-4, "{}", farthest(&points));
    }
}

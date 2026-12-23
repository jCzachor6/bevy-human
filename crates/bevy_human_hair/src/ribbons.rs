//! Reconstruct a lock once. Derive the coverage, split ends and edge fibers
//! from the same arc distances and parallel-transported frames.
use crate::{
    FiberAtlas, Guide, HairLayer, Knot,
    build::{HairBundle, HairStrip, Sheet},
    chart::Root,
    contact::Contact,
    error,
    layout::tile,
    paths::{Path, blend},
    strips::{START, smooth},
};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3};
use std::f32::consts::{GOLDEN_RATIO, TAU};

/// The layers by their numbers in a layout.
const LAYERS: [HairLayer; 4] = [
    HairLayer::Roots,
    HairLayer::Strips,
    HairLayer::Wisps,
    HairLayer::Strands,
];

/// The tilt and the height of the strips of a lock between its root and its tie, as a share of
/// those of loose hair.
const TIGHT: f32 = 0.3;
/// Half of the thickness of a lock over half of its width.
const THICK: f32 = 0.5;

/// Half of the width of a single hair, in meters.
const STRAND: f32 = 0.00012;
/// The distance between the points that a curve is first drawn with, in head widths.
const FINE: f32 = 0.055;
/// How far a curve may leave its rows, and the longest piece without a row, in head widths. A
/// longer one would stay straight where the hair around it bends.
const SLACK: f32 = 0.0022;
const LONGEST: f32 = 0.22;
/// The distances from the root at which every curve has a row, in meters. The hair gets its
/// full density there, and the light changes fast.
const ROOT_ROWS: [f32; 2] = [0.007, 0.02];
/// The longest piece of a ribbon that skips a row, in head widths.
const PIECE: f32 = 0.36;
/// The widths that a row tries where its ribbon turns over, as shares of the full one.
const NARROW: [f32; 4] = [1.0, 0.6, 0.3, 0.12];

#[derive(Clone, Copy)]
struct Sample {
    p: Vec3,
    width: f32,
    arc: f32,
    /// The direction that the strip shows, how firmly it keeps to it, and how far it
    /// follows its bundle.
    facing: Vec3,
    hold: f32,
    tied: f32,
}

/// The smooth curve through the knots, with rows only where the hair bends or changes its
/// width. `apart` lets the rows lie farther apart.
fn sample(path: &Path, knots: &[Knot], head: f32, apart: f32) -> Vec<Sample> {
    let fine = trace(path, knots, head);
    let Some(last) = fine.len().checked_sub(1) else {
        return fine;
    };
    let mut keep = vec![false; fine.len()];
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    for arc in ROOT_ROWS {
        // Short hair needs no row of its own there.
        let k = fine.partition_point(|s| s.arc < arc);
        if k < last && fine[last].arc > 3.0 * arc && !keep[k] {
            keep[k] = true;
            let (from, to) = open.pop().expect("the last piece");
            open.extend([(from, k), (k, to)]);
        }
    }
    while let Some((a, b)) = open.pop() {
        let (from, to) = (fine[a], fine[b]);
        let whole = (to.arc - from.arc).max(1e-6);
        let mut worst = (SLACK * head * apart, 0);
        for (k, s) in fine.iter().enumerate().take(b).skip(a + 1) {
            let t = (s.arc - from.arc) / whole;
            let off = s.p.distance(from.p.lerp(to.p, t));
            let wide = (s.width - (from.width + (to.width - from.width) * t)).abs();
            let far = off.max(0.35 * wide);
            if far > worst.0 {
                worst = (far, k);
            }
        }
        if worst.1 == 0 && whole > LONGEST * head * apart && b > a + 1 {
            let middle = (from.arc + to.arc) * 0.5;
            let k = fine.partition_point(|s| s.arc < middle);
            worst.1 = k.clamp(a + 1, b - 1);
        }
        if worst.1 > 0 {
            keep[worst.1] = true;
            open.extend([(a, worst.1), (worst.1, b)]);
        }
    }
    let kept = fine.into_iter().zip(keep);
    kept.filter_map(|(s, keep)| keep.then_some(s)).collect()
}

fn trace(path: &Path, knots: &[Knot], head: f32) -> Vec<Sample> {
    let points = &path.points;
    let mut samples = vec![Sample {
        p: points[0],
        width: knots[0].half_width * head,
        arc: 0.,
        facing: path.facing[0].0,
        hold: path.facing[0].1,
        tied: path.tied[0],
    }];
    for (i, pair) in points.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        let len = a.distance(b);
        if len < 1e-6 {
            continue;
        }
        let prev = points[i.saturating_sub(1)];
        let next = points[(i + 2).min(points.len() - 1)];
        let left = (b - prev).normalize_or_zero();
        let right = (next - a).normalize_or_zero();
        let turn = 1.0 - left.dot(right).clamp(-1., 1.);
        let count = len / (head * FINE) + turn * 4.;
        let count = (count.ceil() as usize).clamp(1, 5);
        for j in 1..=count {
            let t = j as f32 / count as f32;
            let mix = |a: f32, b: f32| a * (1. - t) + b * t;
            // Cubic Hermite with chord-scaled tangents avoids overshoot at
            // the junction between the dome and the longer hanging segments.
            let p = a.lerp(b, t * t * (3. - 2. * t))
                + (left * (1. - t) - right * t) * (len * t * (1. - t));
            let prior = samples.last().unwrap();
            let step = prior.p.distance(p);
            if step > 1e-7 {
                let [(from, hold), (to, held)] = [path.facing[i], path.facing[i + 1]];
                samples.push(Sample {
                    p,
                    width: mix(knots[i].half_width, knots[i + 1].half_width) * head,
                    arc: prior.arc + step,
                    facing: from.lerp(to, t),
                    hold: mix(hold, held),
                    tied: mix(path.tied[i], path.tied[i + 1]),
                });
            }
        }
    }
    samples
}

struct Frame {
    sample: Sample,
    tangent: Vec3,
    side: Vec3,
    normal: Vec3,
}

fn transport(samples: &[Sample], root: &Root) -> Vec<Frame> {
    let mut frames = Vec::with_capacity(samples.len());
    let mut prev = Vec3::ZERO;
    let mut side = Vec3::ZERO;
    for (i, &sample) in samples.iter().enumerate() {
        let before = samples[i.saturating_sub(1)].p;
        let after = samples[(i + 1).min(samples.len() - 1)].p;
        let tangent = (after - before).normalize_or(prev);
        if i == 0 {
            side = tangent
                .cross(root.normal)
                .normalize_or(tangent.any_orthonormal_vector());
        } else {
            // Reflect in the tangent bisector. At an antiparallel turn keep
            // the previous side projected onto the new cross section.
            let sum = prev + tangent;
            let old = side;
            if sum.length_squared() > 1e-6 {
                side -= sum * (2. * side.dot(sum) / sum.length_squared());
            }
            side = side
                .reject_from_normalized(tangent)
                .normalize_or(tangent.any_orthonormal_vector());
            if side.dot(old) < 0. {
                side = -side;
            }
            let aim = tangent.cross(sample.facing).normalize_or(side);
            // Bound hair shows one side for good. Loose hair can show either one.
            let turned = sample.hold < 0.5 && aim.dot(side) < 0.;
            let facing = if turned { -aim } else { aim };
            side = side.lerp(facing, sample.hold).normalize_or(side);
        }
        let normal = side.cross(tangent);
        frames.push(Frame {
            sample,
            tangent,
            side,
            normal,
        });
        prev = tangent;
    }
    frames
}

pub(super) fn forward((a, na): (Vec3, Vec3), (b, nb): (Vec3, Vec3), (c, nc): (Vec3, Vec3)) -> bool {
    (b - a).cross(c - a).dot(na + nb + nc) > 1e-14
}

/// A strip of a lock, in the frame of its guide.
#[derive(Clone, Copy)]
struct Strip {
    layer: HairLayer,
    tile: u32,
    /// The distance from the middle of the guide in its half widths, to the side and out.
    beside: f32,
    out: f32,
    /// How far the strip leans to the side, in radians.
    lean: f32,
    /// How far the strip leaves its place along its length, in half widths of the guide.
    sway: f32,
    /// Its width over that of the guide, and its length.
    scale: f32,
    length: f32,
    /// Strips with other values sway at other places.
    turn: f32,
}

/// Draw the ribbons of a guide and give the points of its curve. `apart` scales the distance
/// between the rows.
pub(super) fn emit(
    sheets: &mut [Sheet; 4],
    guide: &Guide,
    (path, knots, apart): (&Path, &[Knot], f32),
    (root, bundle): (&Root, Option<&HairBundle>),
    skin: &Contact,
    atlas: &FiberAtlas,
) -> HumanResult<Vec<(Vec3, f32)>> {
    let main = guide.tile;
    let samples = sample(path, knots, skin.width, apart);
    if samples.len() < 2 {
        return Err(error(
            ErrorCode::HumanGeometry,
            format!("guide {} has zero length", guide.id),
        ));
    }
    let frames = transport(&samples, root);
    let phase = (guide.lock as f32 * 2.399963).rem_euclid(TAU);
    let own = (guide.id as f32 * GOLDEN_RATIO).rem_euclid(1.0);
    let sign = if guide.id.is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    let layer = LAYERS[guide.layer as usize];
    let mut strip = |s: Strip| {
        let sheet = &mut sheets[s.layer as usize];
        let surface = &mut sheet.geometry;
        let [x, y, w, h] = atlas.tiles()[s.tile as usize];
        let (cols, rows) = atlas.size();
        let total = frames.last().unwrap().sample.arc;
        let base = surface.positions.len();
        let mut last = 0.0;
        for (point, frame) in frames.iter().enumerate() {
            let Sample {
                p,
                width,
                arc,
                tied,
                ..
            } = frame.sample;
            let f = arc / total;
            let u = (f / s.length).min(1.0);
            // The strips of a lock begin together at the root, and come together to a point.
            let open = (u * 7.).min(1.);
            // Hair that is pulled to a tie lies flat on the head and covers it. Strips that
            // stand off it would show their edges as teeth on the outline.
            let free = if bundle.is_some() {
                TIGHT + (1. - TIGHT) * tied
            } else {
                1.
            };
            // The strips of the bed stay side by side.
            let gather = if s.layer == HairLayer::Roots {
                1.
            } else {
                1. - 0.45 * free * smooth(0.05, 0.7, u)
            };
            let turn = phase + s.turn;
            let angle = (s.lean + 0.14 * (turn + u * 5.).sin()) * open * free;
            let side = frame.side * angle.cos() + frame.normal * angle.sin();
            let normal = side.cross(frame.tangent);
            let sway = 0.6 * (turn * 1.3 + u * 4.2).sin() + 0.4 * (turn * 2.9 + u * 8.7).sin();
            let across = s.beside * gather + s.sway * sway * open;
            let center = p
                + frame.side * (across * width)
                + frame.normal * (s.out * THICK * width * open * free);
            // The fibers of the tiles end in points of their own.
            let taper = 1. - 0.5 * smooth(0.7, 1., u);
            let half = if s.tile == tile::STRAND {
                STRAND * taper
            } else {
                (width * s.scale * taper).max(0.000012)
            };
            // The hair past a tie moves as one piece, whatever its roots do.
            let bundle = bundle.map_or(&root.weights, |b| &b.weights);
            let weights = blend([(&root.weights[..], 1. - tied), (bundle, tied)].into_iter());
            let row = |share: f32| {
                [-1., 1.].map(|edge| {
                    let pos = skin.scalp(center + side * (edge * half * share), 0.0025);
                    let n = (normal + side * (0.14 * edge)).normalize_or(normal);
                    (pos, n)
                })
            };
            let j = surface.positions.len();
            let mut ends = row(1.0);
            if j > base {
                let a = (surface.positions[j - 2], surface.normals[j - 2]);
                let b = (surface.positions[j - 1], surface.normals[j - 1]);
                let faces = |[a, b]: [(Vec3, Vec3); 2], [c, d]: [(Vec3, Vec3); 2]| {
                    if forward(a, b, c) && forward(c, b, d) {
                        Some([0, 1, 2, 2, 1, 3])
                    } else if forward(a, b, d) && forward(a, d, c) {
                        Some([0, 1, 3, 0, 3, 2])
                    } else {
                        None
                    }
                };
                // A tight bend or a contact correction can fold the inside edge. A lock
                // that turns over is narrow there.
                let turned = NARROW.into_iter().map(row);
                let mut turned = turned.filter_map(|ends| Some((ends, faces([a, b], ends)?)));
                // A lock that turns back over a tie shows its other side from there on: the
                // last row stands twice, with the direction of each side.
                let crossed = (b.0 - a.0).dot(ends[1].0 - ends[0].0) < 0.;
                let [left, right] = if crossed { [b.0, a.0] } else { [a.0, b.0] };
                let back = [(left, ends[0].1), (right, ends[1].1)];
                if let Some((place, faces)) = turned.next() {
                    ends = place;
                    let start = (j - 2) as u32;
                    surface.indices.extend(faces.map(|i| start + i));
                } else if let Some(faces) = faces(back, ends) {
                    sheet.rows.extend(sheet.rows.last().copied());
                    for (k, (pos, n)) in [j - 2, j - 1].into_iter().zip(back) {
                        surface.positions.push(pos);
                        surface.normals.push(n);
                        surface.uvs.push(surface.uvs[k]);
                        if let Some(old) = (!weights.is_empty())
                            .then(|| sheet.weights[sheet.weights.len() - 2].clone())
                        {
                            sheet.weights.push(old);
                        }
                    }
                    surface.indices.extend(faces.map(|i| j as u32 + i));
                } else if arc - last > PIECE * apart * skin.width {
                    // Bridge over the row, or begin the ribbon anew where the bridge would
                    // be long.
                    ends = row(0.12);
                } else {
                    continue;
                }
            }
            last = arc;
            sheet.rows.push(point as u16);
            for (edge, (pos, n)) in [-1., 1.].into_iter().zip(ends) {
                surface.positions.push(pos);
                surface.normals.push(n);
                let px = x as f32 + 0.5 + (edge + 1.) * 0.5 * (w - 1) as f32;
                // Keep the first sample in the covered part of each tile.
                // A blank texel stretched over a long lock opens a gap at the part.
                let py = y as f32 + 0.5 + (START + (1. - START) * u) * (h - 1) as f32;
                surface
                    .uvs
                    .push(Vec2::new(px / cols as f32, py / rows as f32));
                if !weights.is_empty() {
                    sheet.weights.push(weights.clone());
                }
            }
            if u >= 1.0 {
                break;
            }
        }
        sheet.strips.push(HairStrip {
            layer: s.layer,
            guide: guide.id,
            lock: guide.lock,
            rows: ((surface.positions.len() - base) / 2) as u32,
        });
    };
    let whole = Strip {
        layer,
        tile: main,
        beside: 0.,
        out: 0.,
        lean: 0.,
        sway: 0.08,
        scale: 1.,
        length: 1.,
        turn: 0.,
    };
    // An atlas of a host can have fewer tiles.
    let count = atlas.tiles().len() as u32;
    let known = |tile: u32| if tile < count { tile } else { main };
    // A hair or a few of them on top of a lock.
    let hair = |k: f32| Strip {
        layer: HairLayer::Strands,
        tile: tile::STRAND,
        beside: (own * 5. + k * 0.618).rem_euclid(1.) * 1.8 - 0.9,
        out: 1.4,
        sway: 0.34,
        length: 0.62 + 0.36 * (own * 7. + k * 0.37).rem_euclid(1.),
        turn: k * 2.1 + own * TAU,
        ..whole
    };
    match layer {
        // The bed on the scalp ends in many small points instead of a few broad ones.
        HairLayer::Roots => {
            for place in [-1f32, 0., 1.] {
                strip(Strip {
                    beside: 0.6 * place,
                    out: 0.1 * place,
                    sway: 0.05,
                    scale: 0.46,
                    length: 0.88 + 0.12 * (phase * 3. + place * 2.1).cos(),
                    turn: place * 2.,
                    ..whole
                });
            }
        }
        // A lock is round: a broad strip below, two narrow ones that lean to its sides, and a
        // few hairs on top.
        HairLayer::Strips => {
            let split = if main == tile::DENSE {
                known(tile::SPLIT)
            } else {
                main
            };
            strip(Strip { out: -0.4, ..whole });
            // On its way to a tie a lock lies flat and covers more of the head.
            let wide = if bundle.is_some() { 0.8 } else { 0.46 };
            for (place, tile) in [(-sign, split), (sign, main)] {
                strip(Strip {
                    layer: if tile == split && split != main {
                        HairLayer::Wisps
                    } else {
                        layer
                    },
                    tile,
                    beside: wide * place,
                    out: 0.35,
                    lean: 0.34 * place,
                    sway: 0.15,
                    scale: 0.6,
                    length: 0.93 + 0.06 * (phase + place).cos(),
                    turn: place * 1.9 + own * 2.,
                });
            }
            if count > tile::SPARSE && main != tile::COIL {
                strip(Strip {
                    layer: HairLayer::Wisps,
                    tile: tile::SPARSE,
                    beside: 0.2 * (own * 2. - 1.),
                    out: 1.05,
                    sway: 0.3,
                    scale: 0.62,
                    length: 0.97,
                    turn: own * TAU,
                    ..whole
                });
            }
            // Fewer single hairs than locks: each costs as much as a strip.
            if count > tile::STRAND && guide.id.is_multiple_of(3) {
                strip(hair(0.));
            }
        }
        HairLayer::Wisps => {
            strip(whole);
            if count > tile::STRAND && main == tile::DENSE && guide.id.is_multiple_of(3) {
                strip(hair(1.));
            }
        }
        // Separate hairs beside each other: two cards of them that cross.
        HairLayer::Strands if main == tile::STRAND && count > tile::STRAYS => {
            for side in [-1., 1.] {
                strip(Strip {
                    tile: tile::STRAYS,
                    lean: 0.5 * side,
                    sway: 0.4,
                    length: 0.92 + 0.08 * side * sign,
                    turn: phase * 5. + side,
                    ..whole
                });
            }
        }
        HairLayer::Strands => strip(whole),
    }
    Ok(samples.iter().map(|s| (s.p, s.arc)).collect())
}

/// Wind a lock of hair around a bundle at one of its knots.
pub(super) fn wind(
    sheet: &mut Sheet,
    bundle: &HairBundle,
    knot: usize,
    head: f32,
    atlas: &FiberAtlas,
) {
    const TURNS: usize = 3;
    const STEPS: usize = 15;
    let bound = (tile::BOUND as usize).min(atlas.tiles().len() - 1);
    let [x, y, w, h] = atlas.tiles()[bound];
    let (cols, rows) = atlas.size();
    let axis = &bundle.knots;
    let last = axis.len() - 1;
    let along = (axis[(knot + 1).min(last)] - axis[knot.saturating_sub(1)]).normalize_or(Vec3::Y);
    let across = along.any_orthonormal_vector();
    let over = along.cross(across);
    let half = 0.021 * head;
    let radius = bundle.radii[knot] + 0.016 * head;
    let surface = &mut sheet.geometry;
    let base = surface.positions.len() as u32;
    let count = TURNS * STEPS;
    sheet.strips.push(HairStrip {
        layer: HairLayer::Strips,
        guide: bundle.id,
        lock: bundle.id,
        rows: count as u32 + 1,
    });
    for j in 0..=count {
        sheet.rows.push(knot as u16);
        let f = j as f32 / count as f32;
        let (sin, cos) = (f * TURNS as f32 * TAU).sin_cos();
        // The ends of the lock are tucked in.
        let inside = 1. - ((f.min(1. - f)) * 14.).min(1.);
        let out = across * cos + over * sin;
        let middle = axis[knot]
            + along * ((f - 0.5) * 2. * (TURNS as f32 - 0.7) * half * 0.62)
            + out * (radius * (1. - 0.45 * inside * inside));
        for edge in [-1f32, 1.] {
            let position = middle + along * (edge * half);
            surface.positions.push(position);
            surface
                .normals
                .push((out + along * (0.3 * edge)).normalize());
            let px = x as f32 + 0.5 + (edge + 1.) * 0.5 * (w - 1) as f32;
            // The strands of the tile thin out at both ends. The lock shows their middle.
            let py = y as f32 + 0.5 + (0.1 + 0.5 * f) * (h - 1) as f32;
            surface
                .uvs
                .push(Vec2::new(px / cols as f32, py / rows as f32));
            if !bundle.weights.is_empty() {
                sheet.weights.push(bundle.weights.clone());
            }
        }
        if j > 0 {
            let start = base + 2 * j as u32 - 2;
            surface
                .indices
                .extend([0, 2, 1, 1, 2, 3].map(|i| start + i));
        }
    }
}

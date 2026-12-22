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
};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3};
use std::f32::consts::TAU;

/// The layers by their numbers in a layout.
const LAYERS: [HairLayer; 4] = [
    HairLayer::Roots,
    HairLayer::Strips,
    HairLayer::Wisps,
    HairLayer::Strands,
];

/// The tilt and the height of the side strips of a lock between its root and its tie, as a
/// share of those of loose hair.
const TIGHT: f32 = 0.3;

/// The hairs that a guide of single strands gives, and half of their width in meters.
const SPRAY: usize = 6;
const STRAND: f32 = 0.00012;
/// The longest piece of a ribbon that skips a row, in head widths. A longer one would stay
/// straight where the hair around it bends.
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

fn sample(path: &Path, knots: &[Knot], head: f32, apart: f32) -> Vec<Sample> {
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
        let count = (len / (head * 0.174) + turn * 2.3) / apart;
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

#[derive(Clone, Copy)]
struct Strip {
    layer: HairLayer,
    tile: u32,
    /// The distance from the middle of the guide in its half widths.
    beside: f32,
    /// How far the strip leaves the guide along its length.
    shift: f32,
    scale: f32,
    lift: f32,
    length: f32,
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
            let spread = (u * 6.).min(1.) * (1. - 0.65 * u.powi(3));
            // Hair that is pulled to a tie lies flat on the head. Strips that stand off it
            // would show their edges as teeth on the outline.
            let free = if bundle.is_some() {
                TIGHT + (1. - TIGHT) * tied
            } else {
                1.
            };
            let angle = (0.24 * (phase + u * 5.).sin() + s.shift * 0.48) * spread * free;
            let side = frame.side * angle.cos() + frame.normal * angle.sin();
            let normal = side.cross(frame.tangent);
            let split = s.shift * (0.46 + (phase + u * 5.2).sin() * 0.43 + u * u * 1.35);
            let shift = (frame.side * (split * skin.width * 0.043)
                + frame.normal * (s.lift * skin.width * free))
                * spread;
            let center = p + shift + frame.side * (s.beside * width);
            let taper = (1. - ((u - 0.8) * 5.).clamp(0., 1.) * 0.89).max(0.08);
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
                let start = if s.tile == 0 { 0.016 } else { 0.008 };
                let py = y as f32 + 0.5 + (start + (1. - start) * u) * (h - 1) as f32;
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
        shift: 0.,
        scale: 1.,
        lift: 0.,
        length: 1.,
    };
    match layer {
        // The bed on the scalp ends in many small points instead of a few broad ones.
        HairLayer::Roots => {
            for part in 0..3 {
                let place = part as f32 - 1.;
                strip(Strip {
                    beside: 0.6 * place,
                    scale: 0.46,
                    lift: 0.0015 * place,
                    length: 0.88 + 0.12 * (phase * 3. + place * 2.1).cos(),
                    ..whole
                });
            }
        }
        HairLayer::Strips => {
            // An atlas of a host can have fewer tiles.
            let count = atlas.tiles().len() as u32;
            let split = if main == tile::DENSE && count > tile::SPLIT {
                tile::SPLIT
            } else {
                main
            };
            strip(whole);
            strip(Strip {
                shift: 0.68 * sign,
                scale: 0.65,
                lift: 0.012,
                length: 0.90 + 0.07 * phase.cos(),
                ..whole
            });
            strip(Strip {
                layer: HairLayer::Wisps,
                tile: split,
                shift: -0.74 * sign,
                scale: 0.46,
                lift: 0.018,
                length: 0.94,
                ..whole
            });
            if count > tile::STRAND && guide.id.is_multiple_of(2) {
                strip(Strip {
                    layer: HairLayer::Strands,
                    tile: tile::STRAND,
                    shift: sign * 1.1,
                    lift: 0.037,
                    length: 0.87,
                    ..whole
                });
            }
        }
        HairLayer::Wisps => strip(whole),
        // Separate hairs side by side over the width of the guide.
        HairLayer::Strands if main == tile::STRAND => {
            for hair in 0..SPRAY {
                let place = (hair as f32 + 0.5) / SPRAY as f32 * 2. - 1.;
                let turn = phase * 5. + hair as f32 * 2.399963;
                strip(Strip {
                    beside: place + 0.16 * turn.sin(),
                    shift: 0.5 * (turn * 1.7).sin(),
                    scale: 0.,
                    length: 0.72 + 0.28 * (turn * 2.3).cos(),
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

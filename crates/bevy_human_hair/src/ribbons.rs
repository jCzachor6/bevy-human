//! Reconstruct a lock once. Derive the coverage, split ends and edge fibers
//! from the same arc distances and parallel-transported frames.
use crate::{
    FiberAtlas, Guide, HairLayer, HairSurface, Knot, chart::Root, contact::Contact, error,
};
use human_core::{ErrorCode, HumanResult, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub(super) fn grow(
    guide: &Guide,
    knots: &[Knot],
    root: &Root,
    skin: &Contact,
) -> HumanResult<Vec<Vec3>> {
    let (sx, sz) = (guide.root[0] * TAU).sin_cos();
    let (down, up) = (guide.root[1] * PI).sin_cos();
    let outward = Vec3::new(sx * down, up, sz * down);
    let tangent = Vec3::new(sz, 0.0, -sx);
    let across = tangent
        .reject_from_normalized(root.normal)
        .normalize_or(root.normal.any_orthonormal_vector());
    let origin = skin.scalp(root.point, 0.0025);
    let mut points = knots
        .iter()
        .map(|k| {
            let local = |x: Vec3, n: Vec3| x * k.offset[0] + x.cross(n) * k.offset[1] + n * k.lift;
            // Follow the fitted normal at emergence. Let gravity set the down
            // direction at length, even on a broad forehead or a deep temple.
            let fitted = local(across, root.normal);
            let reference = local(tangent, outward);
            let t = ((reference.length() - 0.05) / 0.42).clamp(0., 1.);
            let delta = fitted.lerp(reference, t * t * (3. - 2. * t));
            let p = origin + delta * skin.width;
            skin.scalp(p, 0.003)
        })
        .collect::<Vec<_>>();
    // Make the decision once for a lock. A threshold on individual ribbon
    // corners can stretch a triangle from one side of the neck to the other.
    if points
        .last()
        .is_some_and(|p| p.z < skin.center.z && p.y < skin.center.y - 0.62 * skin.width)
    {
        for p in &mut points[1..] {
            *p = skin.drape(*p);
        }
    }
    // Relax the interior, preserving the root tangent and the authored tip.
    for _ in 0..2 {
        let mut previous = points[1];
        for i in 2..points.len() - 1 {
            let prev = points[i];
            points[i] = skin.scalp(prev.lerp(previous.midpoint(points[i + 1]), 0.34), 0.003);
            previous = prev;
        }
    }
    if !points.iter().all(|p| p.is_finite()) {
        return Err(error(
            ErrorCode::HumanGeometry,
            format!("guide {} has non-finite fitted knots", guide.id),
        ));
    }
    Ok(points)
}

#[derive(Clone, Copy)]
struct Sample {
    p: Vec3,
    width: f32,
    arc: f32,
}

fn sample(points: &[Vec3], knots: &[Knot], head: f32) -> Vec<Sample> {
    let mut samples = vec![Sample {
        p: points[0],
        width: knots[0].half_width * head,
        arc: 0.,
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
        let count = ((len / (head * 0.174) + turn * 2.3).ceil() as usize).clamp(1, 5);
        for j in 1..=count {
            let t = j as f32 / count as f32;
            // Cubic Hermite with chord-scaled tangents avoids overshoot at
            // the junction between the dome and the longer hanging segments.
            let p = a.lerp(b, t * t * (3. - 2. * t))
                + (left * (1. - t) - right * t) * (len * t * (1. - t));
            let w = knots[i].half_width * (1. - t) + knots[i + 1].half_width * t;
            let prior = samples.last().unwrap();
            let step = prior.p.distance(p);
            if step > 1e-7 {
                samples.push(Sample {
                    p,
                    width: w * head,
                    arc: prior.arc + step,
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

fn transport(samples: &[Sample], root: &Root, skin: &Contact) -> Vec<Frame> {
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
            let radial = sample.p - skin.center;
            let aim = tangent.cross(radial).normalize_or(side);
            let facing = if aim.dot(side) < 0. { -aim } else { aim };
            side = side.lerp(facing, 0.18).normalize_or(side);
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

fn forward((a, na): (Vec3, Vec3), (b, nb): (Vec3, Vec3), (c, nc): (Vec3, Vec3)) -> bool {
    (b - a).cross(c - a).dot(na + nb + nc) > 1e-14
}

struct Strip {
    layer: HairLayer,
    tile: usize,
    shift: f32,
    scale: f32,
    lift: f32,
    length: f32,
}

pub(super) fn emit(
    layers: &mut [HairSurface; 4],
    guide: &Guide,
    points: &[Vec3],
    widths: &[Knot],
    root: &Root,
    skin: &Contact,
    atlas: &FiberAtlas,
) -> HumanResult<()> {
    let tile = guide.tile as usize;
    let samples = sample(points, widths, skin.width);
    if samples.len() < 2 {
        return Err(error(
            ErrorCode::HumanGeometry,
            format!("guide {} has zero length", guide.id),
        ));
    }
    let frames = transport(&samples, root, skin);
    let phase = (guide.lock as f32 * 2.399963).rem_euclid(TAU);
    let sign = if guide.id.is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    let layer = layers[guide.layer as usize].layer;
    let mut strip = |s: Strip| {
        let surface = &mut layers[s.layer as usize];
        let [x, y, w, h] = atlas.tiles()[s.tile];
        let (cols, rows) = atlas.size();
        let total = frames.last().unwrap().sample.arc;
        let base = surface.positions.len();
        for frame in &frames {
            let Sample { p, width, arc } = frame.sample;
            let f = arc / total;
            let u = (f / s.length).min(1.0);
            let spread = (u * 6.).min(1.) * (1. - 0.65 * u.powi(3));
            let angle = (0.24 * (phase + u * 5.).sin() + s.shift * 0.48) * spread;
            let side = frame.side * angle.cos() + frame.normal * angle.sin();
            let normal = side.cross(frame.tangent);
            let split = s.shift * (0.46 + (phase + u * 5.2).sin() * 0.43 + u * u * 1.35);
            let shift = (frame.side * (split * skin.width * 0.043)
                + frame.normal * (s.lift * skin.width))
                * spread;
            let center = p + shift;
            let taper = (1. - ((u - 0.8) * 5.).clamp(0., 1.) * 0.89).max(0.08);
            let half = (width * s.scale * taper).max(0.000012);
            let ends = [-1., 1.].map(|edge| {
                let pos = skin.scalp(center + side * (edge * half), 0.0025);
                let n = (normal + side * (0.14 * edge)).normalize_or(normal);
                (pos, n)
            });
            let j = surface.positions.len();
            if j > base {
                // A tight bend or a contact correction can fold the inside
                // edge. Bridge over it instead of emitting an inverted face.
                let a = (surface.positions[j - 2], surface.normals[j - 2]);
                let b = (surface.positions[j - 1], surface.normals[j - 1]);
                let [c, d] = ends;
                let start = (j - 2) as u32;
                let indices = if forward(a, b, c) && forward(c, b, d) {
                    [0, 1, 2, 2, 1, 3]
                } else if forward(a, b, d) && forward(a, d, c) {
                    [0, 1, 3, 0, 3, 2]
                } else {
                    continue;
                };
                surface.indices.extend(indices.map(|i| start + i));
            }
            for (edge, (pos, n)) in [-1., 1.].into_iter().zip(ends) {
                surface.positions.push(pos);
                surface.normals.push(n);
                surface.tangents.push(frame.tangent.extend(-1.).to_array());
                let px = x as f32 + 0.5 + (edge + 1.) * 0.5 * (w - 1) as f32;
                // Keep the first sample in the covered part of each tile.
                // A blank texel stretched over a long lock opens a gap at the part.
                let start = if s.tile == 0 { 0.016 } else { 0.008 };
                let py = y as f32 + 0.5 + (start + (1. - start) * u) * (h - 1) as f32;
                surface
                    .uvs
                    .push(Vec2::new(px / cols as f32, py / rows as f32));
                surface.guides.push(guide.id);
                surface.locks.push(guide.lock);
                surface.offsets.push(pos - p);
                surface.arc.push(arc);
                if !root.weights.is_empty() {
                    surface.weights.push(root.weights.clone());
                }
            }
            if u >= 1.0 {
                break;
            }
        }
    };
    strip(Strip {
        layer,
        tile,
        shift: 0.,
        scale: 1.,
        lift: 0.,
        length: 1.,
    });
    if layer == HairLayer::Strips {
        strip(Strip {
            layer,
            tile,
            shift: 0.68 * sign,
            scale: 0.65,
            lift: 0.012,
            length: 0.90 + 0.07 * phase.cos(),
        });
        let split = if atlas.tiles().len() > 1 { 1 } else { tile };
        strip(Strip {
            layer: HairLayer::Wisps,
            tile: split,
            shift: -0.74 * sign,
            scale: 0.46,
            lift: 0.018,
            length: 0.94,
        });
        if atlas.tiles().len() > 4 && guide.id.is_multiple_of(2) {
            strip(Strip {
                layer: HairLayer::Strands,
                tile: 4,
                shift: sign * 1.1,
                scale: 0.014,
                lift: 0.037,
                length: 0.87,
            });
        }
    }
    Ok(())
}

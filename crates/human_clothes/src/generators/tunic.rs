//! A loose blouse over two flared panels with open side vents.
use super::*;

pub(super) fn make(tights: &Submesh, opts: &TunicOptions) -> HumanResult<Draft> {
    let mut draft = Draft::new("tunic");
    let above = clip_y(tights, true, opts.waist_y - 0.0123, false);
    let blouse = clip_y(&above, false, 0.5783, false);
    let normals = smooth_normals(&blouse.positions, &blouse.polygons)?;
    for (&p, &n) in blouse.positions.iter().zip(&normals) {
        let x = p.x.abs();
        let arm = smooth(0.152, 0.225, x);
        let neckline = smooth(0.128, 0.092, x);
        let neck = neckline * smooth(0.526, 0.5783, p.y);
        let height = p.y - opts.waist_y;
        let waist = smooth(-0.005, 0.044, height);
        let gathers = (p.x * 91. + p.z * 36. + p.y * 15.).sin();
        let fold = height - 0.9 * p.x * p.x;
        let torso = opts.clearance - 0.001
            + waist
                * (0.012
                    + 0.014 * ridge(height - 0.055, 0.045)
                    + 0.007 * gathers * ridge(height - 0.05, 0.06)
                    + 0.011 * ridge(fold - 0.080, 0.022)
                    - 0.006 * ridge(fold - 0.119, 0.01));
        let elbow = Vec3::new(0.292, 0.374, 0.04);
        let local = Vec3::new(x, p.y, p.z) - elbow;
        let crease = local.dot(Vec3::new(0.74, -0.5, 0.49)) + 0.016 * n.z;
        let sleeve = 0.016 + 0.006 * smooth(0.35, 0.43, x) + 0.008 * ridge(crease - 0.015, 0.023)
            - 0.004 * ridge(crease - 0.048, 0.014)
            + 0.007 * ridge(crease - 0.072, 0.023);
        let mut q = p + n * (torso * (1. - arm) + sleeve * arm);
        q.y -= arm * (0.006 + 0.007 * ridge(crease, 0.07));
        // Form an even oval at the neckline. The clipped triangle normals can
        // point upwards at the shoulder and would push the edge through the rim.
        let (s, c) = p.x.atan2(p.z - 0.017).sin_cos();
        let lower = 0.028 * c.max(0.).powi(2);
        q.y += neck * (p.y - lower - q.y);
        let edge = Vec3::new(s * 0.087, q.y, 0.017 + c * 0.069);
        q = q.lerp(edge, neckline * smooth(0.558, 0.5783, p.y));
        let u = if p.z < 0.01 {
            0.25 + 0.48 * p.x
        } else {
            0.75 + 0.48 * p.x
        };
        draft.point(q, Vec2::new(u, 0.04 + (0.58 - p.y) * 1.65), p);
    }
    for polygon in &blouse.polygons {
        let v = |i: usize| polygon.corners[i].logical_vertex;
        let group = if polygon.corners.iter().all(|c| {
            (draft.mesh.positions[c.logical_vertex as usize].y - opts.waist_y).abs()
                <= opts.belt_half_height
        }) {
            "belt"
        } else {
            "tunic"
        };
        draft.mesh.add_tri(v(0), v(1), v(2), group);
    }
    for border in boundary_loops(&blouse.positions, &blouse.polygons)? {
        let centre = border
            .iter()
            .map(|&i| blouse.positions[i as usize])
            .sum::<Vec3>()
            / border.len() as f32;
        if (centre.y - (opts.waist_y - 0.0123)).abs() < 0.0001 {
            continue;
        }
        let collar = centre.y > 0.5;
        let mut rim = Vec::new();
        let mut edge = Vec::new();
        let mut seam = Vec::new();
        for (i, &id) in border.iter().enumerate() {
            let p = draft.mesh.positions[id as usize];
            let anchor = blouse.positions[id as usize];
            let u = fraction(i, border.len());
            let normal = if collar {
                Vec3::new(p.x, 0., p.z - 0.017).normalize()
            } else {
                normals[id as usize]
            };
            let lip = if collar {
                p + Vec3::Y * 0.009 - normal * 0.003
            } else {
                p + Vec3::new(0.56 * centre.x.signum(), -0.58, 0.59) * 0.009
            };
            let uv = draft.mesh.uvs[id as usize];
            rim.push(draft.point(lip, uv + Vec2::Y * 0.014, anchor));
            edge.push(draft.point(lip - normal * 0.004, trim(u, 1., EDGE), anchor));
            seam.push(p + normal * 0.001);
        }
        let same_way = blouse.polygons.iter().any(|poly| {
            (0..3).any(|i| {
                poly.corners[i].logical_vertex == border[0]
                    && poly.corners[(i + 1) % 3].logical_vertex == border[1]
            })
        });
        if same_way {
            draft.join(&border, &rim, true, "tunic");
            draft.join(&rim, &edge, true, "tunic");
        } else {
            draft.join(&rim, &border, true, "tunic");
            draft.join(&edge, &rim, true, "tunic");
        }
        draft.cord(&seam, 0.0017, EDGE, true);
    }
    lacing(&mut draft)?;
    panels(&mut draft, opts);
    Ok(draft)
}

/// Intersect the actual front panel to place the placket, eyelets and loose ends.
fn lacing(draft: &mut Draft) -> HumanResult<()> {
    let mut chest = Vec::new();
    for poly in &draft.mesh.polygons {
        if poly.corners.len() != 3 {
            continue;
        }
        let [a, b, c] =
            [0, 1, 2].map(|i| draft.mesh.positions[poly.corners[i].logical_vertex as usize]);
        if a.z.max(b.z).max(c.z) > 0.04 && a.y.max(b.y).max(c.y) > 0.39 {
            chest.push((a, b, c));
        }
    }
    let surface = |x: f32, y: f32, lift: f32| {
        let mut z = 0.0f32;
        for &(a, b, c) in &chest {
            let u = (b - a).truncate();
            let v = (c - a).truncate();
            let d = Vec2::new(x, y) - a.truncate();
            let det = u.perp_dot(v);
            if det.abs() < 1e-10 {
                continue;
            }
            let s = d.perp_dot(v) / det;
            let t = u.perp_dot(d) / det;
            if s >= -1e-4 && t >= -1e-4 && s + t <= 1.0001 {
                z = z.max(a.z + s * (b.z - a.z) + t * (c.z - a.z));
            }
        }
        Vec3::new(x, y, z + lift)
    };
    let top = 0.548;
    if surface(0., top, 0.).z < 0.05 {
        return Err(error("missing tunic neckline"));
    }
    let front = |u: f32, v: f32, lift: f32| {
        let w = 0.030 - 0.029 * v;
        surface(u * w, top - 0.109 * v, lift)
    };
    draft.grid(14, 6, false, |i, j| {
        let u = fraction(j, 6);
        let v = fraction(i, 14);
        (front(2. * u - 1., v, 0.003), trim(u, v, DARK))
    });
    for sign in [-1., 1.] {
        let seam: Vec<_> = (0..=14)
            .map(|i| front(sign, fraction(i, 14), 0.004))
            .collect();
        draft.cord(&seam, 0.0035, EDGE, false);
        for row in 0..4 {
            let v = 0.12 + 0.22 * row as f32;
            draft.eyelet(front(sign, v, 0.006), Vec3::X, Vec3::Y, 0.0042, METAL);
            if row < 3 {
                let crossing: Vec<_> = (0..=6)
                    .map(|i| {
                        let f = fraction(i, 6);
                        front(
                            sign * (1. - 2. * f),
                            v + f * 0.22,
                            0.007 + (0.004 + sign * 0.0025) * (PI * f).sin(),
                        )
                    })
                    .collect();
                draft.cord(&crossing, 0.0028, CORD, false);
            }
        }
        let end: Vec<_> = (0..=14)
            .map(|i| {
                let f = fraction(i, 14);
                surface(
                    sign * (0.029 + 0.015 * (f * 6.).sin() * (1. - f) + 0.015 * f),
                    top - 0.013 - (0.119 + sign * 0.008) * f,
                    0.010 + 0.003 * (f * PI).sin(),
                )
            })
            .collect();
        draft.cord(&end, 0.0027, CORD, false);
        draft.cord(&end[13..], 0.0038, METAL, false);
    }
    Ok(())
}

fn panels(draft: &mut Draft, opts: &TunicOptions) {
    const HALF: usize = 32;
    const ROWS: usize = 24;
    // The front and back share both seams as far as the two vent tips.
    let mut previous: [Vec<u32>; 2] = Default::default();
    for i in 0..=ROWS {
        let f = fraction(i, ROWS);
        let vent = smooth(0.71, 1., f);
        let flare = 1. - (1. - f).powf(1.6);
        let rx = 0.159 + opts.skirt_clearance + (opts.skirt_flare - 1.) / 6. * flare;
        let rz = 0.105 + opts.skirt_clearance + 0.054 * smooth(0., 0.37, f);
        let z = 0.046 - 0.025 * smooth(0., 0.39, f);
        let mut row: [Vec<u32>; 2] = Default::default();
        for side in 0..2 {
            let sign = if side == 0 { 1. } else { -1. };
            for j in 0..=HALF {
                if side == 1 && (j == 0 || j == HALF) && vent == 0. {
                    let id = row[0][HALF - j];
                    row[1].push(id);
                    continue;
                }
                let u = fraction(j, HALF);
                let angle = (u - 0.5) * (PI - 0.106 * vent);
                let (s, c) = angle.sin_cos();
                let fold = (angle * 10. + sign * 0.4 + f * 1.1).sin()
                    + 0.38 * (angle * 16. - 0.5 * f).sin();
                let pleat = (0.011 + 0.005 * f - 0.008 * ridge(f - 0.42, 0.25))
                    * fold
                    * smooth(0., 0.13, f)
                    * smooth(0., 0.30, c);
                let h = opts.waist_y + 0.007 - 0.482 * f + 0.026 * s * s * f.powi(3);
                // Flatten the front and back across both thighs. A circular
                // section would cut into the outside of each trouser leg.
                let ease = smooth(0., 0.42, f);
                let panel = Vec3::new(
                    sign * s * rx * (1. + 0.13 * c * c * ease),
                    h,
                    z + sign * c * rz * (1. + 0.30 * s * s * ease),
                );
                // Fit the smooth panel before folding the cloth. Neighbouring
                // pleats then follow the same leg during a stride.
                let p = panel + Vec3::new(sign * s * 0.25, 0.22 * f * f, sign * c) * pleat;
                draft.helper = if i < 2 { TIGHTS } else { SKIRT };
                let uv = Vec2::new(0.5 + 0.25 * sign + 0.46 * (u - 0.5), 0.034 + 0.744 * f);
                let anchor = if side == 0 && i >= 2 {
                    let front = Draft::panel_anchor(panel);
                    front.lerp(panel, smooth(0.45, 0.86, s.abs()))
                } else {
                    panel
                };
                row[side].push(draft.point(p, uv, anchor));
            }
            if i > 0 {
                draft.join(
                    &previous[side],
                    &row[side],
                    false,
                    if i == 1 || 0.482 * f - 0.007 <= opts.belt_half_height {
                        "belt"
                    } else {
                        "tunic"
                    },
                );
            }
        }
        previous = row;
    }
}

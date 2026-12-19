//! A leather belt, returned through a keeper, and its two metal fittings.
use super::*;

const REAR: Vec3 = Vec3::new(-0.081, WAIST - 0.048, -0.081);
pub(super) const FRAME: Vec3 = Vec3::new(0., WAIST, 0.182);

fn band(theta: f32, v: f32, lift: f32) -> Vec3 {
    let (s, c) = theta.sin_cos();
    let x = 0.175 + 0.015 * v;
    let z = 0.119 + 0.014 * v;
    Vec3::new(
        s * (x + lift) * (1. + 0.08 * c * c),
        WAIST + 0.021 - 0.042 * v,
        0.052 - 0.013 * v + c * (z + lift) * (1. + 0.08 * s * s),
    )
}

pub(super) fn strap() -> Draft {
    let mut draft = Draft::new("belt");
    let profile = [
        (0.01, -0.006),
        (0., -0.002),
        (0.035, 0.),
        (0.13, 0.001),
        (0.50, 0.0015),
        (0.87, 0.001),
        (0.965, 0.),
        (1., -0.002),
        (0.99, -0.006),
    ];
    draft.grid(profile.len() - 1, 72, true, |i, j| {
        let u = fraction(j, 72);
        let (v, lift) = profile[i];
        (
            band(TAU * (u - 0.5), v, lift),
            Vec2::new(u, 0.012 + v * 0.762),
        )
    });
    // The free end passes over the band, then drops over the front panel.
    let first = draft.anchors.len();
    draft.helper = SKIRT;
    let path = [
        [0.073, 0.184, 0.159, 0.018],
        [0.079, 0.167, 0.166, 0.019],
        [0.083, 0.139, 0.178, 0.019],
        [0.080, 0.100, 0.190, 0.019],
        [0.078, 0.062, 0.197, 0.018],
        [0.076, 0.023, 0.202, 0.018],
        [0.076, -0.025, 0.204, 0.018],
        [0.077, -0.049, 0.205, 0.017],
        [0.077, -0.061, 0.204, 0.014],
        [0.077, -0.068, 0.202, 0.009],
        [0.077, -0.071, 0.201, 0.003],
    ];
    let tail = |i: usize, u: f32| {
        let [x, y, z, half] = path[i];
        Vec3::new(x + u * half, y, z - u * 0.005 - u * u * 0.002)
    };
    draft.grid(path.len() - 1, 6, false, |i, j| {
        let u = fraction(j, 6);
        (
            tail(i, u * 2. - 1.),
            Vec2::new(0.1 + fraction(i, path.len()) * 0.55, 0.012 + 0.762 * u),
        )
    });
    for side in [-1., 1.] {
        let edge: Vec<_> = (0..path.len()).map(|i| tail(i, side)).collect();
        draft.cord(&edge, 0.0017, DARK, false);
    }
    for anchor in &mut draft.anchors[first..] {
        // Each cross section stays flat, even during the forward leg swing.
        *anchor = Draft::panel_anchor(Vec3::new(0.078, anchor.y.clamp(-0.027, 0.144), 0.));
    }
    draft.helper = TIGHTS;
    draft.grid(6, 4, false, |i, j| {
        let v = fraction(i, 6);
        let u = fraction(j, 4);
        let mut p = band(0.37 + u * 0.14, v, 0.010 + 0.003 * (PI * v).sin());
        p.y += 0.003 - 0.006 * v;
        (p, trim(u, v, EDGE))
    });
    let overlap = |t: f32, v: f32| {
        let mut p = band(0.12 + t * 0.48, v, 0.006 + 0.015 * t);
        p.y -= 0.029 * t * t;
        p.z += 0.006 * t * t;
        p
    };
    draft.grid(6, 12, false, |i, j| {
        let t = fraction(j, 12);
        let v = fraction(i, 6);
        (overlap(t, v), Vec2::new(0.2 + t * 0.13, 0.012 + 0.762 * v))
    });
    for turn in [0.51, 0.70, 0.88] {
        let p = overlap(turn, 0.5);
        draft.eyelet(p, Vec3::X, Vec3::Y, 0.003, DARK);
    }
    for turn in [-0.31, -0.47, -0.63] {
        draft.eyelet(band(turn, 0.5, 0.002), Vec3::X, Vec3::Y, 0.003, DARK);
    }
    draft.grid(6, 4, false, |i, j| {
        let v = fraction(i, 6);
        let u = fraction(j, 4);
        let mut p = band(PI + 0.38 + u * 0.14, v, 0.006);
        p.y += 0.003 - 0.023 * v;
        (p, trim(u, v, EDGE))
    });
    draft
}

pub(super) fn hardware() -> Draft {
    let mut draft = Draft::new("buckle");
    // All points on a rigid fitting use the same anchor.
    let mut frame = Vec::new();
    for corner in 0..4 {
        let a = PI * 0.5 * corner as f32;
        let (s, c) = (a + PI * 0.25).sin_cos();
        let centre = FRAME + Vec3::new(c.signum() * 0.028, s.signum() * 0.017, 0.);
        for j in 0..=4 {
            let (sin, cos) = (a + PI * 0.5 * fraction(j, 4)).sin_cos();
            frame.push(centre + Vec3::new(cos, sin, 0.) * 0.009);
        }
    }
    draft.cord(&frame, 0.0043, METAL, true);
    draft.cord(
        &[
            FRAME + Vec3::new(-0.041, 0., 0.004),
            FRAME + Vec3::new(-0.03, 0., 0.006),
            FRAME + Vec3::new(-0.010, 0., 0.003),
            FRAME + Vec3::new(0., 0., -0.011),
        ],
        0.003,
        METAL,
        false,
    );
    draft.anchors.fill(Vec3::new(0., WAIST, 0.153));
    let first = draft.anchors.len();
    let mut ring = vec![
        REAR + Vec3::new(-0.016, 0.011, 0.),
        REAR + Vec3::new(0.016, 0.011, 0.),
    ];
    for i in 0..=12 {
        let (s, c) = (PI * fraction(i, 12)).sin_cos();
        ring.push(REAR + Vec3::new(0.016 * c, -0.016 * s, 0.));
    }
    draft.cord(&ring, 0.003, METAL, true);
    let stud = REAR + Vec3::Y * 0.022;
    draft.cord(&[stud, stud - Vec3::Z * 0.007], 0.004, METAL, false);
    draft.anchors[first..].fill(Vec3::new(-0.081, WAIST, -0.043));
    draft
}

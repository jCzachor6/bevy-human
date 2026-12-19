//! Drawstring breeches. Retain the helper's crotch topology and shape the
//! excess fabric into a series of sagging folds above each fitted gaiter.
use super::*;

pub(super) fn make(tights: &Submesh, opts: &TrousersOptions) -> HumanResult<Draft> {
    if opts.waist_y <= -0.142 || opts.ankle_y >= boots::RIM || opts.drawstring_radius <= 0. {
        return Err(error("invalid trouser pattern"));
    }
    let mut draft = Draft::new("trousers");
    let seat = clip_y(
        &clip_y(tights, true, -0.142, false),
        false,
        opts.waist_y,
        false,
    );
    let normals = smooth_normals(&seat.positions, &seat.polygons)?;
    for (&p, &n) in seat.positions.iter().zip(&normals) {
        let gather = (p.x * 142. + p.z * 67. + p.y * 14.).cos() * smooth(-0.02, opts.waist_y, p.y);
        let ease = opts.clearance + 0.005 * gather + 0.007 * smooth(0., -0.14, p.y);
        let q = p + Vec3::new(n.x, 0., n.z) * ease;
        draft.point(
            q,
            Vec2::new(
                0.5 + 1.8 * q.x,
                0.12 + (opts.waist_y - p.y) * 0.20 / (opts.waist_y + 0.142),
            ),
            p,
        );
    }
    for polygon in &seat.polygons {
        let v = |i: usize| polygon.corners[i].logical_vertex;
        draft.mesh.add_tri(v(0), v(1), v(2), draft.name);
    }
    let borders = boundary_loops(&seat.positions, &seat.polygons)?;
    if borders.len() != 3 {
        return Err(error("expected a waist and two leg openings"));
    }
    for mut border in borders {
        // boundary_loops sorts about +X. The pattern starts at +Z.
        border.reverse();
        let p = seat.positions[border[0] as usize];
        if (p.y - opts.waist_y).abs() < 1e-5 {
            waistband(&mut draft, border, opts);
        } else {
            leg(&mut draft, border, p.x.signum(), opts);
        }
    }
    Ok(draft)
}

fn waistband(draft: &mut Draft, mut border: Vec<u32>, opts: &TrousersOptions) {
    let edge: Vec<_> = border
        .iter()
        .map(|&id| draft.mesh.positions[id as usize])
        .collect();
    for (dy, extra) in [
        (0.002, 0.003),
        (0.005, 0.004),
        (0.028, 0.002),
        (0.034, -0.002),
        (0.034, -0.006),
    ] {
        let row: Vec<_> = edge
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let out = Vec3::new(p.x, 0., p.z - 0.032).normalize();
                let gather = 0.002 * (p.x * 148. + 72. * p.z).sin();
                let q = p + Vec3::Y * (dy + gather) + out * (extra + gather - dy * 0.16);
                draft.vertex(q, Vec2::new(fraction(i, edge.len()), 0.11 - dy * 2.))
            })
            .collect();
        draft.join(&row, &border, true, draft.name);
        border = row;
    }
    let front = edge
        .iter()
        .map(|p| p.z)
        .reduce(f32::max)
        .expect("nonempty waist");
    let knot = Vec3::new(0., opts.waist_y + 0.013, front + 0.019);
    for side in [-1., 1.] {
        let eye = Vec3::new(side * 0.019, opts.waist_y + 0.015, front + 0.003);
        draft.eyelet(eye, Vec3::X, Vec3::Y, 0.0045, METAL);
        draft.cord(&[eye, knot], opts.drawstring_radius, CORD, false);
    }
    bow(draft, knot, 0.065, opts.drawstring_radius);
}

fn leg(draft: &mut Draft, mut border: Vec<u32>, side: f32, opts: &TrousersOptions) {
    // Height, centre X, centre Z and both radii, in millimetres. Closely
    // spaced pairs form the creases where the leg gathers at the knee.
    const STATIONS: &[[f32; 5]] = &[
        [-173., 129., 32., 90., 99.],
        [-216., 133., 32., 88., 96.],
        [-262., 139., 31., 87., 92.],
        [-298., 144., 29., 86., 89.],
        [-320., 147., 28., 87., 90.],
        [-345., 151., 27., 74., 75.],
        [-354., 152., 26., 80., 86.],
        [-371., 155., 25., 86., 89.],
        [-381., 157., 23., 83., 85.],
        [-391., 160., 21., 75., 73.],
        [-402., 164., 19., 82., 80.],
        [-416., 167., 17., 78., 76.],
        [-424., 169., 14., 68., 71.],
        [-428., 170., 13., 61., 68.],
        [-437., 172., 11., 60., 66.],
        [-465., 185., -1., 63., 65.],
        [-498., 190., -7., 63., 65.],
        [-532., 196., -9., 60., 61.],
        [-571., 202., -7., 51., 56.],
        [-620., 210., -5., 44., 50.],
        [-648., 213., -3., 43., 48.],
        [-658., 214., -2., 39., 46.],
        [-668., 215., -2., 43., 48.],
        [-685., 217., 0., 40., 45.],
        [-689., 217., 0., 37., 43.],
    ];
    let n = border.len();
    let angle = |p: Vec3| (p.x - side * 0.124).atan2(p.z - 0.032);
    let start = angle(draft.mesh.positions[border[0] as usize]);
    for (i, &[y, x, z, rx, rz]) in STATIONS.iter().enumerate() {
        let row: Vec<_> = (0..n)
            .map(|j| {
                let u = fraction(j, n);
                let theta = start + TAU * u;
                let (s, c) = theta.sin_cos();
                let knee = smooth(-245., -320., y) * smooth(-438., -385., y);
                let sag = (s * s - 0.6) * 33. + side * s * (0.09 * y).cos() * 6.;
                let rumple = (theta * 5. + y * 0.035 + side).cos() * (2. + 4. * knee)
                    + (theta * 9. - y * 0.02).sin() * 2.;
                let ankle = ridge(y + 663., 19.);
                let p = Vec3::new(
                    side * x + (rx + rumple) * s,
                    y + sag * knee + 6. * ankle * (theta * 2. + side).sin(),
                    z + (rz + rumple) * c,
                ) * 0.001;
                // Blend from the uneven cut to a regular ring over the first two rows.
                let mut q = p;
                if i < 2 {
                    let v = draft.mesh.positions[border[j] as usize];
                    q = Vec3::new(v.x + side * 0.004, p.y, v.z)
                        .lerp(p, if i == 0 { 0.4 } else { 0.72 });
                }
                let base = TrousersOptions::default();
                q.y += (opts.ankle_y - base.ankle_y) * smooth(-438., -664., y)
                    - (opts.cuff_drop - base.cuff_drop) * smooth(-664., -689., y);
                draft.vertex(q, Vec2::new(0.5 + 1.8 * q.x, 0.32 - (p.y + 0.142) * 0.84))
            })
            .collect();
        draft.join(&border, &row, true, draft.name);
        border = row;
    }
}

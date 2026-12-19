//! High, front-laced boots. One last describes the leather, tongue, eyelets
//! and folded cuff so their surfaces follow the same calf and instep.
use super::*;

pub(super) const RIM: f32 = -0.440;
const SIDES: usize = 36;

// Stations down the last in mm. Each station gives Y, centre X, half width,
// back and front. Alternating widths form the folds above the ankle.
const LAST: &[[f32; 5]] = &[
    [-440., 174., 67., -60., 81.],
    [-452., 179., 68., -64., 77.],
    [-477., 187., 70., -73., 70.],
    [-503., 191., 68., -78., 64.],
    [-534., 196., 63., -74., 60.],
    [-570., 202., 58., -68., 57.],
    [-605., 208., 53., -62., 54.],
    [-634., 212., 49., -57., 52.],
    [-649., 214., 48., -55., 51.],
    [-659., 215., 51., -57., 55.],
    [-670., 216., 47., -54., 51.],
    [-681., 217., 51., -56., 56.],
    [-690., 218., 49., -54., 55.],
    [-702., 219., 48., -53., 57.],
    [-716., 221., 50., -54., 65.],
    [-730., 222., 52., -56., 79.],
    [-743., 223., 53., -58., 102.],
    [-753., 223., 54., -60., 132.],
    [-759., 223., 56., -61., 161.],
    [-765., 223., 57., -62., 194.],
    [-773., 223., 59., -63., 209.],
    [-781., 223., 60., -63., 214.],
    [-792., 223., 60., -63., 215.],
];

fn section(y: f32) -> [f32; 5] {
    for pair in LAST.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        if y >= b[0] {
            let f = ((y - a[0]) / (b[0] - a[0])).clamp(0., 1.);
            return std::array::from_fn(|i| a[i] + f * (b[i] - a[i]));
        }
    }
    LAST[LAST.len() - 1]
}

struct Last {
    side: f32,
}

impl Last {
    fn point(&self, [y, x, w, back, front]: [f32; 5], angle: f32, lift: f32) -> Vec3 {
        let (s, c) = angle.sin_cos();
        let foot = smooth(-715., -787., y);
        let width = w * (1. + foot * (0.32 * c * c + 0.1 * c - 0.12 * ridge(c - 0.13, 0.28)));
        let fold = ridge(y + 671., 30.) * (s * self.side * 8. + 2. * (angle * 3.).sin());
        Vec3::new(
            self.side * x + s * (width + lift),
            y + fold,
            (back + front) * 0.5 + c * ((front - back) * 0.5 + lift),
        ) * 0.001
    }

    fn front(&self, y: f32, u: f32, lift: f32) -> Vec3 {
        let half_angle = 0.46 + smooth(-600., -700., y) * 0.10;
        let mut p = self.point(section(y), half_angle * u, lift);
        if y > LAST[0][0] {
            p.y = y * 0.001;
        }
        p
    }

    fn upper(&self, draft: &mut Draft) {
        draft.grid(LAST.len() - 1, SIDES, true, |i, j| {
            let u = fraction(j, SIDES);
            let station = LAST[i];
            (
                self.point(station, TAU * (u - 0.5), 0.),
                Vec2::new(u, 0.07 + (-station[0] - 440.) * 0.00194),
            )
        });
        // The narrow folded band returns inside the boot opening.
        let cuff = [
            (-452., -3.),
            (-440., -3.),
            (-438., 2.),
            (-440., 5.),
            (-444., 5.),
            (-464., 5.),
            (-468., 5.),
            (-469., 1.),
        ];
        draft.grid(cuff.len() - 1, SIDES, true, |i, j| {
            let (y, lift) = cuff[i];
            let u = fraction(j, SIDES);
            let mut p = self.point(section(y), TAU * (u - 0.5), lift);
            p.y = y * 0.001;
            (p, Vec2::new(u, 0.009 + 0.006 * i as f32))
        });
        // Raised backstay and stitching around the toe cap and heel counter.
        for sign in [-1., 1.] {
            let seam: Vec<_> = LAST
                .iter()
                .skip(2)
                .map(|&r| self.point(r, PI + sign * 0.16, 0.7))
                .collect();
            draft.cord(&seam, 0.0013, EDGE, false);
        }
        let toe: Vec<_> = (0..=20)
            .map(|i| {
                let t = 2. * fraction(i, 20) - 1.;
                let r = section(-755.5 - 36.5 * t.abs().powi(3));
                let c = ((2. * 144. - r[3] - r[4]) / (r[4] - r[3])).clamp(-1., 1.);
                self.point(r, t.signum() * c.acos(), 1.)
            })
            .collect();
        draft.cord(&toe, 0.0017, EDGE, false);
        for pair in toe.windows(2) {
            let d = Vec3::new(0., 0.0015, 0.004);
            draft.cord(
                &[pair[0] + d, pair[0].lerp(pair[1], 0.65) + d],
                0.0007,
                THREAD,
                false,
            );
        }
        let heel: Vec<_> = (0..=20)
            .map(|i| {
                let t = 2. * fraction(i, 20) - 1.;
                self.point(section(-719. - 73. * t * t), PI + 1.35 * t, 0.8)
            })
            .collect();
        draft.cord(&heel, 0.0017, EDGE, false);
    }

    fn lacing(&self, draft: &mut Draft) {
        let rows = [
            -428., -439., -456., -468., -482., -504., -533., -562., -590., -621., -645., -659.,
            -670., -681., -695., -713., -728., -741., -750., -755.,
        ];
        // The leather tongue has a rounded top and stands proud of the cuff.
        let tongue = |i: usize, u: f32| {
            let y = rows[i] - if i == 0 { u * u * 8. } else { 0. };
            self.front(y, u, 3. + 4. * smooth(-480., -461., y))
        };
        draft.grid(rows.len() - 1, 8, false, |i, j| {
            let u = fraction(j, 8);
            (
                tongue(i, 2. * u - 1.),
                Vec2::new(0.465 + u * 0.07, 0.069 + fraction(i, rows.len()) * 0.63),
            )
        });
        let lip: Vec<_> = (0..=8)
            .map(|i| tongue(0, fraction(i, 8) * 2. - 1.))
            .collect();
        draft.cord(&lip, 0.0018, EDGE, false);
        let eyes = [
            -457., -484., -511., -538., -565., -592., -619., -646., -673., -699., -720., -737.,
            -750.,
        ];
        let lace = |y: f32, u: f32, height: f32| {
            let lift = 7. + 4. * smooth(-480., -461., y);
            self.front(y, u, lift) + Vec3::new(0., height * smooth(-700., -750., y), height) * 0.001
        };
        let knot = lace(eyes[0], 0., 9.);
        for sign in [-1., 1.] {
            let seam: Vec<_> = (0..rows.len()).map(|i| tongue(i, sign)).collect();
            draft.cord(&seam, 0.0025, EDGE, false);
            for (i, &y) in eyes.iter().enumerate() {
                let centre = lace(y, sign, 0.);
                let right = (lace(y, sign + 0.02, 0.) - lace(y, sign - 0.02, 0.)).normalize();
                let up = (lace(y + 1., sign, 0.) - lace(y - 1., sign, 0.)).normalize();
                draft.eyelet(centre, right, up, 0.0044, METAL);
                if let Some(&next) = eyes.get(i + 1) {
                    let path: Vec<_> = (0..=6)
                        .map(|j| {
                            let t = fraction(j, 6);
                            lace(
                                y + (next - y) * t,
                                sign * (1. - 2. * t),
                                (PI * t).sin() * (4.4 + sign * 2.7),
                            )
                        })
                        .collect();
                    draft.cord(&path, 0.0029, CORD, false);
                }
            }
            draft.cord(
                &[lace(eyes[0], sign, 0.), lace(eyes[0], sign * 0.5, 6.), knot],
                0.003,
                CORD,
                false,
            );
        }
        let bottom: Vec<_> = (0..=8)
            .map(|j| {
                let f = fraction(j, 8);
                lace(-750., 2. * f - 1., (PI * f).sin() * 3.)
            })
            .collect();
        draft.cord(&bottom, 0.0029, CORD, false);
        bow(draft, knot, 0.057, 0.0029);
    }

    fn sole(&self, draft: &mut Draft, ground: f32) {
        let footprint = |j: usize, lift: f32, y: f32| {
            let mut p = self.point(LAST[LAST.len() - 1], TAU * (fraction(j, SIDES) - 0.5), lift);
            let arch = 0.011 * ridge(p.z - 0.038, 0.045);
            p.y =
                ground + y * 0.001 + arch * smooth(22., 9., y) + 0.006 * smooth(0.165, 0.218, p.z);
            p
        };
        // Bevelled welt, then a darker outsole. The arch clears the ground.
        for (profile, swatch) in [
            (
                &[(27., -1.), (26., 3.), (24., 5.), (20., 5.), (19., 2.)][..],
                EDGE,
            ),
            (&[(20., 2.), (18., 5.), (7., 4.), (5., 1.)][..], DARK),
        ] {
            draft.grid(profile.len() - 1, SIDES, true, |i, j| {
                let (y, lift) = profile[i];
                (
                    footprint(j, lift, y),
                    trim(fraction(j, SIDES), fraction(i, profile.len()), swatch),
                )
            });
        }
        let centre = draft.vertex(
            Vec3::new(0.223 * self.side, ground + 0.014, 0.04),
            trim(0.5, 0.5, DARK),
        );
        let bottom: Vec<_> = (0..SIDES)
            .map(|j| draft.vertex(footprint(j, 1., 5.), trim(fraction(j, SIDES), 1., DARK)))
            .collect();
        for j in 0..SIDES {
            draft
                .mesh
                .add_tri(bottom[j], centre, bottom[(j + 1) % SIDES], draft.name);
        }
        // Separate block heel and transverse tread ribs.
        for (i, z) in [-0.020, 0.081, 0.106, 0.131, 0.156, 0.181]
            .into_iter()
            .enumerate()
        {
            let (width, depth) = match i {
                0 => (0.051, 0.042),
                5 => (0.043, 0.009),
                _ => (0.054, 0.009),
            };
            draft.grid(2, 16, true, |r, j| {
                let (s, c) = (fraction(j, 16) * TAU).sin_cos();
                let shape = |v: f32| v.signum() * v.abs().powf(0.55);
                let scale = if r == 2 { 0.95 } else { 1. };
                let p = Vec3::new(
                    self.side * 0.223 + shape(s) * width * scale,
                    ground + [0.017, 0.002, 0.][r],
                    z + shape(c) * depth * scale,
                );
                (p, trim(fraction(j, 16), fraction(r, 2), DARK))
            });
            let first = draft.mesh.positions.len() as u32 - 16;
            let cap = draft.vertex(
                Vec3::new(self.side * 0.223, ground, z),
                trim(0.5, 0.5, DARK),
            );
            for j in 0..16 {
                draft
                    .mesh
                    .add_tri(first + j, cap, first + (j + 1) % 16, draft.name);
            }
        }
    }
}

pub(super) fn make(ground: f32) -> Draft {
    let mut draft = Draft::new("shoes");
    for side in [-1., 1.] {
        let last = Last { side };
        last.upper(&mut draft);
        last.lacing(&mut draft);
        last.sole(&mut draft, ground);
    }
    draft
}

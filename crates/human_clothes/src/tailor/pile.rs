//! Fur: tufts of long hair on a panel. Each tuft is a small bent sheet that ends in points, so
//! the fur has a soft outline without transparent images.
use super::{
    finish::Shell,
    parts::{Cloth, Press, Spot},
    pattern::Pile,
};
use human_core::{
    Vec2, Vec3,
    garment::{TRIM_LENGTH, TRIM_WIDTH, Tile},
};

/// A repeatable value from 0 to 1 for a tuft or a thread.
pub(super) fn chance(seed: u32, key: u32) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(key.wrapping_mul(0x85eb_ca6b));
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    (x >> 8) as f32 / 16_777_216.
}

/// Where a tuft splits into its points, as a part of its length.
const WAIST: f32 = 0.38;

/// The steps along a tuft in which it looks for a strap, in meters.
const STEP: f32 = 0.003;

/// Hair that starts this near to an edge of a strap is short, in meters.
const NEAR: f32 = 0.012;

/// Cover a panel with fur.
pub(super) fn grow(pile: &Pile, presses: &[Press], cloth: &Cloth<'_>, shell: &mut Shell) {
    let mut seed = 0u32;
    for (low, high, further) in cloth.areas(pile.panel) {
        let size = (high - low) / pile.spacing;
        for row in 0..=(size.y / 0.866) as u32 {
            for col in 0..=size.x as u32 {
                seed += 1;
                let shift = if row % 2 == 0 { 0. } else { 0.5 };
                let jitter = Vec2::new(chance(seed, 1), chance(seed, 2)) - 0.5;
                let q = Vec2::new(col as f32 + shift, row as f32 * 0.866) + jitter * 0.9;
                let q = low + q * pile.spacing;
                if let Some(spot) = cloth.inside(pile.panel, q, further) {
                    tuft(pile, &spot, seed, presses, shell);
                }
            }
        }
    }
}

fn tuft(pile: &Pile, spot: &Spot, seed: u32, presses: &[Press], shell: &mut Shell) {
    let dice = |key: u32| chance(seed, key);
    // Hair grows down the sheet, away from the cloth, and turns a little to each side.
    let (sin, cos) = ((dice(3) - 0.5) * 2. * pile.stray).to_radians().sin_cos();
    let down = spot.down * cos + spot.right * sin;
    let side = spot.right * cos - spot.down * sin;
    let mut lift = pile.lift + (dice(4) - 0.5) * 16.;
    let mut long = pile.length * (0.72 + 0.56 * dice(5));
    let under = |d: f32| {
        let p = spot.at + down * d;
        presses.iter().any(|press| press.over(p, spot.out))
    };
    let steps = (long / STEP) as u32;
    let mut places = (0..=steps).map(|i| i as f32 * STEP);
    if let Some(d) = places.find(|d| under(*d)) {
        if d == 0. {
            // The strap holds this hair. Only what starts beside its other edge comes out.
            if places.find(|d| !under(*d)).is_none_or(|d| d > NEAR) {
                return;
            }
            lift *= 0.5;
        } else if d < NEAR {
            long = NEAR;
            lift += 20.;
        } else if dice(9) < 0.4 {
            // Some hair falls over the edge of the strap.
            long = long.min(d + 0.012);
            lift = lift.max((0.017 / d).atan().to_degrees());
        } else {
            // The rest stands against it.
            long = d * 1.1;
            lift += 12.;
        }
    }
    let (rise, run) = lift.to_radians().sin_cos();
    let first = down * run + spot.out * rise;
    let half = pile.width * 0.5 * (0.8 + 0.4 * dice(6));
    // The tips bend down to the cloth and with their weight.
    let last = (first * 0.62 + down * 0.45 - Vec3::Y * 0.28).normalize_or(first);
    let root = spot.at - spot.out * 0.0015;
    let middle = root + first * (long * WAIST);
    let tips = pile.tips.max(1);
    // Some locks come together at their end, and some fall apart.
    let spread = 0.3 + 0.9 * dice(8);
    let start = dice(7) * TRIM_LENGTH;
    let mut corner = |p: Vec3, x: f32, along: f32| {
        let uv = Vec2::new(start + x, along * TRIM_WIDTH);
        [
            shell.point(p, spot.anchor, spot.swing),
            shell.uv(Tile::Trim(pile.strip).uv(uv)),
        ]
    };
    let roots = [-1f32, 1.].map(|s| corner(root + side * (s * half * 0.8), s * half, 0.02));
    let waist: Vec<_> = (0..=tips)
        .map(|k| {
            let x = (k as f32 / tips as f32 * 2. - 1.) * half;
            // The tuft is a little round across its width.
            let bow = spot.out * (half * 0.35 * (1. - (x / half).powi(2)));
            corner(middle + side * x + bow, x, WAIST)
        })
        .collect();
    let ends: Vec<_> = (0..tips)
        .map(|k| {
            let x = ((k as f32 + 0.5) / tips as f32 * 2. - 1.) * half;
            let part = 0.6 + 0.4 * dice(10 + k);
            let away = side * (x * spread + (dice(20 + k) - 0.5) * half * 0.9);
            let lean = spot.out * ((dice(30 + k) - 0.4) * half * 0.8);
            let p = middle + away + lean + last * (long * (1. - WAIST) * part);
            corner(p, x, WAIST + (0.98 - WAIST) * part)
        })
        .collect();
    let out = spot.out;
    shell.triangle([roots[0], roots[1], waist[tips as usize / 2]], out);
    for k in 0..tips as usize {
        let near = roots[usize::from(k >= tips as usize / 2)];
        shell.triangle([near, waist[k], waist[k + 1]], out);
        shell.triangle([waist[k], waist[k + 1], ends[k]], out);
    }
}

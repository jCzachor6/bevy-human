//! BC4: 8 bytes for 16 values of one channel. BC5 is a pair of these blocks.
//!
//! A block has two end values of 8 bits and, for each texel, one of eight steps between them.
//! The GPU gives the steps with more than 8 bits, so a slow slope gets finer than its source.

/// The steps from the first end to the second one.
const STEPS: f32 = 7.0;

pub(super) fn encode(values: &[i32; 16]) -> [u8; 8] {
    let (mut low, mut high) = (255, 0);
    for &v in values {
        low = low.min(v);
        high = high.max(v);
    }
    if low == high {
        // Equal ends give this value for the code 0.
        return [low as u8, low as u8, 0, 0, 0, 0, 0, 0];
    }
    let x = values.map(|v| v as f32);
    let mut best = fit(&x, high, low);
    // The ends that suit the steps of the texels best. They also take the ends off a single
    // texel that is far from the others.
    for _ in 0..2 {
        let Some((a, b)) = refit(&x, &best.steps) else {
            break;
        };
        let next = fit(&x, a, b);
        if next.error >= best.error {
            break;
        }
        best = next;
    }
    let mut codes = 0u64;
    for (i, step) in best.steps.iter().enumerate() {
        // The code 0 is the first end, 1 the second end, and 2 to 7 lie between them.
        let step = *step as u64;
        let code = match step {
            0 => 0,
            7 => 1,
            _ => step + 1,
        };
        codes |= code << (3 * i);
    }
    let mut block = [best.ends.0 as u8, best.ends.1 as u8, 0, 0, 0, 0, 0, 0];
    block[2..].copy_from_slice(&codes.to_le_bytes()[..6]);
    block
}

struct Fit {
    ends: (i32, i32),
    /// For each texel, the step from the first end.
    steps: [f32; 16],
    error: f32,
}

/// The nearest step for each value. The first end is the greater one: this order selects the
/// mode with eight steps.
fn fit(x: &[f32; 16], a: i32, b: i32) -> Fit {
    let (a, b) = (a.max(b).clamp(1, 255), a.min(b).clamp(0, 254));
    let (a, b) = if a == b { (a + 1, b) } else { (a, b) };
    let (from, way) = (a as f32, (b - a) as f32);
    let scale = STEPS / way;
    let mut steps = [0.0; 16];
    let mut error = 0.0;
    for i in 0..16 {
        let step = ((x[i] - from) * scale).clamp(0.0, STEPS) + 0.5;
        steps[i] = step as i32 as f32;
        let miss = from + way * steps[i] * (1.0 / STEPS) - x[i];
        error += miss * miss;
    }
    Fit {
        ends: (a, b),
        steps,
        error,
    }
}

/// The ends with the least error for these steps.
fn refit(x: &[f32; 16], steps: &[f32; 16]) -> Option<(i32, i32)> {
    let (mut aa, mut ab, mut bb, mut ax, mut bx) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for i in 0..16 {
        let b = steps[i] * (1.0 / STEPS);
        let a = 1.0 - b;
        aa += a * a;
        ab += a * b;
        bb += b * b;
        ax += a * x[i];
        bx += b * x[i];
    }
    let det = aa * bb - ab * ab;
    if det < 1e-4 {
        return None;
    }
    let end = |v: f32| (v / det + 0.5).clamp(0.0, 255.0) as i32;
    Some((end(ax * bb - bx * ab), end(bx * aa - ax * ab)))
}

pub(super) fn decode(block: &[u8; 8]) -> [i32; 16] {
    let (a, b) = (i32::from(block[0]), i32::from(block[1]));
    let mut codes = [0; 8];
    codes[..6].copy_from_slice(&block[2..]);
    let codes = u64::from_le_bytes(codes);
    std::array::from_fn(|i| {
        let code = (codes >> (3 * i) & 7) as i32;
        let mix = |k: i32, of: i32| ((of - k) * a + k * b + of / 2) / of;
        match code {
            0 => a,
            1 => b,
            _ if a > b => mix(code - 1, 7),
            6 => 0,
            7 => 255,
            _ => mix(code - 1, 5),
        }
    })
}

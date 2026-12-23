//! ASTC with blocks of 4 by 4 texels, on GPUs that have no BC7: 16 bytes for four channels.
//!
//! The encoder writes blocks with one line between two colours. A block without alpha has 16
//! steps on the line, and one with alpha has eight. Where alpha does not follow the colour, it
//! gets four steps of its own.
use super::{Bits, Texels};
use std::sync::OnceLock;

/// The stored values of the ends: `bits` low bits and one of three high digits.
struct Range {
    bits: u32,
    /// The factor of the high digit when a stored value becomes a byte.
    digit: i32,
    /// The stored value for each byte, and the byte that it stands for.
    near: [(u8, u8); 256],
}

impl Range {
    fn new(bits: u32, digit: i32) -> Self {
        let mut range = Self {
            bits,
            digit,
            near: [(0, 0); 256],
        };
        for byte in 0..256i32 {
            let miss = |code: &i32| (range.byte(*code) - byte).abs();
            let code = (0..3 << bits).min_by_key(miss).unwrap_or(0);
            range.near[byte as usize] = (code as u8, range.byte(code) as u8);
        }
        range
    }

    /// The byte that a stored value stands for.
    fn byte(&self, code: i32) -> i32 {
        let digit = code >> self.bits;
        let low = code & 1;
        let rest = (code & ((1 << self.bits) - 1)) >> 1;
        let b = if self.bits == 6 {
            // The bits `fedcb000f`.
            rest << 4 | rest >> 4
        } else {
            // The bits `dcb000dcb`.
            rest << 6 | rest
        };
        let a = if low == 1 { 0x1FF } else { 0 };
        let t = (digit * self.digit + b) ^ a;
        a & 0x80 | t >> 2
    }
}

/// The two ranges in use: 192 values for a block with one line, and 48 for one with alpha apart.
fn ranges() -> &'static [Range; 2] {
    static RANGES: OnceLock<[Range; 2]> = OnceLock::new();
    RANGES.get_or_init(|| [Range::new(6, 5), Range::new(4, 22)])
}

/// Five digits of a group in 8 bits.
fn digits(t: i32) -> [i32; 5] {
    let bit = |v: i32, k: i32| v >> k & 1;
    let (c, t3, t4) = if t >> 2 & 7 == 7 {
        ((t >> 5 & 7) << 2 | t & 3, 2, 2)
    } else if t >> 5 & 3 == 3 {
        (t & 31, bit(t, 7), 2)
    } else {
        (t & 31, t >> 5 & 3, bit(t, 7))
    };
    let (t0, t1, t2) = if c & 3 == 3 {
        (bit(c, 3) << 1 | bit(c, 2) & !bit(c, 3), bit(c, 4), 2)
    } else if c >> 2 & 3 == 3 {
        (c & 3, 2, 2)
    } else {
        (
            bit(c, 1) << 1 | bit(c, 0) & !bit(c, 1),
            c >> 2 & 3,
            bit(c, 4),
        )
    };
    [t0, t1, t2, t3, t4]
}

/// The bits of a group for each five digits, as a number with the base 3.
fn groups() -> &'static [u8; 243] {
    static GROUPS: OnceLock<[u8; 243]> = OnceLock::new();
    GROUPS.get_or_init(|| {
        let mut groups = [0; 243];
        for t in (0..256).rev() {
            let place = digits(t).iter().rev().fold(0, |sum, digit| sum * 3 + digit);
            groups[place as usize] = t as u8;
        }
        groups
    })
}

/// Write stored values: groups of five, with the bits of their digits between the low bits.
fn put_values(bits: &mut Bits, codes: &[i32], range: &Range) {
    for group in codes.chunks(5) {
        let digit = |i: usize| group.get(i).map_or(0, |code| code >> range.bits);
        let place = (0..5).rev().fold(0, |sum, i| sum * 3 + digit(i));
        let mut t = u32::from(groups()[place as usize]);
        for (code, size) in group.iter().zip([2, 2, 1, 2, 1]) {
            bits.put((code & ((1 << range.bits) - 1)) as u32, range.bits);
            bits.put(t & ((1 << size) - 1), size);
            t >>= size;
        }
    }
}

/// The share of the second end for a step, in parts of 64.
fn weight(step: i32, bits: u32) -> i32 {
    let w = match bits {
        4 => step << 2 | step >> 2,
        3 => step << 3 | step,
        _ => step * 21,
    };
    w + i32::from(w > 32)
}

/// How a block stores its line.
#[derive(Clone, Copy)]
struct Shape {
    mode: u32,
    /// The bits of a step.
    step: u32,
    range: usize,
    channels: usize,
    apart: bool,
}

const OPAQUE: Shape = Shape {
    mode: 578,
    step: 4,
    range: 0,
    channels: 3,
    apart: false,
};
const ALPHA: Shape = Shape {
    mode: 83,
    step: 3,
    range: 0,
    channels: 4,
    apart: false,
};
const APART: Shape = Shape {
    mode: 1090,
    step: 2,
    range: 1,
    channels: 4,
    apart: true,
};

struct Line {
    codes: [[i32; 4]; 2],
    /// For the colour and for the alpha.
    steps: [[i32; 16]; 2],
    error: i32,
}

impl Line {
    fn new(x: &Texels, ends: &[[f32; 4]; 2], shape: Shape) -> Self {
        let near = &ranges()[shape.range].near;
        let mut ends = ends.map(|end| end.map(|v| near[((v + 0.5) as usize).min(255)]));
        // The greater sum of colours comes second. The other order has another meaning.
        let sum = |end: &[(u8, u8); 4]| end[..3].iter().map(|v| i32::from(v.1)).sum::<i32>();
        if sum(&ends[0]) > sum(&ends[1]) {
            ends.swap(0, 1);
        }
        let bytes = ends.map(|end| end.map(|v| i32::from(v.1)));
        let most = (1 << shape.step) - 1;
        let mut steps = [[0; 16]; 2];
        let mut error = 0;
        let sets = if shape.apart {
            [0..3, 3..4]
        } else {
            [0..shape.channels, 0..0]
        };
        for (set, steps) in sets.into_iter().zip(&mut steps) {
            let way = |c: usize| bytes[1][c] - bytes[0][c];
            let length = set.clone().map(|c| way(c) * way(c)).sum::<i32>().max(1);
            for (i, step) in steps.iter_mut().enumerate() {
                let along = set.clone().map(|c| (x[c][i] - bytes[0][c]) * way(c));
                let along = along.sum::<i32>() as f32 * most as f32 / length as f32;
                *step = (along.clamp(0.0, most as f32) + 0.5) as i32;
                let w = weight(*step, shape.step);
                for c in set.clone() {
                    let miss = bytes[0][c] + ((way(c) * w + 32) >> 6) - x[c][i];
                    error += miss * miss;
                }
            }
        }
        if !shape.apart {
            steps[1] = steps[0];
        }
        Self {
            codes: ends.map(|end| end.map(|v| i32::from(v.0))),
            steps,
            error,
        }
    }

    fn block(&self, shape: Shape) -> [u8; 16] {
        let mut bits = Bits::default();
        bits.put(shape.mode, 11);
        bits.put(0, 2);
        bits.put(if shape.channels == 4 { 12 } else { 8 }, 4);
        let codes = (0..shape.channels).flat_map(|c| [self.codes[0][c], self.codes[1][c]]);
        let codes = codes.collect::<Vec<_>>();
        put_values(&mut bits, &codes, &ranges()[shape.range]);
        // The steps begin at the last bit of the block and run backwards.
        let mut steps = 0u128;
        let mut at = 128;
        for i in 0..16 {
            for list in &self.steps[..1 + usize::from(shape.apart)] {
                for bit in 0..shape.step {
                    at -= 1;
                    steps |= u128::from((list[i] >> bit & 1) as u32) << at;
                }
            }
        }
        if shape.apart {
            // Alpha is the channel with steps of its own.
            steps |= 3u128 << (at - 2);
        }
        (bits.value | steps).to_le_bytes()
    }
}

pub(super) fn encode(x: &Texels, alpha: bool) -> [u8; 16] {
    if x.iter()
        .all(|channel| channel.iter().all(|v| *v == channel[0]))
    {
        // A block of one colour holds it with 16 bits for each channel.
        let color = x.iter().rev();
        let color = color.fold(0u128, |all, channel| all << 16 | (channel[0] * 257) as u128);
        return (color << 64 | 0xFFFF_FFFF_FFFF_FDFC).to_le_bytes();
    }
    let clear = alpha && x[3].iter().any(|v| *v != 255);
    let shape = if clear { ALPHA } else { OPAQUE };
    let line = fit(x, shape);
    if clear {
        let apart = fit(x, APART);
        if apart.error < line.error {
            return apart.block(APART);
        }
    }
    line.block(shape)
}

fn fit(x: &Texels, shape: Shape) -> Line {
    let ends = if shape.apart {
        let mut ends = super::bc7::longest::<3>(x, &[1; 16]);
        let values = x[3].iter().map(|v| *v as f32);
        ends[0][3] = values.clone().fold(255.0, f32::min);
        ends[1][3] = values.fold(0.0, f32::max);
        ends
    } else if shape.channels == 4 {
        super::bc7::longest::<4>(x, &[1; 16])
    } else {
        super::bc7::longest::<3>(x, &[1; 16])
    };
    let mut best = Line::new(x, &ends, shape);
    for _ in 0..2 {
        let Some(ends) = refit(x, &best, shape) else {
            break;
        };
        let next = Line::new(x, &ends, shape);
        if next.error >= best.error {
            break;
        }
        best = next;
    }
    best
}

/// The ends with the least error for the steps of a line.
fn refit(x: &Texels, line: &Line, shape: Shape) -> Option<[[f32; 4]; 2]> {
    let mut ends = [[255.0; 4]; 2];
    for c in 0..shape.channels {
        let steps = &line.steps[usize::from(c == 3)];
        let (mut aa, mut ab, mut bb, mut ax, mut bx) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..16 {
            let b = weight(steps[i], shape.step) as f32 / 64.0;
            let a = 1.0 - b;
            let value = x[c][i] as f32;
            aa += a * a;
            ab += a * b;
            bb += b * b;
            ax += a * value;
            bx += b * value;
        }
        let det = aa * bb - ab * ab;
        if det < 1e-4 {
            return None;
        }
        ends[0][c] = ((ax * bb - bx * ab) / det).clamp(0.0, 255.0);
        ends[1][c] = ((bx * aa - ax * ab) / det).clamp(0.0, 255.0);
    }
    Some(ends)
}

/// Read a block that [`encode`] wrote.
pub(super) fn decode(block: &[u8; 16]) -> Texels {
    let bits = u128::from_le_bytes(*block);
    let take = |at: u32, size: u32| (bits >> at) as i32 & ((1 << size) - 1);
    if take(0, 9) == 0x1FC {
        return std::array::from_fn(|c| [take(72 + 16 * c as u32, 8); 16]);
    }
    let shape = match take(0, 11) as u32 {
        578 => OPAQUE,
        83 => ALPHA,
        _ => APART,
    };
    let range = &ranges()[shape.range];
    let mut at = 17;
    let mut codes = Vec::with_capacity(10);
    while codes.len() < 2 * shape.channels {
        let mut lows = [0; 5];
        let (mut t, mut placed) = (0, 0);
        let left = (2 * shape.channels - codes.len()).min(5);
        for (low, size) in lows.iter_mut().zip([2, 2, 1, 2, 1]).take(left) {
            *low = take(at, range.bits);
            t |= take(at + range.bits, size) << placed;
            at += range.bits + size;
            placed += size;
        }
        let highs = digits(t);
        codes.extend((0..left).map(|i| highs[i] << range.bits | lows[i]));
    }
    let lists = 1 + u32::from(shape.apart);
    std::array::from_fn(|c| {
        if c >= shape.channels {
            return [255; 16];
        }
        let [from, to] = [0, 1].map(|end| range.byte(codes[2 * c + end]));
        let list = u32::from(shape.apart && c == 3);
        std::array::from_fn(|i| {
            let first = 127 - (i as u32 * lists + list) * shape.step;
            let step = (0..shape.step).map(|bit| take(first - bit, 1) << bit).sum();
            from + (((to - from) * weight(step, shape.step) + 32) >> 6)
        })
    })
}

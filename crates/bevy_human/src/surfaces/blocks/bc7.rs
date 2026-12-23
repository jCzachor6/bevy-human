//! BC7: 16 bytes for 4 by 4 texels with four channels.
//!
//! The texels of a block lie near a line between two colours, or near two such lines. The
//! format has eight modes that spend their bits in different ways. Mode 6 has one fine line
//! for all four channels. It suits smooth skin and most of a cloth. Where it misses, the
//! encoder tries two lines (modes 1, 3 and 7), and one channel apart from the others (modes 4
//! and 5), and keeps the block with the least error.
use super::{Bits, Fields, Texels};

/// The sum of the squared errors of a block that no other mode needs to improve: less than one
/// step of a byte for each value.
const FINE: i32 = 32;

/// The second set of texels for each division into two sets. Bit `i` is the texel `i`.
const SETS: [u16; 64] = [
    0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80, 0xC800, 0xFFEC, 0xFE80, 0xE800,
    0xFFE8, 0xFF00, 0xFFF0, 0xF000, 0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE,
    0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C, 0xAAAA, 0xF0F0, 0x5A5A, 0x33CC,
    0x3C3C, 0x55AA, 0x9696, 0xA55A, 0x73CE, 0x13C8, 0x324C, 0x3BDC, 0x6996, 0xC33C, 0x9966, 0x0660,
    0x0272, 0x04E4, 0x4E40, 0x2720, 0xC936, 0x936C, 0x39C6, 0x639C, 0x9336, 0x9CC6, 0x817E, 0xE718,
    0xCCF0, 0x0FCC, 0x7744, 0xEE22,
];

/// The texel of the second set whose step has one bit less.
const ANCHORS: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8,
    2, 2, 8, 8, 2, 2, 15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2,
    2, 15, 15, 15, 15, 15, 2, 2, 15,
];

/// How the low bit of an end is stored: not at all, once for both ends, or once for each.
#[derive(Clone, Copy, PartialEq)]
enum Low {
    None,
    Both,
    Each,
}

/// How a mode stores a line.
#[derive(Clone, Copy)]
struct Store {
    /// The bits of a value of an end, without its low bit.
    bits: u32,
    low: Low,
    /// The bits of a step.
    step: u32,
}

const MODE_1: Store = Store {
    bits: 6,
    low: Low::Both,
    step: 3,
};
const MODE_3: Store = Store {
    bits: 7,
    low: Low::Each,
    step: 2,
};
const MODE_6: Store = Store {
    bits: 7,
    low: Low::Each,
    step: 4,
};
const MODE_7: Store = Store {
    bits: 5,
    low: Low::Each,
    step: 2,
};

impl Store {
    const fn plain(bits: u32, step: u32) -> Self {
        Self {
            bits,
            low: Low::None,
            step,
        }
    }

    fn steps(&self) -> i32 {
        (1 << self.step) - 1
    }

    /// The byte that a stored value stands for.
    fn byte(&self, code: i32, low: i32) -> i32 {
        let (value, bits) = if self.low == Low::None {
            (code, self.bits)
        } else {
            (code << 1 | low, self.bits + 1)
        };
        let value = value << (8 - bits);
        value | value >> bits
    }

    /// The nearest stored values for the end of a line, and their error.
    fn near<const C: usize>(&self, end: &[f32; 4], low: i32) -> ([i32; 4], f32) {
        let most = ((1 << self.bits) - 1) as f32;
        let (scale, shift) = if self.low == Low::None {
            (most / 255.0, 0.5)
        } else {
            ((most * 2.0 + 1.0) / 510.0, 0.5 - low as f32 * 0.5)
        };
        let mut codes = [0; 4];
        let mut error = 0.0;
        for c in 0..C {
            codes[c] = (end[c] * scale + shift).clamp(0.0, most) as i32;
            let miss = self.byte(codes[c], low) as f32 - end[c];
            error += miss * miss;
        }
        (codes, error)
    }
}

/// The stored line of a set of texels, with the step of each texel on it.
#[derive(Clone, Copy)]
struct Line {
    ends: [[i32; 4]; 2],
    low: [i32; 2],
    steps: [i32; 16],
    error: i32,
}

impl Line {
    /// Find a line for the texels inside a set, in the first `C` channels.
    fn fit<const C: usize>(x: &Texels, inside: &[i32; 16], store: Store) -> Self {
        let mut best = Self::through::<C>(x, inside, &longest::<C>(x, inside), store);
        for _ in 0..3 {
            if best.error == 0 {
                break;
            }
            let Some(ends) = best.refit::<C>(x, inside, store) else {
                break;
            };
            let next = Self::through::<C>(x, inside, &ends, store);
            if next.error >= best.error {
                break;
            }
            best = next;
        }
        best
    }

    /// Store a line between two colours, and take the nearest step for each texel.
    fn through<const C: usize>(
        x: &Texels,
        inside: &[i32; 16],
        ends: &[[f32; 4]; 2],
        store: Store,
    ) -> Self {
        let choice = ends.map(|end| [0, 1].map(|low| store.near::<C>(&end, low)));
        let low = match store.low {
            Low::None => [0; 2],
            Low::Both => {
                let error = |low: usize| choice[0][low].1 + choice[1][low].1;
                [i32::from(error(1) < error(0)); 2]
            }
            Low::Each => choice.map(|both| i32::from(both[1].1 < both[0].1)),
        };
        let ends = [0, 1].map(|e| choice[e][low[e] as usize].0);
        let (steps, error) = steps::<C>(
            x,
            inside,
            [0, 1].map(|e| ends[e].map(|v| store.byte(v, low[e]))),
            store,
        );
        Self {
            ends,
            low,
            steps,
            error,
        }
    }

    /// The colours at the ends that give the least error for the steps of the texels.
    fn refit<const C: usize>(
        &self,
        x: &Texels,
        inside: &[i32; 16],
        store: Store,
    ) -> Option<[[f32; 4]; 2]> {
        let part = 1.0 / store.steps() as f32;
        let mut b = [0.0; 16];
        let mut a = [0.0; 16];
        let (mut aa, mut ab, mut bb) = (0.0, 0.0, 0.0);
        for i in 0..16 {
            let on = inside[i] as f32;
            let t = self.steps[i] as f32 * part;
            b[i] = t * on;
            a[i] = (1.0 - t) * on;
            aa += a[i] * a[i];
            ab += a[i] * b[i];
            bb += b[i] * b[i];
        }
        let det = aa * bb - ab * ab;
        if det < 1e-4 {
            return None;
        }
        let mut ends = [[0.0; 4]; 2];
        for c in 0..C {
            let (mut ax, mut bx) = (0.0, 0.0);
            for i in 0..16 {
                let value = x[c][i] as f32;
                ax += a[i] * value;
                bx += b[i] * value;
            }
            ends[0][c] = ((ax * bb - bx * ab) / det).clamp(0.0, 255.0);
            ends[1][c] = ((bx * aa - ax * ab) / det).clamp(0.0, 255.0);
        }
        Some(ends)
    }

    /// Turn the line around where the step of a texel is in the upper half: the format does
    /// not store the highest bit of this step.
    fn anchored(mut self, texel: usize, store: Store) -> Self {
        if self.steps[texel] > store.steps() / 2 {
            self.ends.swap(0, 1);
            self.low.swap(0, 1);
            self.steps = self.steps.map(|step| store.steps() - step);
        }
        self
    }
}

/// How the values of a set spread: their mean, the way of each texel from it, and the sums of
/// the products of two channels.
struct Spread {
    mean: [f32; 4],
    off: [[f32; 16]; 4],
    products: [[f32; 4]; 4],
}

impl Spread {
    fn new<const C: usize>(x: &Texels, inside: &[i32; 16]) -> Self {
        let count = inside.iter().sum::<i32>().max(1) as f32;
        let mut mean = [0.0; 4];
        let mut off = [[0.0; 16]; 4];
        for c in 0..C {
            let mut sum = 0;
            for i in 0..16 {
                sum += x[c][i] * inside[i];
            }
            mean[c] = sum as f32 / count;
            for i in 0..16 {
                off[c][i] = (x[c][i] as f32 - mean[c]) * inside[i] as f32;
            }
        }
        let mut products = [[0.0; 4]; 4];
        for a in 0..C {
            for b in a..C {
                let mut sum = 0.0;
                for i in 0..16 {
                    sum += off[a][i] * off[b][i];
                }
                products[a][b] = sum;
                products[b][a] = sum;
            }
        }
        Self {
            mean,
            off,
            products,
        }
    }

    /// The direction of the longest line, by the power method, and the share of the spread
    /// that lies beside this line.
    fn axis(&self, channels: [bool; 4]) -> Option<([f32; 4], f32)> {
        let used = |c: usize| if channels[c] { 1.0 } else { 0.0 };
        let mut widest = 0;
        let mut total = 0.0;
        for c in 0..4 {
            let own = self.products[c][c] * used(c);
            total += own;
            if own > self.products[widest][widest] * used(widest) {
                widest = c;
            }
        }
        let mut axis: [f32; 4] = std::array::from_fn(|c| self.products[widest][c] * used(c));
        let mut long = 0.0;
        for _ in 0..4 {
            let most = axis.iter().fold(0.0f32, |most, v| most.max(v.abs()));
            if most < 1e-6 {
                return None;
            }
            let unit = axis.map(|v| v / most);
            axis = [0.0; 4];
            for (row, u) in self.products.iter().zip(unit) {
                for c in 0..4 {
                    axis[c] += row[c] * u;
                }
            }
            let (mut square, mut along) = (0.0, 0.0);
            for c in 0..4 {
                axis[c] *= used(c);
                square += unit[c] * unit[c];
                along += axis[c] * unit[c];
            }
            long = along / square;
        }
        Some((axis, (total - long).max(0.0)))
    }
}

/// The ends of the longest line through the texels of a set.
pub(super) fn longest<const C: usize>(x: &Texels, inside: &[i32; 16]) -> [[f32; 4]; 2] {
    let spread = Spread::new::<C>(x, inside);
    let mean = spread.mean;
    let Some((axis, _)) = spread.axis([true, C > 1, C > 2, C > 3]) else {
        return [mean; 2];
    };
    let mut square = 0.0;
    let mut along = [0.0; 16];
    for c in 0..C {
        square += axis[c] * axis[c];
        for i in 0..16 {
            along[i] += spread.off[c][i] * axis[c];
        }
    }
    if square < 1e-12 {
        return [mean; 2];
    }
    let (mut low, mut high) = (0.0f32, 0.0f32);
    for t in along {
        low = low.min(t);
        high = high.max(t);
    }
    [low, high]
        .map(|t| std::array::from_fn(|c| (mean[c] + axis[c] * (t / square)).clamp(0.0, 255.0)))
}

/// The nearest step of each texel on the line between two bytes for each channel, and the sum
/// of the squared errors as the GPU will show them.
fn steps<const C: usize>(
    x: &Texels,
    inside: &[i32; 16],
    [from, to]: [[i32; 4]; 2],
    store: Store,
) -> ([i32; 16], i32) {
    let most = store.steps() as f32;
    let mut way = [0; 4];
    let mut length = 0;
    let mut along = [0; 16];
    for c in 0..C {
        way[c] = to[c] - from[c];
        length += way[c] * way[c];
        for i in 0..16 {
            along[i] += (x[c][i] - from[c]) * way[c];
        }
    }
    let scale = most / length.max(1) as f32;
    let part = 64.0 / most;
    let mut steps = [0; 16];
    let mut weights = [0; 16];
    for i in 0..16 {
        steps[i] = ((along[i] as f32 * scale).clamp(0.0, most) + 0.5) as i32;
        weights[i] = (steps[i] as f32 * part + 0.5) as i32;
    }
    let mut error = 0;
    for c in 0..C {
        for i in 0..16 {
            let miss = from[c] + ((way[c] * weights[i] + 32) >> 6) - x[c][i];
            error += miss * miss * inside[i];
        }
    }
    (steps, error)
}

const ALL: [i32; 16] = [1; 16];

/// The best block so far.
struct Best {
    error: i32,
    block: Option<[u8; 16]>,
}

impl Best {
    fn offer(&mut self, error: i32, block: impl FnOnce() -> [u8; 16]) {
        if error < self.error {
            *self = Self {
                error,
                block: Some(block()),
            };
        }
    }

    fn fine(&self) -> bool {
        self.error <= FINE
    }
}

/// `alpha` tells that the alpha of the image counts. Without it a texel can get 254.
pub(super) fn encode(x: &Texels, alpha: bool) -> [u8; 16] {
    if x.iter()
        .all(|channel| channel.iter().all(|v| *v == channel[0]))
    {
        return solid(x.map(|channel| channel[0]));
    }
    let line = if alpha {
        Line::fit::<4>(x, &ALL, MODE_6)
    } else {
        let mut line = Line::fit::<3>(x, &ALL, MODE_6);
        line.ends[0][3] = 127;
        line.ends[1][3] = 127;
        line
    };
    let mut best = Best {
        error: line.error,
        block: None,
    };
    if !best.fine() {
        // Begin with the way that leaves the least spread beside its lines.
        let clear = alpha && x[3].iter().any(|v| *v != 255);
        let (turn, single) = turn(x, clear);
        let (sets, pair) = if clear {
            divisions::<4>(x)
        } else {
            divisions::<3>(x)
        };
        let two = |best: &mut Best| {
            if clear {
                two_lines::<4>(x, sets, &[(MODE_7, 7)], best);
            } else {
                two_lines::<3>(x, sets, &[(MODE_3, 3), (MODE_1, 1)], best);
            }
        };
        if pair < single {
            two(&mut best);
            if !best.fine() {
                apart(x, turn, &mut best);
            }
        } else {
            apart(x, turn, &mut best);
            if !best.fine() {
                two(&mut best);
            }
        }
    }
    best.block.unwrap_or_else(|| one_line(&line))
}

/// The channel to set apart: 0 for alpha, or 1 to 3 for a colour. Also the spread of the other
/// three beside their line.
fn turn(x: &Texels, clear: bool) -> (usize, f32) {
    let spread = Spread::new::<4>(x, &ALL);
    let mut best = (0, f32::INFINITY);
    for turn in usize::from(!clear)..4 {
        let alone = (turn + 3) % 4;
        let others = std::array::from_fn(|c| c != alone);
        let left = spread.axis(others).map_or(0.0, |(_, left)| left);
        if left < best.1 {
            best = (turn, left);
        }
    }
    best
}

/// A block of a single colour, without an error. Between two ends of 7 bits, the second of four
/// steps gives each byte.
fn solid(color: [i32; 4]) -> [u8; 16] {
    let mut bits = Bits::default();
    bits.put(1 << 5, 6);
    bits.put(0, 2);
    for value in &color[..3] {
        let store = Store::plain(7, 2);
        let mut found = (i32::MAX, 0, 0);
        // The ends lie near the value.
        for a in (value / 2 - 2).max(0)..=(value / 2 + 2).min(127) {
            for b in (value / 2 - 2).max(0)..=(value / 2 + 2).min(127) {
                let [from, to] = [a, b].map(|v| store.byte(v, 0));
                let miss = (from + (((to - from) * 21 + 32) >> 6) - value).abs();
                if miss < found.0 {
                    found = (miss, a, b);
                }
            }
        }
        bits.put(found.1 as u32, 7);
        bits.put(found.2 as u32, 7);
    }
    bits.put(color[3] as u32, 8);
    bits.put(color[3] as u32, 8);
    // The step 1 for each texel of the colour. The first one has a single bit.
    bits.put(1, 1);
    for _ in 1..16 {
        bits.put(1, 2);
    }
    bits.put(0, 31);
    bits.block()
}

fn one_line(line: &Line) -> [u8; 16] {
    let line = line.anchored(0, MODE_6);
    let mut bits = Bits::default();
    bits.put(1 << 6, 7);
    for c in 0..4 {
        for end in &line.ends {
            bits.put(end[c] as u32, 7);
        }
    }
    for low in line.low {
        bits.put(low as u32, 1);
    }
    put_steps(&mut bits, &line.steps, 4, &[0]);
    bits.block()
}

/// Write the steps of all texels. The step of an anchor has one bit less.
fn put_steps(bits: &mut Bits, steps: &[i32; 16], size: u32, anchors: &[usize]) {
    for (i, step) in steps.iter().enumerate() {
        let short = u32::from(anchors.contains(&i));
        bits.put(*step as u32, size - short);
    }
}

/// Offers blocks with the texels in two sets, each with a line of its own.
fn two_lines<const C: usize>(
    x: &Texels,
    sets: [usize; 2],
    modes: &[(Store, u32)],
    best: &mut Best,
) {
    for set in sets {
        let second: [i32; 16] = std::array::from_fn(|i| i32::from(SETS[set] >> i & 1));
        let first = second.map(|on| 1 - on);
        for &(store, mode) in modes {
            if best.fine() {
                return;
            }
            let lines = [&first, &second].map(|inside| Line::fit::<C>(x, inside, store));
            best.offer(lines[0].error + lines[1].error, || {
                let anchor = usize::from(ANCHORS[set]);
                let lines = [
                    lines[0].anchored(0, store),
                    lines[1].anchored(anchor, store),
                ];
                let mut bits = Bits::default();
                bits.put(1 << mode, mode + 1);
                bits.put(set as u32, 6);
                for c in 0..C {
                    for end in lines.iter().flat_map(|line| &line.ends) {
                        bits.put(end[c] as u32, store.bits);
                    }
                }
                for line in &lines {
                    let count = if store.low == Low::Both { 1 } else { 2 };
                    for low in &line.low[..count] {
                        bits.put(*low as u32, 1);
                    }
                }
                let steps = std::array::from_fn(|i| lines[second[i] as usize].steps[i]);
                put_steps(&mut bits, &steps, store.step, &[0, anchor]);
                bits.block()
            });
        }
    }
}

/// The two most promising divisions of the texels into two sets: those with the least spread
/// beside a line through each set. Also this spread for the first one.
fn divisions<const C: usize>(x: &Texels) -> ([usize; 2], f32) {
    // The sums over the second set of each division: the texels, their values, and the
    // products of two values.
    const TERMS: usize = 15;
    let mut terms = [[0.0f32; 16]; TERMS];
    let mut mean = [0.0; 4];
    for c in 0..C {
        mean[c] = x[c].iter().sum::<i32>() as f32 / 16.0;
    }
    terms[0] = [1.0; 16];
    let mut used = 1;
    for c in 0..C {
        for i in 0..16 {
            terms[used][i] = x[c][i] as f32 - mean[c];
        }
        used += 1;
    }
    for a in 0..C {
        for b in a..C {
            for i in 0..16 {
                terms[used][i] = terms[1 + a][i] * terms[1 + b][i];
            }
            used += 1;
        }
    }
    let mut sums = [[0.0f32; 64]; TERMS];
    let mut whole = [0.0f32; TERMS];
    for t in 0..used {
        for i in 0..16 {
            let value = terms[t][i];
            whole[t] += value;
            for (sum, on) in sums[t].iter_mut().zip(&INSIDE[i]) {
                *sum += value * on;
            }
        }
    }
    let mut left = [0.0f32; 64];
    for second in [false, true] {
        let mut part = [[0.0f32; 64]; TERMS];
        for t in 0..used {
            for d in 0..64 {
                part[t][d] = if second {
                    sums[t][d]
                } else {
                    whole[t] - sums[t][d]
                };
            }
        }
        beside::<C>(&part, &mut left);
    }
    let mut best = [(f32::INFINITY, 0); 2];
    for (d, &left) in left.iter().enumerate() {
        if left < best[0].0 {
            best = [(left, d), best[0]];
        } else if left < best[1].0 {
            best[1] = (left, d);
        }
    }
    (best.map(|b| b.1), best[0].0)
}

/// For each texel, the divisions that have it in the second set.
static INSIDE: [[f32; 64]; 16] = {
    let mut inside = [[0.0; 64]; 16];
    let mut i = 0;
    while i < 16 {
        let mut d = 0;
        while d < 64 {
            if SETS[d] >> i & 1 == 1 {
                inside[i][d] = 1.0;
            }
            d += 1;
        }
        i += 1;
    }
    inside
};

/// Add the spread of a set beside its longest line, for all 64 divisions at the same time.
fn beside<const C: usize>(part: &[[f32; 64]; 15], left: &mut [f32; 64]) {
    let mut spread = [[[0.0f32; 64]; 4]; 4];
    let mut term = 1 + C;
    let mut total = [0.0f32; 64];
    for a in 0..C {
        for b in a..C {
            for d in 0..64 {
                spread[a][b][d] =
                    part[term][d] - part[1 + a][d] * part[1 + b][d] / part[0][d].max(1.0);
            }
            spread[b][a] = spread[a][b];
            if a == b {
                for d in 0..64 {
                    total[d] += spread[a][a][d];
                }
            }
            term += 1;
        }
    }
    // The length of the longest line, by three steps of the power method.
    let mut axis = [[0.0f32; 64]; 4];
    for c in 0..C {
        for row in &spread[..C] {
            for d in 0..64 {
                axis[c][d] += row[c][d];
            }
        }
    }
    let mut long = [0.0f32; 64];
    for _ in 0..3 {
        let mut most = [1e-6f32; 64];
        for a in &axis[..C] {
            for d in 0..64 {
                most[d] = most[d].max(a[d].abs());
            }
        }
        let mut next = [[0.0f32; 64]; 4];
        let mut square = [1e-9f32; 64];
        for a in &mut axis[..C] {
            for d in 0..64 {
                a[d] /= most[d];
                square[d] += a[d] * a[d];
            }
        }
        long = [0.0; 64];
        for a in 0..C {
            for b in 0..C {
                for d in 0..64 {
                    next[a][d] += spread[a][b][d] * axis[b][d];
                }
            }
            for d in 0..64 {
                long[d] += next[a][d] * axis[a][d] / square[d];
            }
        }
        axis = next;
    }
    for d in 0..64 {
        left[d] += (total[d] - long[d]).max(0.0);
    }
}

/// Offers blocks with one channel apart from the other three. `turn` selects the channel:
/// alpha, or red, green or blue, which then changes places with alpha.
fn apart(x: &Texels, turn: usize, best: &mut Best) {
    let mut x = *x;
    if turn > 0 {
        x.swap(turn - 1, 3);
    }
    let single = [x[3], [0; 16], [0; 16], [0; 16]];
    for (colors, singles, mode, order) in [
        (Store::plain(7, 2), Store::plain(8, 2), 5, 0),
        (Store::plain(5, 3), Store::plain(6, 2), 4, 1),
        (Store::plain(5, 2), Store::plain(6, 3), 4, 0),
    ] {
        if best.fine() {
            return;
        }
        let color = Line::fit::<3>(&x, &ALL, colors);
        let value = Line::fit::<1>(&single, &ALL, singles);
        best.offer(color.error + value.error, || {
            let color = color.anchored(0, colors);
            let value = value.anchored(0, singles);
            let mut bits = Bits::default();
            bits.put(1 << mode, mode + 1);
            bits.put(turn as u32, 2);
            if mode == 4 {
                bits.put(order, 1);
            }
            for c in 0..3 {
                for end in &color.ends {
                    bits.put(end[c] as u32, colors.bits);
                }
            }
            for end in &value.ends {
                bits.put(end[0] as u32, singles.bits);
            }
            let color = (&color.steps, colors.step);
            let value = (&value.steps, singles.step);
            // Mode 4 stores the smaller steps first.
            let lists = if order == 1 {
                [value, color]
            } else {
                [color, value]
            };
            for (list, size) in lists {
                put_steps(&mut bits, list, size, &[0]);
            }
            bits.block()
        });
    }
}

/// Read a block in one of the modes that [`encode`] writes. Other modes give black.
pub(super) fn decode(block: &[u8; 16]) -> Texels {
    let mut fields = Fields::new(block);
    let mut mode = 0;
    while mode < 8 && fields.take(1) == 0 {
        mode += 1;
    }
    let two = |store| (store, store, 2);
    // How the colour and the alpha are stored, and the number of lines.
    let (color, alpha, lines) = match mode {
        1 => two(MODE_1),
        3 => two(MODE_3),
        4 => (Store::plain(5, 2), Store::plain(6, 3), 1),
        5 => (Store::plain(7, 2), Store::plain(8, 2), 1),
        6 => (MODE_6, MODE_6, 1),
        7 => two(MODE_7),
        _ => return [[0; 16]; 4],
    };
    let set = if lines == 2 {
        fields.take(6) as usize
    } else {
        0
    };
    let turn = if mode == 4 || mode == 5 {
        fields.take(2)
    } else {
        0
    };
    let swapped = mode == 4 && fields.take(1) == 1;
    let mut ends = [[0; 4]; 4];
    for c in 0..4 {
        let bits = match c {
            3 if mode < 4 => break,
            3 => alpha.bits,
            _ => color.bits,
        };
        for end in &mut ends[..2 * lines] {
            end[c] = fields.take(bits);
        }
    }
    let mut low = [0; 4];
    match color.low {
        Low::None => {}
        Low::Both => {
            for line in 0..lines {
                low[2 * line] = fields.take(1);
                low[2 * line + 1] = low[2 * line];
            }
        }
        Low::Each => {
            for low in &mut low[..2 * lines] {
                *low = fields.take(1);
            }
        }
    }
    for (end, low) in ends.iter_mut().zip(low) {
        let [red, green, blue, a] = end;
        for value in [red, green, blue] {
            *value = color.byte(*value, low);
        }
        *a = if mode < 4 { 255 } else { alpha.byte(*a, low) };
    }
    let second = |i: usize| lines == 2 && SETS[set] >> i & 1 == 1;
    let mut read = |size: u32| -> [i32; 16] {
        std::array::from_fn(|i| {
            let anchor = i == 0 || lines == 2 && i == usize::from(ANCHORS[set]);
            let step = fields.take(size - u32::from(anchor));
            let most = ((1 << size) - 1) as f32;
            (step as f32 * (64.0 / most) + 0.5) as i32
        })
    };
    let first = read(color.step);
    let other = if mode == 4 || mode == 5 {
        read(alpha.step)
    } else {
        first
    };
    let [of_color, of_alpha] = if swapped {
        [other, first]
    } else {
        [first, other]
    };
    let mut texels: Texels = std::array::from_fn(|c| {
        let weights = if c == 3 { &of_alpha } else { &of_color };
        std::array::from_fn(|i| {
            let line = 2 * usize::from(second(i));
            let (from, to) = (ends[line][c], ends[line + 1][c]);
            from + (((to - from) * weights[i] + 32) >> 6)
        })
    });
    if turn > 0 {
        texels.swap(turn as usize - 1, 3);
    }
    texels
}

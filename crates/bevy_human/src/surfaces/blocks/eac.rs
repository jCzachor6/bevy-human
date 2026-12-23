//! EAC R11: 8 bytes for 16 values of one channel, on GPUs that have no BC4. RG11 is a pair of
//! these blocks.
//!
//! A block has a base value, and for each texel one of eight changes to it. The changes come
//! from one of 16 tables, with a factor.

const TABLES: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

/// The greatest value of 11 bits.
const MOST: i32 = 2047;

fn value(base: i32, factor: i32, change: i32) -> i32 {
    // The factor 0 stands for an eighth.
    let change = if factor == 0 {
        change
    } else {
        change * factor * 8
    };
    (base * 8 + 4 + change).clamp(0, MOST)
}

pub(super) fn encode(values: &[i32; 16]) -> [u8; 8] {
    let x = values.map(|v| (v * MOST + 127) / 255);
    let (low, high) = x.iter().fold((MOST, 0), |(l, h), v| (l.min(*v), h.max(*v)));
    let mut best = (i32::MAX, 0, 0, 0);
    for (t, table) in TABLES.iter().enumerate() {
        let (least, most) = (table[3], table[7]);
        let factor = (high - low) / ((most - least) * 8);
        for factor in factor..=(factor + 1).min(15) {
            let scale = if factor == 0 { 1 } else { factor * 8 };
            // The middle of the changes is not 0.
            let base = ((high + low - (most + least) * scale) / 16).clamp(0, 255);
            let mut error = 0;
            for x in x {
                let mut near = i32::MAX;
                for change in table {
                    near = near.min((value(base, factor, *change) - x).abs());
                }
                error += near * near;
            }
            if error < best.0 {
                best = (error, t, factor, base);
            }
        }
    }
    let (_, t, factor, base) = best;
    let mut bits = (base as u64) << 56 | (factor as u64) << 52 | (t as u64) << 48;
    for i in 0..16 {
        // The texels follow each other down the columns.
        let x = x[i % 4 * 4 + i / 4];
        let miss = |code: &usize| (value(base, factor, TABLES[t][*code]) - x).abs();
        let code = (0..8).min_by_key(miss).unwrap_or(0);
        bits |= (code as u64) << (45 - 3 * i);
    }
    bits.to_be_bytes()
}

pub(super) fn decode(block: &[u8; 8]) -> [i32; 16] {
    let bits = u64::from_be_bytes(*block);
    let table = &TABLES[(bits >> 48 & 15) as usize];
    let (base, factor) = ((bits >> 56) as i32, (bits >> 52 & 15) as i32);
    std::array::from_fn(|k| {
        let i = k % 4 * 4 + k / 4;
        let change = table[(bits >> (45 - 3 * i) & 7) as usize];
        (value(base, factor, change) * 255 + MOST / 2) / MOST
    })
}

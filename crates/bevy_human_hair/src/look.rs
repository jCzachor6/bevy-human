//! The colour of the hair. The atlas holds neutral fibers; the material gives them the
//! pigment of the recipe, a gradient from the root to the tip and the gray fibers.
//! Neither the geometry nor the atlas depends on the colour, so a recolour keeps both.
use crate::{
    HairSpec,
    maps::{FiberImages, gray_share, linear_to_srgb, srgb_to_linear},
};
use human_core::{
    ContentDigest,
    face::{FaceKind, parse_color},
    recipe::{Face, FaceInput},
};

/// The hair colours of the brows (`assets/ips/eyebrows.ips`): the two ends of each
/// range as sRGB, and the weight of each range.
const FAMILIES: [([u8; 3], [u8; 3], u32); 4] = [
    ([0x17, 0x10, 0x0c], [0x2a, 0x1c, 0x14], 45),
    ([0x2e, 0x1f, 0x14], [0x54, 0x38, 0x1f], 35),
    ([0x5a, 0x41, 0x28], [0x8a, 0x6a, 0x44], 14),
    ([0x6f, 0x6a, 0x66], [0x9a, 0x95, 0x90], 6),
];

/// The colour of a gray fiber, as sRGB.
const GRAY: [u8; 3] = [0xc9, 0xc6, 0xc0];

/// How the material colours the fibers of one recipe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HairLook {
    /// The mean colour of the fibers halfway along the hair, linear RGB.
    pub pigment: [f32; 3],
    /// The colour of a gray fiber, linear RGB.
    pub gray_pigment: [f32; 3],
    /// The share of gray fibers, from 0 to 1.
    pub gray: f32,
}

impl HairLook {
    /// The look of the hair of a recipe. Without a tint the hair takes the colour of the
    /// brows: their tint when the recipe gives one, otherwise a colour of the brow
    /// palette rolled from the seed of the brows. Nothing here changes the brows or the
    /// lashes.
    pub fn new(spec: &HairSpec, face: &Face) -> Self {
        let tint = spec.tint.unwrap_or_else(|| default_tint(face));
        Self {
            pigment: tint.map(|c| srgb_to_linear(f32::from(c) / 255.0)),
            gray_pigment: GRAY.map(|c| srgb_to_linear(f32::from(c) / 255.0)),
            gray: spec.gray.clamp(0.0, 1.0),
        }
    }

    /// The luminance of the pigment.
    pub fn luminance(&self) -> f32 {
        let [r, g, b] = self.pigment;
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// The exponent of the variation between fibers: dark hair keeps its variation by
    /// spreading the luminance of the atlas further.
    pub fn contrast(&self) -> f32 {
        1.0 + 0.9 * (1.0 - (self.luminance() / 0.12).min(1.0))
    }

    /// The linear colour of fibers at a row of their tile, from 0 at the root to 1 at the
    /// tip. `lum` is the luminance of the atlas over its mean, and `gray` the share of gray
    /// fibers there. The shader of the hair material makes the same colour.
    pub fn albedo(&self, lum: f32, row: f32, gray: f32) -> [f32; 3] {
        let smooth = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let gradient =
            lerp(0.88, 1.0, smooth(0.0, 0.35, row)) * lerp(1.0, 1.08, smooth(0.6, 1.0, row));
        let lum = lum.max(1e-4);
        std::array::from_fn(|c| {
            let dyed = self.pigment[c] * lum.powf(self.contrast()) * gradient;
            let grayed = self.gray_pigment[c] * lum * lerp(0.92, 1.0, row);
            lerp(dyed, grayed, gray).min(0.8)
        })
    }

    /// The colour of the whole atlas as sRGB with the coverage in alpha, for files that
    /// keep the colour in a texture, such as glTF.
    pub fn paint(&self, images: &FiberImages) -> Vec<u8> {
        let (width, height) = images.atlas_size();
        let (w, h) = (width as usize, height as usize);
        let color = images.unpack(&images.color);
        let surface = images.unpack(&images.surface);
        let mut rows = vec![0.5f32; w * h];
        for &[x, y, tw, th] in images.tiles() {
            for ty in 0..th as usize {
                for tx in 0..tw as usize {
                    rows[(y as usize + ty) * w + x as usize + tx] = ty as f32 / th as f32;
                }
            }
        }
        let mean = images.mean().max(1e-4);
        let mut pixels = Vec::with_capacity(w * h * 4);
        let texels = color.as_chunks::<4>().0.iter();
        for (i, (texel, surface)) in texels.zip(surface.as_chunks::<4>().0).enumerate() {
            let [r, g, b] = [0, 1, 2].map(|c| srgb_to_linear(f32::from(texel[c]) / 255.0));
            let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / mean;
            let [rank, spread] = [surface[2], surface[3]].map(|v| f32::from(v) / 255.0);
            let albedo = self.albedo(lum, rows[i], gray_share(rank, spread, self.gray));
            pixels.extend(albedo.map(|v| (linear_to_srgb(v) * 255.0).round() as u8));
            pixels.push(texel[3]);
        }
        pixels
    }

    /// The identity of the look, for caches of materials.
    pub fn key(&self) -> ContentDigest {
        let mut bytes = Vec::with_capacity(28);
        for v in self
            .pigment
            .iter()
            .chain(&self.gray_pigment)
            .chain([&self.gray])
        {
            bytes.extend(v.to_le_bytes());
        }
        ContentDigest::of(&bytes)
    }
}

/// The colour of untinted hair, as sRGB: the tint of the brows, or a colour of the brow
/// palette rolled from the seed of the brows.
pub fn default_tint(face: &Face) -> [u8; 3] {
    let brows = FaceKind::Eyebrows;
    if let Some(FaceInput::Color(text)) = brows.part(face).inputs.get("tint")
        && let Some(color) = parse_color(text)
    {
        return color;
    }
    let seed = brows.seed(face);
    let total: u32 = FAMILIES.iter().map(|f| f.2).sum();
    let mut pick = (mix(seed ^ 0x4841_4952) % total as u64) as u32;
    let (low, high, _) = FAMILIES
        .iter()
        .find(|(.., weight)| {
            let found = pick < *weight;
            pick = pick.saturating_sub(*weight);
            found
        })
        .copied()
        .unwrap_or(FAMILIES[0]);
    let t = (mix(seed ^ 0x5348_4144) % 1024) as f32 / 1023.0;
    std::array::from_fn(|c| {
        (f32::from(low[c]) + (f32::from(high[c]) - f32::from(low[c])) * t).round() as u8
    })
}

/// A well mixed 64-bit value of a seed.
fn mix(seed: u32) -> u64 {
    let mut x = u64::from(seed).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::recipe::HairStyle;

    fn spec(tint: Option<[u8; 3]>, gray: f32) -> HairSpec {
        HairSpec {
            style: HairStyle::LooseWaves,
            seed: 7,
            length: 1.0,
            density: 1.0,
            curl: 0.35,
            tint,
            gray,
            motion: false,
        }
    }

    #[test]
    fn the_painted_colour_follows_the_look() {
        let images = FiberImages::new(&crate::maps::tests::lock());
        let dark = HairLook::new(&spec(Some([0x1c, 0x14, 0x10]), 0.0), &Face::default());
        let blond = HairLook::new(&spec(Some([0xc8, 0xa3, 0x6e]), 0.0), &Face::default());
        let gray = HairLook::new(&spec(Some([0x1c, 0x14, 0x10]), 1.0), &Face::default());
        let mean = |look: &HairLook| {
            let pixels = look.paint(&images);
            let covered = pixels.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128);
            let (sum, n) = covered.fold((0u64, 0u64), |(s, n), p| (s + u64::from(p[1]), n + 1));
            sum as f64 / n as f64
        };
        let (dark, blond, gray) = (mean(&dark), mean(&blond), mean(&gray));
        assert!(
            dark < 40.0 && blond > 120.0 && gray > 150.0,
            "{dark} {blond} {gray}"
        );
        // Dark hair keeps more of the variation of the atlas than its tint alone.
        let look = HairLook::new(&spec(Some([0x1c, 0x14, 0x10]), 0.0), &Face::default());
        assert!(look.contrast() > 1.5);
        let low = look.albedo(0.6, 0.5, 0.0)[0];
        let high = look.albedo(1.4, 0.5, 0.0)[0];
        assert!(high / low > (1.4f32 / 0.6).powf(1.5));
        // Light hair stays below the white point.
        let white = HairLook::new(&spec(Some([255, 255, 255]), 0.0), &Face::default());
        assert!(white.albedo(2.0, 1.0, 0.0).iter().all(|&v| v <= 0.8));
    }

    #[test]
    fn a_tint_gives_the_pigment_in_linear_light() {
        let look = HairLook::new(&spec(Some([255, 188, 0]), 0.25), &Face::default());
        assert_eq!(look.pigment[0], 1.0);
        assert!((look.pigment[1] - 0.5).abs() < 0.01);
        assert_eq!(look.pigment[2], 0.0);
        assert_eq!(look.gray, 0.25);
        assert_ne!(
            look.key(),
            HairLook::new(&spec(None, 0.25), &Face::default()).key()
        );
    }

    #[test]
    fn untinted_hair_follows_the_brows() {
        let mut face = Face {
            seed: 1289981416,
            ..Face::default()
        };
        let rolled = default_tint(&face);
        assert_eq!(rolled, default_tint(&face), "repeatable");
        assert!(
            FAMILIES
                .iter()
                .any(|(low, high, _)| (0..3).all(|c| (low[c]..=high[c]).contains(&rolled[c]))),
            "{rolled:?} is a brow colour"
        );
        // The hair seed does not change the family; the brow seed does.
        let other = HairLook::new(&spec(None, 0.0), &face);
        assert_eq!(
            other,
            HairLook::new(
                &HairSpec {
                    seed: 8,
                    ..spec(None, 0.0)
                },
                &face
            )
        );
        let families = (0..64)
            .map(|seed| {
                default_tint(&Face {
                    seed,
                    ..Face::default()
                })
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert!(families.len() > 32, "the seed rolls varied colours");
        // An explicit brow tint wins, and the brows keep their inputs.
        face.eyebrows
            .inputs
            .insert("tint".into(), FaceInput::Color("#A06030".into()));
        assert_eq!(default_tint(&face), [0xa0, 0x60, 0x30]);
        assert_eq!(face.eyebrows.inputs.len(), 1);
    }
}

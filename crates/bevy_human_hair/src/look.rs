//! The colour of the hair. The atlas holds neutral fibers; the material gives them the
//! pigment of the recipe, dark roots, light ends and the gray fibers.
//! Neither the geometry nor the atlas depends on the colour, so a recolour keeps both.
use crate::{
    HairKind, HairSpec,
    maps::{FiberImages, gray_share, linear_to_srgb, srgb_to_linear},
    strips::smooth,
};
use human_core::ContentDigest;

/// The colour of a gray fiber as sRGB: silver between dark hair, and nearly white on a head
/// that has turned white.
const SILVER: [u8; 3] = [0x86, 0x82, 0x7d];
const WHITE: [u8; 3] = [0xc9, 0xc6, 0xc0];

/// The width of a single hair as it is drawn, in meters. A few single hairs lie over the locks of
/// the scalp, and they have to show. A beard is made of them, so they are as thin as real ones.
pub fn strand_width(kind: HairKind) -> f32 {
    match kind {
        HairKind::Scalp => 0.00024,
        HairKind::Beard => 0.00018,
    }
}

/// How the material colours the fibers of one recipe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HairLook {
    /// The mean colour of the fibers halfway along the hair, linear RGB.
    pub pigment: [f32; 3],
    /// The colour of a gray fiber, linear RGB.
    pub gray_pigment: [f32; 3],
    /// The share of gray fibers, from 0 to 1.
    pub gray: f32,
    /// The width of a single hair in meters: [`strand_width`].
    pub strand: f32,
}

impl HairLook {
    /// The look of the hair of a recipe.
    pub fn new(spec: &HairSpec) -> Self {
        let linear = |color: [u8; 3]| color.map(|c| srgb_to_linear(f32::from(c) / 255.0));
        let (silver, white) = (linear(SILVER), linear(WHITE));
        let turned = ((spec.gray - 0.6) / 0.4).clamp(0.0, 1.0);
        let turned = turned * turned * (3.0 - 2.0 * turned);
        // The gray hairs of a beard are white from the start.
        let turned = match spec.style.kind() {
            HairKind::Scalp => turned,
            HairKind::Beard => turned.max(0.75),
        };
        Self {
            pigment: linear(spec.tint),
            gray_pigment: std::array::from_fn(|c| silver[c] + (white[c] - silver[c]) * turned),
            gray: spec.gray.clamp(0.0, 1.0),
            strand: strand_width(spec.style.kind()),
        }
    }

    /// The luminance of the pigment.
    pub fn luminance(&self) -> f32 {
        let [r, g, b] = self.pigment;
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// The exponent of the variation between fibers. It is soft, because the locks differ more
    /// than the fibers in them. Dark hair keeps its variation by spreading the luminance of the
    /// atlas further.
    pub fn contrast(&self) -> f32 {
        0.65 + 0.6 * (1.0 - (self.luminance() / 0.12).min(1.0))
    }

    /// The linear colour of the fibers of a hair of `length` meters at a row of their tile, from 0
    /// at the root to 1 at the tip. `lum` is the luminance of the atlas over its mean, and `gray`
    /// the share of gray fibers there. The shader of the hair material makes the same colour, and
    /// lets it vary from lock to lock.
    pub fn albedo(&self, lum: f32, row: f32, length: f32, gray: f32) -> [f32; 3] {
        let lum = lum.max(1e-4);
        let more = lum.powf(self.contrast()) * grown(row * length, length);
        let dyed = pigmented(self.pigment, more);
        std::array::from_fn(|c| {
            let grayed = self.gray_pigment[c] * lum * lerp(0.92, 1.0, row);
            lerp(dyed[c], grayed, gray).min(0.8)
        })
    }

    /// The colour of the whole atlas as sRGB with the coverage in alpha, for files that
    /// keep the colour in a texture, such as glTF. All strips share it, so it has the roots and
    /// the ends of hair of a middle length.
    pub fn paint(&self, images: &FiberImages) -> Vec<u8> {
        let (width, height) = images.atlas_size();
        let (w, h) = (width as usize, height as usize);
        let fibers = images.unpack(&images.fibers);
        let flow = images.unpack(&images.flow);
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
        let texels = fibers.as_chunks::<4>().0.iter();
        for (i, (fiber, flow)) in texels.zip(flow.as_chunks::<4>().0).enumerate() {
            let [tone, _, rank, _] = fiber.map(|v| f32::from(v) / 255.0);
            let spread = f32::from(flow[2]) / 255.0;
            let lum = tone * tone / mean;
            let gray = gray_share(rank, spread, self.gray);
            let albedo = self.albedo(lum, rows[i], 0.25, gray);
            pixels.extend(albedo.map(|v| (linear_to_srgb(v) * 255.0).round() as u8));
            pixels.push(fiber[3]);
        }
        pixels
    }

    /// The identity of the look, for caches of materials.
    pub fn key(&self) -> ContentDigest {
        let mut bytes = Vec::with_capacity(32);
        for v in self
            .pigment
            .iter()
            .chain(&self.gray_pigment)
            .chain([&self.gray, &self.strand])
        {
            bytes.extend(v.to_le_bytes());
        }
        ContentDigest::of(&bytes)
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How much lighter than the mean a hair of `length` meters is at a distance from its root: new
/// hair is dark, and sun and wear bleach the ends of long hair.
fn grown(arc: f32, length: f32) -> f32 {
    let long = smooth(0.03, 0.15, length);
    let (root, middle) = (lerp(0.85, 0.45, long), lerp(1.02, 0.9, long));
    let reach = (0.4 * length).min(0.06);
    lerp(root, middle, smooth(0.0, reach, arc)) * lerp(1.0, 1.42, smooth(0.04, 0.28, arc))
}

/// The colour of a fiber that is `more` times as bright as the mean one. Pigment takes light by
/// its amount: more of the same pigment is darker and richer, less of it lighter and paler.
fn pigmented(base: [f32; 3], more: f32) -> [f32; 3] {
    let [r, g, b] = base;
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let amount = 1.0 + more.max(1e-4).ln() / luminance.clamp(1e-3, 0.35).ln();
    base.map(|c| c.powf(amount.clamp(0.4, 2.5)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HairStyle, Style};

    fn spec(tint: [u8; 3], gray: f32) -> HairSpec {
        HairSpec {
            style: Style::Hair(HairStyle::LooseWaves),
            seed: 7,
            length: 1.0,
            density: 1.0,
            curl: 0.35,
            temples: 0.2,
            tint,
            gray,
            motion: false,
        }
    }

    #[test]
    fn the_painted_colour_follows_the_look() {
        let images = FiberImages::new(&crate::maps::tests::lock());
        let dark = HairLook::new(&spec([0x1c, 0x14, 0x10], 0.0));
        let blond = HairLook::new(&spec([0xc8, 0xa3, 0x6e], 0.0));
        let gray = HairLook::new(&spec([0x1c, 0x14, 0x10], 1.0));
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
        let look = HairLook::new(&spec([0x1c, 0x14, 0x10], 0.0));
        assert!(look.contrast() > 1.1);
        let low = look.albedo(0.6, 0.5, 0.3, 0.0)[0];
        let high = look.albedo(1.4, 0.5, 0.3, 0.0)[0];
        assert!(high / low > (1.4f32 / 0.6).powf(1.0));
        // Light hair stays below the white point.
        let white = HairLook::new(&spec([255, 255, 255], 0.0));
        assert!(white.albedo(2.0, 1.0, 0.3, 0.0).iter().all(|&v| v <= 0.8));
    }

    #[test]
    fn hair_has_dark_roots_and_light_ends_around_its_tint() {
        let red = HairLook::new(&spec([0x7a, 0x35, 0x18], 0.0));
        for length in [0.01, 0.05, 0.12, 0.3, 0.45] {
            let rows = (0..=40).map(|i| i as f32 / 40.0);
            let along = rows.map(|row| red.albedo(1.0, row, length, 0.0));
            let along = along.collect::<Vec<_>>();
            assert!(along.windows(2).all(|w| w[1][0] >= w[0][0] - 1e-6));
            let mean = along.iter().map(|c| c[0]).sum::<f32>() / along.len() as f32;
            let off = mean / red.pigment[0];
            assert!((0.85..1.15).contains(&off), "{length} m: {off}");
        }
        // The roots are richer in colour, the ends paler.
        let share = |row| {
            let [r, g, _] = red.albedo(1.0, row, 0.35, 0.0);
            r / g
        };
        assert!(share(0.0) > 1.4 * share(1.0));
    }

    #[test]
    fn a_tint_gives_the_pigment_in_linear_light() {
        let look = HairLook::new(&spec([255, 188, 0], 0.25));
        assert_eq!(look.pigment[0], 1.0);
        assert!((look.pigment[1] - 0.5).abs() < 0.01);
        assert_eq!(look.pigment[2], 0.0);
        assert_eq!(look.gray, 0.25);
        assert_ne!(look.key(), HairLook::new(&spec([255, 188, 1], 0.25)).key());
    }
}

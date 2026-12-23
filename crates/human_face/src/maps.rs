//! Material maps: images beside the colour image that tell an engine how a surface
//! reflects light and lets it through.

use std::{collections::BTreeSet, sync::Arc};

/// The kind of a material map that a program paints. Each map has the size of the
/// colour image. Its values are linear data: an engine reads them without the sRGB
/// transfer function.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MapKind {
    /// Ambient occlusion in red, green and blue: 0 gets no ambient light, 255 gets all
    /// of it.
    Ao,
    /// Roughness in red, green and blue: 0 is a mirror, 255 is matt.
    Roughness,
    /// The strength of the reflections in red, green and blue: 0 reflects nothing, 255
    /// reflects as a usual surface that is not metal.
    Specular,
    /// A clear coat over the surface in red, green and blue, as a wet film: 0 has no
    /// coat, 255 has a full coat.
    Clearcoat,
    /// The roughness of the coat in red, green and blue: 0 is a mirror, 255 is matt.
    ClearcoatRoughness,
    /// Light that scatters inside, in red, green and blue: 0 scatters none, 255 lets the
    /// light through, as an ear against the light.
    Subsurface,
    /// The thickness under the surface in red, green and blue: 0 is a thin film, 255 is
    /// the full thickness.
    Thickness,
    /// The direction of stretched highlights in red and green, as in a normal image
    /// (x to the right, y up), and their strength in blue.
    Anisotropy,
    /// How deep the pores of the fine relief are, in red, green and blue: 0 has none, 255
    /// has the full depth of the tile (see `skin::relief`).
    Pores,
    /// How deep the fine lines of the skin are, in the same way.
    Furrows,
}

/// Where the value of a kind is in the packed images of `MaterialMaps`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packed {
    /// Ambient occlusion in red, roughness in green, 255 in blue (the metal is the value
    /// of the material), the specular strength in alpha.
    Surface,
    /// The clear coat in red, its roughness in green, 0 in blue, subsurface scattering in
    /// alpha.
    Coat,
    /// The pores in red, the thickness in green, the fine lines in blue. glTF reads the
    /// green alone.
    Thickness,
    /// The direction in red and green, the strength in blue.
    Anisotropy,
}

impl MapKind {
    /// Each kind, in the order of the packed images.
    pub const ALL: [MapKind; 10] = [
        Self::Ao,
        Self::Roughness,
        Self::Specular,
        Self::Clearcoat,
        Self::ClearcoatRoughness,
        Self::Subsurface,
        Self::Thickness,
        Self::Anisotropy,
        Self::Pores,
        Self::Furrows,
    ];

    /// The value of a pixel where a program paints nothing: the value that changes
    /// nothing. No occlusion, matt, the usual reflections, no coat, a matt coat, no
    /// scattering, the full thickness, no stretch, no fine relief.
    pub const fn neutral(self) -> [u8; 4] {
        match self {
            Self::Clearcoat | Self::Subsurface | Self::Pores | Self::Furrows => [0, 0, 0, 255],
            Self::Anisotropy => [128, 128, 0, 255],
            _ => [255, 255, 255, 255],
        }
    }

    /// The packed image of the kind, and its channel there. The anisotropy fills the
    /// red, green and blue of its own image: its channel is 0.
    pub const fn packed(self) -> (Packed, usize) {
        match self {
            Self::Ao => (Packed::Surface, 0),
            Self::Roughness => (Packed::Surface, 1),
            Self::Specular => (Packed::Surface, 3),
            Self::Clearcoat => (Packed::Coat, 0),
            Self::ClearcoatRoughness => (Packed::Coat, 1),
            Self::Subsurface => (Packed::Coat, 3),
            Self::Thickness => (Packed::Thickness, 1),
            Self::Anisotropy => (Packed::Anisotropy, 0),
            Self::Pores => (Packed::Thickness, 0),
            Self::Furrows => (Packed::Thickness, 2),
        }
    }
}

impl Packed {
    /// The pixel of the packed image where no map of its channels was painted: the
    /// neutral value of each channel, and 0 in each channel without a kind.
    pub const fn empty(self) -> [u8; 4] {
        match self {
            Self::Surface => [255, 255, 255, 255],
            Self::Coat => [0, 255, 0, 0],
            Self::Thickness => [0, 255, 0, 255],
            Self::Anisotropy => [128, 128, 0, 255],
        }
    }
}

/// The material maps of one image, packed into the channels that glTF and Bevy read:
/// the occlusion, roughness and specular textures, the clear coat textures, the diffuse
/// transmission texture, the thickness texture and the anisotropy texture. Each image
/// has the size of the colour image, as tight RGBA8 rows from the top. An image is
/// absent when no map of its channels was painted, and a channel without a map holds
/// the neutral value of its kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialMaps {
    /// The kinds that were painted.
    pub kinds: BTreeSet<MapKind>,
    /// See `Packed::Surface`.
    pub surface: Option<Arc<Vec<u8>>>,
    /// See `Packed::Coat`.
    pub coat: Option<Arc<Vec<u8>>>,
    /// See `Packed::Thickness`.
    pub thickness: Option<Arc<Vec<u8>>>,
    /// See `Packed::Anisotropy`.
    pub anisotropy: Option<Arc<Vec<u8>>>,
}

impl MaterialMaps {
    /// Pack the maps of one program run. Each map has `pixels` pixels; a map reads the
    /// red of each pixel, and the anisotropy its red, green and blue.
    pub fn pack(pixels: usize, maps: &[(MapKind, Vec<u8>)]) -> Self {
        let mut packed = Self::default();
        for (kind, rgba) in maps {
            let (image, channel) = kind.packed();
            let target = packed.image_mut(image, pixels);
            if *kind == MapKind::Anisotropy {
                for (to, from) in target
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(rgba.as_chunks::<4>().0)
                {
                    to[..3].copy_from_slice(&from[..3]);
                }
            } else {
                for (to, from) in target
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(rgba.as_chunks::<4>().0)
                {
                    to[channel] = from[0];
                }
            }
            packed.kinds.insert(*kind);
        }
        packed
    }

    /// The packed image, made with its empty pixels when it is absent.
    pub(crate) fn image_mut(&mut self, image: Packed, pixels: usize) -> &mut Vec<u8> {
        let slot = match image {
            Packed::Surface => &mut self.surface,
            Packed::Coat => &mut self.coat,
            Packed::Thickness => &mut self.thickness,
            Packed::Anisotropy => &mut self.anisotropy,
        };
        Arc::make_mut(slot.get_or_insert_with(|| Arc::new(image.empty().repeat(pixels))))
    }

    /// Put a packed image in its place.
    pub(crate) fn set(&mut self, image: Packed, pixels: Vec<u8>) {
        let slot = match image {
            Packed::Surface => &mut self.surface,
            Packed::Coat => &mut self.coat,
            Packed::Thickness => &mut self.thickness,
            Packed::Anisotropy => &mut self.anisotropy,
        };
        *slot = Some(Arc::new(pixels));
    }

    /// The images that are present, with their place.
    pub fn images(&self) -> impl Iterator<Item = (Packed, &Arc<Vec<u8>>)> {
        [
            (Packed::Surface, &self.surface),
            (Packed::Coat, &self.coat),
            (Packed::Thickness, &self.thickness),
            (Packed::Anisotropy, &self.anisotropy),
        ]
        .into_iter()
        .filter_map(|(place, image)| image.as_ref().map(|image| (place, image)))
    }

    /// The memory of the images, in bytes.
    pub fn bytes(&self) -> usize {
        self.images().map(|(_, image)| image.len()).sum()
    }

    /// Whether a map of this kind was painted.
    pub fn has(&self, kind: MapKind) -> bool {
        self.kinds.contains(&kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_own_channel_and_the_empty_pixel_holds_the_neutral_values() {
        let mut places = BTreeSet::new();
        for kind in MapKind::ALL {
            let (image, channel) = kind.packed();
            assert!(places.insert((image as u8, channel)), "{kind:?}");
            if kind != MapKind::Anisotropy {
                assert_eq!(image.empty()[channel], kind.neutral()[0], "{kind:?}");
            } else {
                assert_eq!(image.empty()[..3], kind.neutral()[..3]);
            }
        }
    }

    #[test]
    fn a_map_goes_to_its_channel_and_the_other_channels_stay_neutral() {
        let roughness = [10, 10, 10, 255, 20, 20, 20, 255].to_vec();
        let coat = [200, 200, 200, 255, 0, 0, 0, 255].to_vec();
        let packed = MaterialMaps::pack(
            2,
            &[(MapKind::Roughness, roughness), (MapKind::Clearcoat, coat)],
        );
        assert_eq!(
            packed.kinds,
            BTreeSet::from([MapKind::Roughness, MapKind::Clearcoat])
        );
        assert_eq!(
            packed.surface.as_deref(),
            Some(&vec![255, 10, 255, 255, 255, 20, 255, 255])
        );
        assert_eq!(
            packed.coat.as_deref(),
            Some(&vec![200, 255, 0, 0, 0, 255, 0, 0])
        );
        assert_eq!((packed.thickness, packed.anisotropy), (None, None));
        assert_eq!(MaterialMaps::pack(2, &[]), MaterialMaps::default());
    }
}

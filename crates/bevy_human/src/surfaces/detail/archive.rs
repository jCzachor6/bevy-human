//! CPU source for a live game actor. Store independent lossless mip streams.
//! A crowd draw needs no large textures or handles in Bevy's asset stores.
use super::*;
use crate::surfaces::hair::HairPaint;
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};

/// The levels of one image, the largest first. RGBA8 is packed without loss. Block formats are
/// as small as they get: a level is a copy away from the GPU.
struct ArchivedImage {
    header: Image,
    levels: Vec<Mip>,
}

struct Mip {
    length: usize,
    bytes: Vec<u8>,
}

impl ArchivedImage {
    fn new(mut image: Image) -> HumanResult<Self> {
        let data = image
            .data
            .take()
            .ok_or_else(|| error("missing source pixels"))?;
        let packed = !image.texture_descriptor.format.is_compressed();
        let mut rest = &data[..];
        let mut levels = Vec::new();
        for level in 0..image.texture_descriptor.mip_level_count {
            let (bytes, after) = blocks::level_bytes(&image, level)
                .and_then(|length| rest.split_at_checked(length))
                .ok_or_else(|| error("invalid texture mip chain"))?;
            rest = after;
            levels.push(Mip {
                length: bytes.len(),
                bytes: if packed {
                    compress_to_vec(bytes, 1)
                } else {
                    bytes.to_vec()
                },
            });
        }
        Ok(Self {
            header: image,
            levels,
        })
    }

    /// The levels from the first one that is not larger than a limit, or only that one.
    fn read(&self, limit: Option<u32>, single: bool) -> HumanResult<Image> {
        let mut image = self.header.clone();
        let size = &mut image.texture_descriptor.size;
        let mut first = 0;
        while first + 1 < self.levels.len()
            && limit.is_some_and(|n| size.width.max(size.height) > n)
        {
            first += 1;
            size.width = (size.width / 2).max(1);
            size.height = (size.height / 2).max(1);
        }
        let levels = &self.levels[first..];
        let levels = if single { &levels[..1] } else { levels };
        let mut data = Vec::with_capacity(levels.iter().map(|m| m.length).sum());
        for mip in levels {
            if mip.bytes.len() == mip.length {
                data.extend_from_slice(&mip.bytes);
                continue;
            }
            let pixels = decompress_to_vec_with_limit(&mip.bytes, mip.length)
                .map_err(|_| error("invalid archived texture"))?;
            if pixels.len() != mip.length {
                return Err(error("incomplete archived texture"));
            }
            data.extend(pixels);
        }
        image.texture_descriptor.mip_level_count = levels.len() as u32;
        image.data = Some(data);
        Ok(image)
    }
}

pub(in crate::surfaces) struct Archive {
    pub(super) material: NativeMaterial,
    pub(super) kinds: BTreeSet<MapKind>,
    images: [Option<ArchivedImage>; 7],
    /// The pixels of a hair surface, shared with every other actor of its atlas, and the
    /// blocks of the device. Each level compresses its own images.
    hair: Option<(Arc<bevy_human_hair::FiberImages>, Blocks)>,
    garment: Option<Arc<garment::GarmentPaint>>,
    pub(in crate::surfaces) decode_cost: usize,
}

impl Archive {
    pub(in crate::surfaces) fn new(paint: Paint) -> HumanResult<Self> {
        let mut images = std::array::from_fn(|_| None);
        for (i, image) in paint.images.into_iter().enumerate() {
            if let Some(image) = image {
                images[i] = Some(ArchivedImage::new(image.into_buffer())?);
            }
        }
        Ok(Self {
            material: paint.material,
            kinds: paint.kinds,
            images,
            hair: paint.hair.map(|hair| (hair.atlas().clone(), hair.blocks)),
            garment: paint.garment,
            decode_cost: paint.decode_cost,
        })
    }

    /// The look of a sewn garment with the values of a recipe.
    pub(in crate::surfaces) fn dress(&self, inputs: &GarmentInputs) -> Option<GarmentLook> {
        Some(self.garment.as_ref()?.data.look(inputs))
    }

    pub(super) fn garment(&self) -> Option<&garment::GarmentPaint> {
        self.garment.as_deref()
    }

    pub(super) fn fibers(&self) -> Option<&Arc<bevy_human_hair::FiberImages>> {
        self.hair.as_ref().map(|(atlas, _)| atlas)
    }

    /// The colour at a small size, as RGBA8 pixels.
    pub(super) fn color(&self, limit: u32) -> HumanResult<Option<Image>> {
        let Some(archived) = &self.images[0] else {
            return Ok(None);
        };
        let mut image = archived.read(Some(limit), true)?;
        image.data = Some(blocks::first_level(&image)?);
        image.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
        Ok(Some(image))
    }

    pub(super) fn restore(&self, level: Level, kind: SurfaceKind) -> HumanResult<Paint> {
        if let Some((atlas, blocks)) = &self.hair {
            // Each level leaves out the largest images of the level before it.
            let atlas = match level {
                Level::L0 => atlas.clone(),
                _ => Arc::new(atlas.smaller(level as u32)),
            };
            let hair = HairPaint::new(atlas, *blocks);
            return Ok(Paint {
                material: self.material.clone(),
                kinds: self.kinds.clone(),
                images: std::array::from_fn(|_| None),
                bytes: hair.bytes(),
                decode_cost: self.decode_cost,
                hair: Some(hair),
                garment: None,
            });
        }
        let mut images = std::array::from_fn(|_| None);
        let mut bytes = 0;
        let mut kinds = self.kinds.clone();
        let mut material = self.material.clone();
        let cap = level.map_size().map(|size| match kind {
            SurfaceKind::Body | SurfaceKind::Hm08Body => size,
            SurfaceKind::Garment => size / 2,
            SurfaceKind::Face(FaceKind::Eyebrows | FaceKind::Lashes) => size / 2,
            SurfaceKind::Face(_) => size / 4,
        });
        // The images of a garment hold data that only its own material can read.
        let plain = level >= Level::L2 && self.garment.is_none();
        if plain {
            kinds.retain(|kind| matches!(kind, MapKind::Roughness | MapKind::Ao));
            material.normal_texture = None;
        }
        for (i, archived) in self.images.iter().enumerate() {
            let Some(archived) = archived else {
                continue;
            };
            if plain && (i == 1 || i >= 4) {
                continue;
            }
            let image = archived.read(cap, false)?;
            bytes += image.data.as_ref().map_or(0, Vec::len);
            images[i] = Some(Upload::new(image));
        }
        Ok(Paint {
            material,
            kinds,
            images,
            bytes,
            decode_cost: self.decode_cost,
            hair: None,
            garment: self.garment.clone(),
        })
    }
}

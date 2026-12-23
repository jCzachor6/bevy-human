//! CPU source for a live game actor. Store independent lossless mip streams.
//! A crowd draw needs no large textures or handles in Bevy's asset stores.
use super::*;
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};

struct Mip {
    length: usize,
    bytes: Vec<u8>,
}

struct ArchivedImage {
    header: Image,
    levels: Vec<Mip>,
    authored_mips: u32,
}

impl ArchivedImage {
    fn new(mut image: Image) -> HumanResult<Self> {
        let authored_mips = image.texture_descriptor.mip_level_count;
        let rgba = matches!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm
        );
        if rgba && authored_mips == 1 && image.width().max(image.height()) > 1 {
            let srgb = image.texture_descriptor.format.is_srgb();
            add_mip_levels(&mut image, srgb);
        }
        let data = image
            .data
            .take()
            .ok_or_else(|| error("missing source pixels"))?;
        let mut start = 0;
        let mut levels = Vec::new();
        for mip in 0..image.texture_descriptor.mip_level_count {
            let bytes = if rgba {
                let w = (image.width() >> mip).max(1);
                let h = (image.height() >> mip).max(1);
                (w * h) as usize * 4
            } else {
                data.len()
            };
            let pixels = data
                .get(start..start + bytes)
                .ok_or_else(|| error("invalid texture mip chain"))?;
            levels.push(Mip {
                length: bytes,
                bytes: compress_to_vec(pixels, 1),
            });
            start += bytes;
        }
        Ok(Self {
            header: image,
            levels,
            authored_mips,
        })
    }

    fn read(&self, limit: Option<u32>, base_only: bool) -> HumanResult<Image> {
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
        let end = if base_only {
            first + 1
        } else if limit.is_none() {
            self.authored_mips as usize
        } else {
            self.levels.len()
        };
        let levels = &self.levels[first..end];
        let mut data = Vec::with_capacity(levels.iter().map(|m| m.length).sum());
        for mip in levels {
            let pixels = decompress_to_vec_with_limit(&mip.bytes, mip.length)
                .map_err(|_| error("invalid archived texture"))?;
            if pixels.len() != mip.length {
                return Err(error("incomplete archived texture"));
            }
            data.extend(pixels);
        }
        image.texture_descriptor.mip_level_count = levels.len() as u32;
        image.data = Some(data);
        if let Some(cap) = limit
            && image.width().max(image.height()) > cap
        {
            // High-bit-depth package PNGs have no RGBA8 mip chain. Preserve
            // the original at L0 and downsample a converted copy for display.
            let srgb = image.texture_descriptor.format.is_srgb();
            let sampler = image.sampler.clone();
            let mut converted = image
                .convert(TextureFormat::Rgba8UnormSrgb)
                .ok_or_else(|| error("unsupported reduced texture format"))?;
            if !srgb {
                converted.texture_descriptor.format = TextureFormat::Rgba8Unorm;
            }
            converted.sampler = sampler;
            return Self::new(converted)?.read(limit, base_only);
        }
        Ok(image)
    }
}

pub(in crate::surfaces) struct Archive {
    pub(super) material: NativeMaterial,
    pub(super) kinds: BTreeSet<MapKind>,
    images: [Option<ArchivedImage>; 7],
    /// The fiber images of a hair surface, shared with every other actor of its atlas.
    hair: Option<Arc<bevy_human_hair::FiberImages>>,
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
            hair: paint.hair.map(|hair| hair.atlas().clone()),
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
        self.hair.as_ref()
    }

    pub(super) fn color(&self, limit: u32) -> HumanResult<Option<Image>> {
        self.images[0]
            .as_ref()
            .map(|a| a.read(Some(limit), true))
            .transpose()
    }

    pub(super) fn restore(&self, level: Level, kind: SurfaceKind) -> HumanResult<Paint> {
        if let Some(atlas) = &self.hair {
            // Each level leaves out the largest images of the level before it.
            let atlas = match level {
                Level::L0 => atlas.clone(),
                _ => Arc::new(atlas.smaller(level as u32)),
            };
            return Ok(Paint {
                material: self.material.clone(),
                kinds: self.kinds.clone(),
                images: std::array::from_fn(|_| None),
                bytes: atlas.bytes(),
                decode_cost: self.decode_cost,
                hair: Some(crate::surfaces::hair::HairPaint::new(atlas)),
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
            SurfaceKind::Brows(_) | SurfaceKind::Face(FaceKind::Lashes) => size / 2,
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

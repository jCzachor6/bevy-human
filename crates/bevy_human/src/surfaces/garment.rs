//! The images that sewn garments share, and the look of a garment on one actor. A garment of
//! many actors has one set of images; a dye, wear and dirt change only its material.
use super::*;
use crate::shading::{ClothMaterial, ClothShading, ClothValues};
use bevy::{
    image::{ImageAddressMode, ImageFilterMode, ImageSamplerDescriptor},
    render::render_resource::{TextureViewDescriptor, TextureViewDimension},
};
use human_core::garment::{GarmentLook, GarmentMaterial};

/// A tile or the trims, for all garments of a world.
pub(crate) struct SharedImage {
    upload: Upload<Image>,
    pub bytes: usize,
}

impl SharedImage {
    fn new(image: Image) -> Self {
        Self {
            bytes: image.data.as_ref().map_or(0, Vec::len),
            upload: Upload::new(image),
        }
    }
}

/// The part of a garment paint beside the images of its sheet.
pub(crate) struct GarmentPaint {
    pub data: GarmentMaterial,
    fabrics: Vec<Arc<SharedImage>>,
    trims: [Arc<SharedImage>; 2],
    grime: Arc<SharedImage>,
    crumple: Arc<SharedImage>,
}

impl GarmentPaint {
    pub fn new(
        materials: &Materials<'_>,
        id: &AssetId,
        data: &GarmentMaterial,
        cache: &RenderCache,
    ) -> HumanResult<Self> {
        let package = materials
            .packages
            .iter()
            .find(|p| p.catalog.materials.contains(id))
            .ok_or_else(|| error("material package is absent").with_asset(id))?;
        let load = |path: &String, trims: bool| {
            cache.shared.get_or_build(path.clone(), || {
                let bytes = package
                    .read_payload(path)
                    .map_err(|e| error(e.to_string()))?;
                let image = decode(&bytes, false, path)?;
                Ok(SharedImage::new(if trims {
                    strips(image)?
                } else {
                    repeating(image)
                }))
            })
        };
        Ok(Self {
            data: data.clone(),
            fabrics: data
                .fabrics
                .iter()
                .map(|f| load(&f.tile, false))
                .collect::<HumanResult<_>>()?,
            trims: [load(&data.trims[0], true)?, load(&data.trims[1], true)?],
            grime: load(&data.grime, false)?,
            crumple: load(&data.crumple, false)?,
        })
    }

    pub fn shared(&self) -> impl Iterator<Item = &Arc<SharedImage>> {
        self.fabrics
            .iter()
            .chain(&self.trims)
            .chain([&self.grime, &self.crumple])
    }

    /// Move the images into the world, within the upload budget of this frame.
    pub fn advance(&self, world: &mut World, budget: &mut usize) -> bool {
        self.shared()
            .all(|image| image.upload.advance(world, budget))
    }

    /// The material for this look. Call after [`Self::advance`] returned true.
    pub fn material(
        &self,
        base: StandardMaterial,
        relief: Option<Handle<Image>>,
        look: &GarmentLook,
    ) -> ClothMaterial {
        let fabric = |k: usize| {
            let image = self.fabrics.get(k).unwrap_or(&self.fabrics[0]);
            Some(image.upload.handle())
        };
        ClothMaterial {
            base,
            extension: ClothShading {
                values: ClothValues::new(&self.data, look),
                relief,
                first: fabric(0),
                second: fabric(1),
                third: fabric(2),
                trims: Some(self.trims[0].upload.handle()),
                trim_relief: Some(self.trims[1].upload.handle()),
                grime: Some(self.grime.upload.handle()),
                crumple: Some(self.crumple.upload.handle()),
            },
        }
    }
}

fn sampler(v: ImageAddressMode) -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: v,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        // Cloth is often seen at a flat angle.
        anisotropy_clamp: 8,
        ..default()
    })
}

fn repeating(mut image: Image) -> Image {
    add_mip_levels(&mut image, false);
    image.sampler = sampler(ImageAddressMode::Repeat);
    image
}

/// Turn strips that lie above each other into the layers of an array.
fn strips(image: Image) -> HumanResult<Image> {
    let width = image.width();
    let height =
        (width as f32 * human_core::garment::TRIM_WIDTH / human_core::garment::TRIM_LENGTH) as u32;
    if height == 0 || !image.height().is_multiple_of(height) {
        return Err(error("the trims need strips of one size"));
    }
    let count = image.height() / height;
    let data = image.data.unwrap_or_default();
    let mut all = Vec::new();
    let mut levels = 1;
    for strip in data.chunks_exact((width * height * 4) as usize) {
        let mut layer = Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            strip.to_vec(),
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        add_mip_levels(&mut layer, false);
        levels = layer.texture_descriptor.mip_level_count;
        all.extend(layer.data.unwrap_or_default());
    }
    let mut array = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: count,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    array.data = Some(all);
    array.texture_descriptor.mip_level_count = levels;
    array.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    array.sampler = sampler(ImageAddressMode::ClampToEdge);
    Ok(array)
}

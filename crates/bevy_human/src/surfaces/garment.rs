//! The images that sewn garments share, and the look of a garment on one actor. A garment of
//! many actors has one set of images; a dye, wear and dirt change only its material.
use super::*;
use crate::shading::{ClothMaterial, ClothShading, ClothValues};
use bevy::{
    image::{ImageAddressMode, ImageFilterMode, ImageSamplerDescriptor},
    render::render_resource::{TextureViewDescriptor, TextureViewDimension},
};
use human_core::garment::{GarmentLook, GarmentMaterial, Tile};

/// A tile or the trims, for all garments of a world.
pub(crate) struct SharedImage {
    upload: Upload<Image>,
    pub bytes: usize,
    /// The mean pixel of each layer.
    means: Vec<[u8; 4]>,
}

/// The mean pixel of each layer: the last mip level has one pixel.
fn means(image: &Image) -> Vec<[u8; 4]> {
    let data = image.data.as_deref().unwrap_or_default();
    let layer = data.len() / image.texture_descriptor.size.depth_or_array_layers as usize;
    let layers = data.chunks_exact(layer.max(4));
    layers
        .filter_map(|layer| layer.last_chunk::<4>().copied())
        .collect()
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
                let version = human_core::build::PAINT_CACHE_VERSION;
                let parts = ("shared", version, path, trims, cache.blocks as u8);
                let (means, list) = kept(cache.disk.as_ref(), &parts, || {
                    let bytes = package
                        .read_payload(path)
                        .map_err(|e| error(e.to_string()))?;
                    let texture = MaterialTexture {
                        path: path.clone(),
                        image: TextureImage::Png(bytes),
                    };
                    // All garments of a world share this image, so no build pays for it.
                    let mut image = pixels(texture, Content::Data, &mut usize::MAX.clone())?;
                    if trims {
                        image = strips(image)?;
                    } else {
                        blocks::add_levels(&mut image, Content::Data, blocks::threads());
                    }
                    let means = means(&image);
                    blocks::compress(&mut image, Content::Data, cache.blocks, blocks::threads());
                    Ok((means, vec![image]))
                })?;
                let list = <[Image; 1]>::try_from(list);
                let [mut image] = list.map_err(|_| error("a kept image is absent"))?;
                image.asset_usage = RenderAssetUsages::RENDER_WORLD;
                image.sampler = sampler(if trims {
                    ImageAddressMode::ClampToEdge
                } else {
                    ImageAddressMode::Repeat
                });
                if trims {
                    image.texture_view_descriptor = Some(TextureViewDescriptor {
                        dimension: Some(TextureViewDimension::D2Array),
                        ..default()
                    });
                }
                Ok(SharedImage {
                    bytes: image.data.as_ref().map_or(0, Vec::len),
                    means,
                    upload: Upload::new(image),
                })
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

/// The part of a small square image that shows the sheet. Cells below it have the mean color of
/// a trim or of a plain fabric.
const CROWD_SHEET: f32 = 0.8;
const CELLS: UVec2 = UVec2::new(16, 4);

/// The place of a texture coordinate in the small image of a garment that a crowd shows.
pub(super) fn crowd_uv(uv: Vec2) -> Vec2 {
    let cell = match Tile::of(uv) {
        // The other half of the garment lies one sheet further.
        Tile::Sheet if uv.x > 1. => return Vec2::new(uv.x - 1., uv.y * CROWD_SHEET),
        Tile::Sheet => return Vec2::new(uv.x, uv.y * CROWD_SHEET),
        Tile::Trim(k) => k.min(CELLS.x * CELLS.y - 4),
        Tile::Plain(k) => CELLS.x * CELLS.y - 3 + k,
    };
    let at = (UVec2::new(cell % CELLS.x, cell / CELLS.x).as_vec2() + 0.5) / CELLS.as_vec2();
    Vec2::new(at.x, CROWD_SHEET + at.y * (1. - CROWD_SHEET))
}

impl GarmentPaint {
    /// The sRGB color of a place in the small image of a crowd. `sheet` reads the sheet.
    pub(super) fn crowd(
        &self,
        look: &GarmentLook,
        uv: Vec2,
        sheet: impl Fn(Vec2) -> [u8; 4],
    ) -> [u8; 4] {
        crowd(look, &self.trims[0].means, uv, sheet)
    }
}

/// The mean of the sheet and of the trims shows the dye as it is at this brightness.
const NEUTRAL: f32 = 214.;
/// A trim whose image is not there: all of it has the dye of the trims.
const TRIM: [u8; 4] = [NEUTRAL as u8, 0, 255, 255];

/// The sRGB color of a place in the small image of a garment. `sheet` reads the sheet, and `trims`
/// has the mean of each trim.
pub(super) fn crowd(
    look: &GarmentLook,
    trims: &[[u8; 4]],
    uv: Vec2,
    sheet: impl Fn(Vec2) -> [u8; 4],
) -> [u8; 4] {
    let data = if uv.y < CROWD_SHEET {
        sheet(Vec2::new(uv.x, uv.y / CROWD_SHEET))
    } else {
        let at = Vec2::new(uv.x, (uv.y - CROWD_SHEET) / (1. - CROWD_SHEET));
        let at = (at * CELLS.as_vec2()).as_uvec2().min(CELLS - 1);
        let cell = at.y * CELLS.x + at.x;
        let plain = CELLS.x * CELLS.y - 3;
        if cell >= plain {
            let part = |k| if cell == plain + k { 255 } else { 0 };
            [NEUTRAL as u8, part(1), part(2), 255]
        } else {
            trims.get(cell as usize).copied().unwrap_or(TRIM)
        }
    };
    let [light, second, third] = [data[0], data[1], data[2]].map(f32::from);
    let parts = [(255. - second - third).max(0.), second, third];
    let sum = parts.iter().sum::<f32>().max(1.);
    std::array::from_fn(|c| {
        if c == 3 {
            return data[3];
        }
        let dye = |k: usize| human_assets::export::srgb_to_linear(look.dyes[k][c]);
        let color: f32 = (0..3).map(|k| dye(k) * parts[k] / sum).sum();
        let color = human_assets::export::linear_to_srgb((color * light / NEUTRAL).min(1.));
        (color * 255. + 0.5) as u8
    })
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

/// The sheet of a garment repeats to the right: the other half of a mirrored panel lies there.
pub(super) fn sheet_sampler() -> ImageSampler {
    sampler(ImageAddressMode::ClampToEdge)
}

/// The height of a strip in an image of trims, which lie above each other.
pub(super) fn strip(image: &Image) -> HumanResult<u32> {
    let long = human_core::garment::TRIM_LENGTH;
    let height = (image.width() as f32 * human_core::garment::TRIM_WIDTH / long) as u32;
    if height == 0 || !image.height().is_multiple_of(height) {
        return Err(error("the trims need strips of one size"));
    }
    Ok(height)
}

/// Turn the strips of an image of trims into the layers of an array.
fn strips(image: Image) -> HumanResult<Image> {
    let (width, height) = (image.width(), strip(&image)?);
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
        blocks::add_levels(&mut layer, Content::Data, 1);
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
    Ok(array)
}

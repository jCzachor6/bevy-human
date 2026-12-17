//! Worker-side preparation. No world assets change until every surface is ready.
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageSampler, ImageType},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use human_assets::{
    data::NativeMaterial,
    export::{Materials, TextureImage, body_material},
};
use human_core::{
    AssetId, ErrorCode, HumanError, HumanResult,
    build::GeneratedHuman,
    geometry::RenderGeometry,
    recipe::{Skinning, Surface},
    rig::{Influence, gpu4_weights},
};
use human_face::MapKind;
use std::{collections::BTreeSet, sync::Arc};

/// Add each smaller level of an RGBA8 image after its pixels: a level has half the
/// width and half the height of the level before it, and each of its pixels is the mean
/// of four pixels. A renderer that draws the image small reads a small level, so fine
/// detail does not flicker.
///
/// Use linear light for sRGB. Weight each color by coverage to keep the
/// transparent background out of the edges of a strand. A normal map uses
/// the mean of the bytes. The renderer normalizes the sampled direction.
fn add_mip_levels(image: &mut Image, srgb: bool) {
    let (mut width, mut height) = (image.width() as usize, image.height() as usize);
    let Some(mut data) = image.data.take() else {
        return;
    };
    // sRGB to linear for each byte, and linear to sRGB for 4096 steps of the linear value.
    let (to_linear, to_srgb) = srgb_tables();
    let mut levels = 1;
    let mut start = 0;
    while width > 1 || height > 1 {
        let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
        let level = data.len();
        data.resize(level + next_width * next_height * 4, 0);
        let (source, target) = data.split_at_mut(level);
        let source = &source[start..];
        for y in 0..next_height {
            // A level with one row or one column takes the mean of two pixels.
            let rows = [y * 2, (y * 2 + 1).min(height - 1)];
            for x in 0..next_width {
                let columns = [x * 2, (x * 2 + 1).min(width - 1)];
                let at = |row: usize, column: usize, channel: usize| {
                    source[(rows[row] * width + columns[column]) * 4 + channel]
                };
                let alpha = [at(0, 0, 3), at(0, 1, 3), at(1, 0, 3), at(1, 1, 3)];
                let coverage = alpha.map(f32::from).iter().sum::<f32>();
                let out = &mut target[(y * next_width + x) * 4..][..4];
                for (channel, out) in out.iter_mut().enumerate() {
                    let values = [
                        at(0, 0, channel),
                        at(0, 1, channel),
                        at(1, 0, channel),
                        at(1, 1, channel),
                    ];
                    *out = if srgb && channel < 3 {
                        let linear = values.map(|value| to_linear[value as usize]);
                        let mean = if coverage > 0. && coverage < 1020. {
                            linear
                                .into_iter()
                                .zip(alpha)
                                .map(|(value, a)| value * f32::from(a))
                                .sum::<f32>()
                                / coverage
                        } else {
                            linear.iter().sum::<f32>() * 0.25
                        };
                        to_srgb[(mean * 4095.0 + 0.5) as usize]
                    } else {
                        ((values.iter().map(|value| u32::from(*value)).sum::<u32>() + 2) / 4) as u8
                    };
                }
            }
        }
        start = level;
        (width, height) = (next_width, next_height);
        levels += 1;
    }
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
}

/// The tables for the mean of sRGB values: each byte as a linear value, and 4096 steps
/// of a linear value as bytes.
fn srgb_tables() -> &'static ([f32; 256], Vec<u8>) {
    static TABLES: std::sync::OnceLock<([f32; 256], Vec<u8>)> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let to_linear = std::array::from_fn(|byte| {
            let value = byte as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        let to_srgb = (0..4096)
            .map(|step| {
                let value = step as f32 / 4095.0;
                let encoded = if value <= 0.003_130_8 {
                    value * 12.92
                } else {
                    1.055 * value.powf(1.0 / 2.4) - 0.055
                };
                (encoded * 255.0 + 0.5) as u8
            })
            .collect();
        (to_linear, to_srgb)
    })
}

pub(crate) struct PreparedSurface {
    pub mesh: Mesh,
    pub material: NativeMaterial,
    pub hair: Option<human_assets::export::HairMaterial>,
    pub volume_normals: Option<Vec<Vec3>>,
    /// The colour, the normal and the occlusion images, then the packed maps: the surface,
    /// the coat, the thickness and the anisotropy (see `human_face::MaterialMaps`).
    pub images: [Option<Image>; 7],
    /// The kinds of the painted maps that apply.
    pub kinds: BTreeSet<MapKind>,
}

/// The images of the packed maps of a material.
pub(crate) struct MapImages {
    pub surface: Option<Handle<Image>>,
    pub coat: Option<Handle<Image>>,
    pub thickness: Option<Handle<Image>>,
    pub anisotropy: Option<Handle<Image>>,
}

/// Bind the painted maps to a material. Bevy multiplies each map by the factor of the
/// material, so a map that holds the values gets the factor 1, and a kind without a map
/// keeps the value of the material. Without the feature `material-maps` only the
/// roughness and the occlusion apply.
pub(crate) fn apply_maps(
    material: &mut StandardMaterial,
    kinds: &BTreeSet<MapKind>,
    maps: &MapImages,
) {
    #[cfg(not(feature = "material-maps"))]
    debug_assert!(maps.coat.is_none() && maps.thickness.is_none() && maps.anisotropy.is_none());
    let has = |kind: MapKind| kinds.contains(&kind);
    if has(MapKind::Roughness) {
        // Blue holds 255: the metal is the value of the material.
        material.metallic_roughness_texture = maps.surface.clone();
        material.perceptual_roughness = 1.0;
    }
    if has(MapKind::Ao) && material.occlusion_texture.is_none() {
        material.occlusion_texture = maps.surface.clone();
    }
    #[cfg(feature = "material-maps")]
    {
        use human_assets::export::{COAT_ROUGHNESS, SUBSURFACE_SCALE, THICKNESS_SCALE};
        if has(MapKind::Specular) {
            // An alpha of 255 is a reflectance of 0.5, the usual reflection.
            material.specular_texture = maps.surface.clone();
            material.reflectance = 1.0;
        }
        if has(MapKind::Clearcoat) {
            material.clearcoat = 1.0;
            material.clearcoat_texture = maps.coat.clone();
            material.clearcoat_perceptual_roughness = COAT_ROUGHNESS;
            if has(MapKind::ClearcoatRoughness) {
                material.clearcoat_perceptual_roughness = 1.0;
                material.clearcoat_roughness_texture = maps.coat.clone();
            }
        }
        if has(MapKind::Subsurface) {
            material.diffuse_transmission = SUBSURFACE_SCALE;
            material.diffuse_transmission_texture = maps.coat.clone();
            if has(MapKind::Thickness) {
                material.thickness = THICKNESS_SCALE;
                material.thickness_texture = maps.thickness.clone();
            }
        }
        if has(MapKind::Anisotropy) {
            material.anisotropy_strength = 1.0;
            material.anisotropy_texture = maps.anisotropy.clone();
        }
    }
}

fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanIncompatibleAsset, "/surface", message)
}

pub(crate) fn prepare(
    materials: &Materials<'_>,
    generated: &GeneratedHuman,
    skinning: Option<Skinning>,
) -> HumanResult<Vec<PreparedSurface>> {
    // The painted skin takes 107 MiB of it with its mip levels: the colour, the normal
    // directions and three images of material maps. The rest is for the textures of the
    // packages and the face parts.
    let mut budget = 576usize * 1024 * 1024;
    let mut result = Vec::with_capacity(generated.attachments.len() + 1);
    let body_weights = if skinning == Some(Skinning::Gpu4) {
        if generated.rig.is_none() {
            return Err(error("gpu4 requires a fitted rig"));
        }
        Some(generated.body_weights.as_slice())
    } else {
        None
    };
    // The body is large on the screen and small on the screen, and its painted skin has
    // fine detail: it gets mip levels.
    result.push(surface(
        materials,
        &body_material(materials.human),
        Some(&materials.human.recipe.recipe().surface),
        &generated.body,
        body_weights,
        true,
        &mut budget,
    )?);
    let brow_material = human_core::face::FaceKind::Eyebrows.material();
    for part in &generated.attachments {
        let weights = (skinning == Some(Skinning::Gpu4)).then_some(part.skin_weights.as_slice());
        result.push(surface(
            materials,
            &part.material,
            None,
            &part.geometry,
            weights,
            part.material == brow_material,
            &mut budget,
        )?);
    }
    Ok(result)
}

fn surface(
    materials: &Materials<'_>,
    id: &AssetId,
    overrides: Option<&Surface>,
    geometry: &RenderGeometry,
    skin_weights: Option<&[Vec<Influence>]>,
    mips: bool,
    budget: &mut usize,
) -> HumanResult<PreparedSurface> {
    let resolved = human_assets::export::resolve_material(materials, id, overrides)
        .map_err(|e| error(e.to_string()).with_asset(id))?;
    let material = resolved.material;
    let hair = if overrides.is_none() {
        materials.hair_material(id)
    } else {
        None
    };
    let kinds = resolved.maps.kinds;
    let mut images = [None, None, None, None, None, None, None];
    for (index, texture) in [
        resolved.color,
        resolved.normal,
        resolved.occlusion,
        resolved.maps.surface,
        // Skip mip generation and image uploads for maps the shader cannot use.
        #[cfg(feature = "material-maps")]
        resolved.maps.coat,
        #[cfg(feature = "material-maps")]
        resolved.maps.thickness,
        #[cfg(feature = "material-maps")]
        resolved.maps.anisotropy,
    ]
    .into_iter()
    .enumerate()
    {
        let Some(texture) = texture else {
            continue;
        };
        let over_budget = || {
            HumanError::new(
                ErrorCode::HumanResourceLimit,
                "/surface",
                "selected decoded textures exceed the 576 MiB build budget",
            )
        };
        let usages = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
        // The first image is the colour: its values are sRGB.
        let srgb = index == 0;
        images[index] = Some(match texture.image {
            TextureImage::Png(bytes) => {
                // Package validation has checked PNG header and chunk bounds. Bound decoded pixels before allocation.
                let dimensions = bytes
                    .get(16..24)
                    .ok_or_else(|| error("missing PNG dimensions"))?;
                let width =
                    u32::from_be_bytes(dimensions[..4].try_into().expect("four bytes")) as usize;
                let height =
                    u32::from_be_bytes(dimensions[4..].try_into().expect("four bytes")) as usize;
                // PNG expands to at most RGBA8 or RGBA16. Reserve twice its decoded size
                // for decoder storage and the retained image, before the decoder runs.
                let pixel_bytes = if bytes.get(24) == Some(&16) { 16 } else { 8 };
                let estimate = width
                    .checked_mul(height)
                    .and_then(|n| n.checked_mul(pixel_bytes))
                    .ok_or_else(|| error("texture allocation overflow"))?;
                *budget = budget.checked_sub(estimate).ok_or_else(over_budget)?;
                let mut image = Image::from_buffer(
                    &bytes,
                    ImageType::Extension("png"),
                    CompressedImageFormats::NONE,
                    srgb,
                    ImageSampler::linear(),
                    usages,
                )
                .map_err(|e| error(format!("cannot decode {}: {e}", texture.path)))?;
                if hair.is_some()
                    && srgb
                    && image.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb
                {
                    // After decoding, the reserved second copy covers the mip chain.
                    add_mip_levels(&mut image, true);
                    image
                        .sampler
                        .get_or_init_descriptor()
                        .set_anisotropic_filter(4);
                }
                image
            }
            // A painted image has its pixels. It needs no decoder.
            TextureImage::Rgba8 {
                width,
                height,
                pixels,
            } => {
                if pixels.len() as u64 != u64::from(width) * u64::from(height) * 4 {
                    return Err(error(format!(
                        "{} has a wrong number of pixels",
                        texture.path
                    )));
                }
                // The mip levels together are a third of the image.
                let size = if mips {
                    pixels.len() + pixels.len() / 3
                } else {
                    pixels.len()
                };
                *budget = budget.checked_sub(size).ok_or_else(over_budget)?;
                let format = if srgb {
                    TextureFormat::Rgba8UnormSrgb
                } else {
                    TextureFormat::Rgba8Unorm
                };
                let mut image = Image::new(
                    Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    Arc::unwrap_or_clone(pixels),
                    format,
                    usages,
                );
                image.sampler = ImageSampler::linear();
                if mips {
                    add_mip_levels(&mut image, srgb);
                }
                image
            }
        });
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        geometry
            .positions
            .iter()
            .map(|p| p.to_array())
            .collect::<Vec<_>>(),
    );
    // Match the volume shader even when simulation is off. Both sides
    // of an afro card face away from the center of the fitted hair.
    let volume_normals = hair.filter(|h| h.volume).map(|_| {
        let (lo, hi) = geometry.positions.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), &p| (lo.min(p), hi.max(p)),
        );
        let center = (lo + hi) * 0.5;
        geometry
            .positions
            .iter()
            .zip(&geometry.normals)
            .map(|(&p, &n)| ((p - center).normalize_or_zero() + 0.12 * n).normalize_or(n))
            .collect::<Vec<_>>()
    });
    let normals = volume_normals.as_ref().unwrap_or(&geometry.normals);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        normals.iter().map(|p| p.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        geometry
            .uvs
            .iter()
            .map(|p| p.to_array())
            .collect::<Vec<_>>(),
    );
    mesh.insert_indices(Indices::U32(geometry.indices.clone()));
    if let Some(weights) = skin_weights {
        if weights.len() != geometry.positions.len() {
            return Err(error("skin weights do not match the prepared vertices").with_asset(id));
        }
        let gpu = gpu4_weights(weights)?;
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(gpu.joints),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_WEIGHT,
            VertexAttributeValues::Float32x4(gpu.weights),
        );
        mesh.generate_skinned_mesh_bounds()
            .map_err(|e| error(format!("cannot generate skinned bounds for {id}: {e}")))?;
    }
    // A normal map and an anisotropy map need the directions of the UV axes.
    if (material.normal_texture.is_some()
        || hair.is_some_and(|h| h.anisotropy > 0.)
        || kinds.contains(&MapKind::Anisotropy))
        && !geometry.indices.is_empty()
    {
        generate_tangents(&mut mesh, normals)
            .map_err(|e| error(format!("cannot generate UV tangents for {id}: {e}")))?;
        if let Some(bevy::mesh::VertexAttributeValues::Float32x4(values)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
            && values.iter().flatten().any(|v| !v.is_finite())
        {
            return Err(error("material has invalid UV tangents").with_asset(id));
        }
    }
    Ok(PreparedSurface {
        mesh,
        material,
        hair,
        volume_normals,
        images,
        kinds,
    })
}

/// A degenerate UV triangle can get a fallback tangent from MikkTSpace.
/// Project it onto the actual surface before using the normal or hair maps.
pub(crate) fn generate_tangents(
    mesh: &mut Mesh,
    normals: &[Vec3],
) -> Result<(), bevy::mesh::GenerateTangentsError> {
    mesh.generate_tangents()?;
    if let Some(VertexAttributeValues::Float32x4(values)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT)
    {
        for (tangent, &normal) in values.iter_mut().zip(normals) {
            let t = Vec3::from_slice(tangent);
            let dot = normal.dot(t);
            if dot.abs() > 1e-5 {
                let projected = (t - normal * dot)
                    .try_normalize()
                    .unwrap_or_else(|| normal.any_orthonormal_vector());
                *tangent = projected.extend(tangent[3]).to_array();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A painted map replaces the factor that it holds: the factor becomes 1. A kind
    /// without a map keeps the value of the material.
    #[test]
    fn a_painted_map_takes_the_place_of_its_factor() {
        let mut images = Assets::<Image>::default();
        let maps = MapImages {
            surface: Some(images.add(Image::default())),
            coat: cfg!(feature = "material-maps").then(|| images.add(Image::default())),
            thickness: cfg!(feature = "material-maps").then(|| images.add(Image::default())),
            anisotropy: cfg!(feature = "material-maps").then(|| images.add(Image::default())),
        };
        let plain = StandardMaterial {
            perceptual_roughness: 0.55,
            ..default()
        };
        let mut material = plain.clone();
        apply_maps(&mut material, &BTreeSet::new(), &maps);
        assert_eq!(material.perceptual_roughness, 0.55);
        assert!(material.metallic_roughness_texture.is_none());
        let kinds = BTreeSet::from([
            MapKind::Roughness,
            MapKind::Ao,
            MapKind::Specular,
            MapKind::Clearcoat,
            MapKind::Subsurface,
            MapKind::Thickness,
            MapKind::Anisotropy,
        ]);
        let mut material = plain.clone();
        apply_maps(&mut material, &kinds, &maps);
        assert_eq!(material.perceptual_roughness, 1.0);
        assert_eq!(material.metallic, 0.0);
        assert_eq!(material.metallic_roughness_texture, maps.surface);
        assert_eq!(material.occlusion_texture, maps.surface);
        #[cfg(feature = "material-maps")]
        {
            use human_assets::export::{COAT_ROUGHNESS, SUBSURFACE_SCALE, THICKNESS_SCALE};
            assert_eq!(material.specular_texture, maps.surface);
            assert_eq!(material.reflectance, 1.0);
            assert_eq!(material.clearcoat, 1.0);
            assert_eq!(material.clearcoat_texture, maps.coat);
            // Without a map of its roughness, the coat has the roughness of a wet film.
            assert_eq!(material.clearcoat_perceptual_roughness, COAT_ROUGHNESS);
            assert!(material.clearcoat_roughness_texture.is_none());
            assert_eq!(material.diffuse_transmission, SUBSURFACE_SCALE);
            assert_eq!(material.diffuse_transmission_texture, maps.coat);
            assert_eq!(material.thickness, THICKNESS_SCALE);
            assert_eq!(material.thickness_texture, maps.thickness);
            assert_eq!(material.anisotropy_strength, 1.0);
            assert_eq!(material.anisotropy_texture, maps.anisotropy);
        }
        #[cfg(not(feature = "material-maps"))]
        {
            // Without the feature the other maps do not apply.
            assert_eq!(material.clearcoat, 0.0);
            assert_eq!(material.diffuse_transmission, 0.0);
            assert_eq!(material.reflectance, plain.reflectance);
            assert_eq!(material.anisotropy_strength, 0.0);
            assert!(material.anisotropy_texture.is_none());
        }
    }

    fn image(width: u32, height: u32, pixels: Vec<u8>, srgb: bool) -> Image {
        Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            if srgb {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            },
            RenderAssetUsages::RENDER_WORLD,
        )
    }

    #[test]
    fn fine_hair_keeps_its_color_at_partial_coverage() {
        let mut hair = image(
            2,
            2,
            vec![255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            true,
        );
        add_mip_levels(&mut hair, true);
        assert_eq!(&hair.data.as_ref().unwrap()[16..], [255, 0, 0, 64]);
    }

    #[test]
    fn each_mip_level_is_the_mean_of_four_pixels_of_the_level_before() {
        // 4 x 2 pixels: the left half is black and white, the right half is one grey.
        let mut pixels = Vec::new();
        for row in 0..2 {
            for column in 0..4 {
                let value = match (column, row) {
                    (0, 0) | (1, 1) => 255,
                    (0, 1) | (1, 0) => 0,
                    _ => 100,
                };
                pixels.extend([value, value, value, 255]);
            }
        }
        // Data: the mean of the bytes.
        let mut data = image(4, 2, pixels.clone(), false);
        add_mip_levels(&mut data, false);
        assert_eq!(data.texture_descriptor.mip_level_count, 3);
        let bytes = data.data.as_ref().unwrap();
        assert_eq!(bytes.len(), (8 + 2 + 1) * 4);
        assert_eq!(bytes[..32], pixels[..]);
        assert_eq!(bytes[32..40], [128, 128, 128, 255, 100, 100, 100, 255]);
        assert_eq!(bytes[40..44], [114, 114, 114, 255]);
        // Colour: the mean of the linear values. Half of white is the sRGB value 188.
        let mut color = image(4, 2, pixels, true);
        add_mip_levels(&mut color, true);
        let bytes = color.data.as_ref().unwrap();
        assert_eq!(bytes[32..40], [188, 188, 188, 255, 100, 100, 100, 255]);
        // An image of one colour keeps its colour at each level.
        let mut plain = image(8, 8, [197, 140, 106, 255].repeat(64), true);
        add_mip_levels(&mut plain, true);
        assert_eq!(plain.texture_descriptor.mip_level_count, 4);
        let bytes = plain.data.as_ref().unwrap();
        assert_eq!(bytes.len(), (64 + 16 + 4 + 1) * 4);
        assert!(bytes.chunks(4).all(|pixel| pixel == [197, 140, 106, 255]));
    }
}

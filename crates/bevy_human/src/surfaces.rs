//! Worker-side preparation. No world assets change until every surface is ready.
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageSampler, ImageType},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
};
use human_assets::{ValidatedPackage, data::NativeMaterial};
use human_core::{
    AssetId, ErrorCode, HumanError, HumanResult,
    build::GeneratedHuman,
    geometry::RenderGeometry,
    recipe::{Face, Skinning, Surface, ValidatedRecipe},
    rig::{Influence, gpu4_weights},
};

pub(crate) struct PreparedSurface {
    pub mesh: Mesh,
    pub material: NativeMaterial,
    pub images: [Option<Image>; 3],
}

fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanIncompatibleAsset, "/surface", message)
}

pub(crate) fn prepare(
    packages: &[ValidatedPackage],
    recipe: &ValidatedRecipe,
    body_material: &AssetId,
    generated: &GeneratedHuman,
    skinning: Option<Skinning>,
) -> HumanResult<Vec<PreparedSurface>> {
    let mut budget = 512usize * 1024 * 1024;
    let mut result = Vec::with_capacity(generated.attachments.len() + 1);
    let body_weights = if skinning == Some(Skinning::Gpu4) {
        if generated.rig.is_none() {
            return Err(error("gpu4 requires a fitted rig"));
        }
        Some(generated.body_weights.as_slice())
    } else {
        None
    };
    result.push(surface(
        packages,
        body_material,
        Some(&recipe.recipe().surface),
        &recipe.recipe().face,
        &generated.body,
        body_weights,
        &mut budget,
    )?);
    for part in &generated.attachments {
        let weights = (skinning == Some(Skinning::Gpu4)).then_some(part.skin_weights.as_slice());
        result.push(surface(
            packages,
            &part.material,
            None,
            &recipe.recipe().face,
            &part.geometry,
            weights,
            &mut budget,
        )?);
    }
    Ok(result)
}

fn surface(
    packages: &[ValidatedPackage],
    id: &AssetId,
    overrides: Option<&Surface>,
    face: &Face,
    geometry: &RenderGeometry,
    skin_weights: Option<&[Vec<Influence>]>,
    budget: &mut usize,
) -> HumanResult<PreparedSurface> {
    let resolved = human_assets::export::resolve_material(packages, id, overrides, face)
        .map_err(|e| error(e.to_string()).with_asset(id))?;
    let material = resolved.material;
    let mut images = [None, None, None];
    for (index, texture) in [resolved.color, resolved.normal, resolved.occlusion]
        .into_iter()
        .enumerate()
    {
        if let Some(texture) = texture {
            let (path, bytes) = (texture.path, texture.bytes);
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
            *budget = budget.checked_sub(estimate).ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanResourceLimit,
                    "/surface",
                    "selected decoded textures exceed the 512 MiB build budget",
                )
            })?;
            images[index] = Some(
                Image::from_buffer(
                    &bytes,
                    ImageType::Extension("png"),
                    CompressedImageFormats::NONE,
                    index == 0,
                    ImageSampler::linear(),
                    RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
                )
                .map_err(|e| error(format!("cannot decode {path}: {e}")))?,
            );
        }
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
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        geometry
            .normals
            .iter()
            .map(|p| p.to_array())
            .collect::<Vec<_>>(),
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
    if material.normal_texture.is_some() && !geometry.indices.is_empty() {
        mesh.generate_tangents()
            .map_err(|e| error(format!("cannot generate UV tangents for {id}: {e}")))?;
        if let Some(bevy::mesh::VertexAttributeValues::Float32x4(values)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
            && values.iter().flatten().any(|v| !v.is_finite())
        {
            return Err(error("normal map has invalid UV tangents").with_asset(id));
        }
    }
    Ok(PreparedSurface {
        mesh,
        material,
        images,
    })
}

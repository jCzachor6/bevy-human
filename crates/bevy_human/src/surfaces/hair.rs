//! The hair surface: the prepared fiber images of its atlas, its material and the strand
//! values of its mesh. Images depend only on the atlas, so a recolour shares them; the
//! look of the recipe goes to the material.
use super::*;
use bevy::{
    image::ImageSampler,
    render::render_resource::{TextureViewDescriptor, TextureViewDimension},
};
use bevy_human_hair::{FiberImages, HairLook, HairMaterial, HairView, StrandAttributes};

/// The fiber images of a hair surface, ready to upload.
pub(crate) struct HairPaint {
    atlas: Arc<FiberImages>,
    /// Colour, surface data and flow, as [`FiberImages`] names them.
    images: [Upload<Image>; 3],
}

impl HairPaint {
    pub fn new(atlas: Arc<FiberImages>) -> Self {
        let (width, height) = atlas.layer_size();
        let image = |data: &[u8], srgb: bool| {
            let mut image = Image::new_uninit(
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: atlas.tiles().len() as u32,
                },
                TextureDimension::D2,
                if srgb {
                    TextureFormat::Rgba8UnormSrgb
                } else {
                    TextureFormat::Rgba8Unorm
                },
                // The atlas keeps the pixels for every level. No system edits them.
                RenderAssetUsages::RENDER_WORLD,
            );
            // The levels keep coverage and directions; no generic chain replaces them. The
            // default order of the data is that of `FiberImages`: layer after layer.
            image.data = Some(data.to_vec());
            image.texture_descriptor.mip_level_count = atlas.levels();
            // An atlas with one tile is still an array.
            image.texture_view_descriptor = Some(TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..default()
            });
            image.sampler = ImageSampler::linear();
            Upload::new(image)
        };
        Self {
            images: [
                image(&atlas.color, true),
                image(&atlas.surface, false),
                image(&atlas.flow, false),
            ],
            atlas,
        }
    }

    pub fn atlas(&self) -> &Arc<FiberImages> {
        &self.atlas
    }

    /// Move the images into the world, within the upload budget of this frame.
    pub fn advance(&self, world: &mut World, budget: &mut usize) -> bool {
        self.images.iter().all(|image| image.advance(world, budget))
    }

    /// The material for these images. Call after [`Self::advance`] returned true.
    pub fn material(&self, world: &World, look: HairLook) -> HairMaterial {
        let [color, surface, flow] = self.images.each_ref().map(|image| image.handle());
        let mut material = HairMaterial::new(look, &self.atlas, color, surface, flow);
        material.view = world
            .get_resource::<HairView>()
            .copied()
            .unwrap_or_default();
        material
    }
}

/// The fiber atlas of the hair of the recipe.
pub(super) fn atlas(materials: &Materials<'_>) -> HumanResult<Arc<bevy_human_hair::FiberAtlas>> {
    let spec = materials
        .human
        .recipe
        .hair()
        .ok_or_else(|| error("hair needs a recipe"))?;
    #[cfg(feature = "ips")]
    return bevy_human_hair::ips::atlas(spec.seed);
    #[cfg(not(feature = "ips"))]
    {
        let _ = spec;
        Err(error("the fiber atlas of the hair needs the feature `ips`"))
    }
}

/// The look of the hair of the recipe.
pub(super) fn look(materials: &Materials<'_>) -> HumanResult<HairLook> {
    let recipe = materials.human.recipe.recipe();
    let spec = materials
        .human
        .recipe
        .hair()
        .ok_or_else(|| error("hair needs a recipe"))?;
    Ok(HairLook::new(&spec, &recipe.face))
}

/// The paint of a hair surface. It holds no images of a standard material.
pub(super) fn paint(atlas: &bevy_human_hair::FiberAtlas) -> Paint {
    let images = FiberImages::shared(atlas);
    let hair = HairPaint::new(images);
    let bytes = hair.atlas.bytes();
    Paint {
        material: native(),
        images: std::array::from_fn(|_| None),
        kinds: BTreeSet::new(),
        bytes,
        decode_cost: bytes,
        hair: Some(hair),
        garment: None,
    }
}

/// A description of the hair material for code that reads paints: masked and seen
/// from both sides.
fn native() -> NativeMaterial {
    NativeMaterial {
        id: bevy_human_hair::material(),
        color_srgba: [1.0; 4],
        roughness: 0.6,
        metallic: 0.0,
        double_sided: true,
        alpha_blend: false,
        color_texture: None,
        normal_texture: None,
        occlusion_texture: None,
        alpha_cutoff: Some(bevy_human_hair::maps::CUTOFF),
        flip_normal_y: false,
        garment: None,
        diagnostics: Vec::new(),
    }
}

/// Add the fitted tangent frame and the strand values that the hair material reads. The
/// normals of the mesh are those of `attributes`.
pub(super) fn add_strand_attributes(mesh: &mut Mesh, attributes: StrandAttributes) {
    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, attributes.tangents);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, attributes.strands);
    // The hair material reads the shell of the hair from the colour of the vertices.
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, attributes.shells);
}

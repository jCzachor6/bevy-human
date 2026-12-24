//! The hair surface: the prepared fiber images of its atlas, its material and the strand
//! values of its mesh. Images depend only on the atlas, so a recolour shares them; the
//! look of the recipe goes to the material.
use super::*;
use bevy::{
    image::{ImageSampler, ImageSamplerDescriptor},
    render::render_resource::{TextureViewDescriptor, TextureViewDimension},
};
#[cfg(feature = "ips")]
use bevy_human_hair::FiberMap;
use bevy_human_hair::{
    FiberAtlas, FiberImages, HairKind, HairLook, HairMaterial, HairSpec, HairView, StrandAttributes,
};

/// The fiber images of a hair surface, ready to upload.
pub(crate) struct HairPaint {
    atlas: Arc<FiberImages>,
    /// Fibers and flow, as [`FiberImages`] names them, in the blocks of the device.
    images: [Upload<Image>; 2],
    pub blocks: Blocks,
    bytes: usize,
}

impl HairPaint {
    pub fn new(atlas: Arc<FiberImages>, blocks: Blocks) -> Self {
        let (width, height) = atlas.layer_size();
        let image = |data: &[u8]| {
            let mut image = Image::new_uninit(
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: atlas.tiles().len() as u32,
                },
                TextureDimension::D2,
                TextureFormat::Rgba8Unorm,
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
            // On the outline of the hair the strips are seen from the side: many fibers across a
            // pixel, but no change along them. A plain sampler would take a block of the map
            // there and break the fibers into dashes.
            image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                anisotropy_clamp: 8,
                ..ImageSamplerDescriptor::linear()
            });
            blocks::compress(&mut image, Content::Data, blocks, blocks::threads());
            image
        };
        let images = [image(&atlas.fibers), image(&atlas.flow)];
        let size = |image: &Image| image.data.as_ref().map_or(0, Vec::len);
        Self {
            bytes: images.iter().map(size).sum(),
            images: images.map(Upload::new),
            blocks,
            atlas,
        }
    }

    /// The memory that the images take on the GPU.
    pub fn bytes(&self) -> usize {
        self.bytes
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
        let [fibers, flow] = self.images.each_ref().map(|image| image.handle());
        let mut material = HairMaterial::new(look, &self.atlas, fibers, flow);
        material.view = world
            .get_resource::<HairView>()
            .copied()
            .unwrap_or_default();
        material
    }
}

/// The hair or the beard of the recipe.
pub(super) fn spec(materials: &Materials<'_>, kind: HairKind) -> HumanResult<HairSpec> {
    let spec = materials.human.recipe.hair_of(kind);
    spec.ok_or_else(|| error("hair needs a recipe"))
}

/// The fiber atlas of a hair.
pub(super) fn atlas(spec: &HairSpec) -> HumanResult<Arc<FiberAtlas>> {
    #[cfg(feature = "ips")]
    return bevy_human_hair::ips::atlas(spec.seed);
    #[cfg(not(feature = "ips"))]
    {
        let _ = spec;
        Err(error("the fiber atlas of the hair needs the feature `ips`"))
    }
}

/// The name of the fiber atlas of a seed on the disk.
#[cfg(feature = "ips")]
fn fiber_key(seed: u32) -> HumanResult<ContentDigest> {
    let version = human_core::build::PAINT_CACHE_VERSION;
    HumanDiskCache::key(&("fibers", version, bevy_human_hair::ips::atlas_key(seed)))
}

/// Whether the fiber atlas of a hair is in the memory or on the disk.
pub(super) fn at_hand(disk: Option<&HumanDiskCache>, spec: &HairSpec) -> bool {
    #[cfg(feature = "ips")]
    return bevy_human_hair::ips::has_atlas(spec.seed)
        || disk.is_some_and(|disk| fiber_key(spec.seed).is_ok_and(|key| disk.has(key)));
    #[cfg(not(feature = "ips"))]
    {
        let _ = (disk, spec);
        false
    }
}

#[cfg(feature = "ips")]
fn kept_atlas(disk: &HumanDiskCache, key: ContentDigest) -> Option<FiberAtlas> {
    let (tiles, images) = disk.read::<Vec<[u32; 4]>>(key)?;
    let size = images.first()?.size();
    let maps = FiberMap::ALL.into_iter().zip(images);
    let maps = maps.map(|(map, image)| Some((map, image.data?)));
    FiberAtlas::new(size.x, size.y, tiles, maps.collect::<Option<_>>()?).ok()
}

/// Read the fiber atlas of a hair before its shape needs it, or keep it for the next run.
#[cfg(feature = "ips")]
pub(crate) fn recall(disk: &HumanDiskCache, spec: &HairSpec) -> HumanResult<()> {
    let key = fiber_key(spec.seed)?;
    let atlas = bevy_human_hair::ips::atlas_or(spec.seed, || kept_atlas(disk, key))?;
    if !disk.has(key) {
        let (width, height) = atlas.size();
        let maps = FiberMap::ALL.iter().map(|map| stored::Pixels {
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            levels: 1,
            format: TextureFormat::Rgba8Unorm,
            bytes: atlas.map(*map),
        });
        disk.write(key, &atlas.tiles(), maps);
    }
    Ok(())
}

/// The paint of a hair surface. It holds no images of a standard material.
pub(super) fn paint(id: &AssetId, atlas: &FiberAtlas, blocks: Blocks) -> Paint {
    let hair = HairPaint::new(FiberImages::shared(atlas), blocks);
    Paint {
        material: native(id.clone()),
        images: std::array::from_fn(|_| None),
        kinds: BTreeSet::new(),
        bytes: hair.bytes(),
        decode_cost: hair.atlas.bytes(),
        hair: Some(hair),
        garment: None,
    }
}

/// A description of the hair material for code that reads paints: masked and seen
/// from both sides.
fn native(id: AssetId) -> NativeMaterial {
    NativeMaterial {
        id,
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
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, attributes.places);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, attributes.strands);
    // The hair material reads the shell of the hair from the colour of the vertices.
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, attributes.shells);
}

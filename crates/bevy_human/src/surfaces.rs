//! Worker-side preparation. No world assets change until every surface is ready.
pub(crate) mod blocks;
mod detail;
mod garment;
mod hair;
pub(crate) mod leaving;
pub(crate) mod simple;
mod stored;
mod uploads;
use crate::cache::Cache;
use crate::{
    HumanLodLevel as Level, HumanPart, HumanStage,
    registry::{HumanBuildTimes, timed},
};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageSampler, ImageType},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use blocks::{Blocks, Content};
pub(crate) use detail::{Spec, prepare_level};
#[cfg(feature = "ips")]
pub(crate) use hair::recall;
use human_assets::{
    data::NativeMaterial,
    export::{MaterialTexture, Materials, TextureImage, body_material},
};
use human_core::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    attachment::AttachmentDefinition,
    build::{GenerationProducts, ProductKeys},
    face::{FaceKind, strands::Strands},
    garment::GarmentLook,
    geometry::RenderGeometry,
    hair::HairKind,
    recipe::{GarmentInputs, Skinning, Surface},
    rig::{Influence, gpu4_weights},
};
use human_face::MapKind;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};
pub use stored::HumanDiskCache;
pub(crate) use stored::kept;
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
pub(crate) use uploads::Lease;
use uploads::Upload;
pub use uploads::edit_human_image;
pub(crate) use uploads::{Binding, Residency, Uploads, retire, trim};

/// The app has a renderer: somebody can see a human before its details are there.
#[derive(Resource, Default)]
pub(crate) struct Draws;

/// A cache belongs to a world. A registry can be cloned into another world,
/// but a Handle allocated by one Assets collection must never go to another.
#[derive(Resource, Clone)]
pub(crate) struct RenderCache {
    paints: Arc<Cache<PaintKey, Paint>>,
    archives: Option<Arc<Cache<PaintKey, detail::Archive>>>,
    meshes: Arc<Cache<MeshKey, RestMesh>>,
    /// The fabrics and the trims of all garments, by package path. The path has the digest.
    shared: Arc<Cache<String, garment::SharedImage>>,
    /// What the simple form shows of the materials of the packages.
    swatches: Arc<Cache<(AssetId, ContentDigest), simple::Swatch>>,
    trims: Arc<Cache<String, Vec<[u8; 4]>>>,
    binds: Arc<Cache<ContentDigest, Upload<SkinnedMeshInverseBindposes>>>,
    /// The skin of this build has a colour image of 4096 pixels. See `HumanSkinDetail`.
    pub fine_skin: bool,
    /// The block formats of the device.
    blocks: Blocks,
    /// The painted images of earlier runs.
    pub disk: Option<HumanDiskCache>,
    /// The rest data of moving garments, and whether a human of this build is near enough for a
    /// solver.
    #[cfg(feature = "cloth-motion")]
    cloth: Arc<crate::cloth_motion::Rested>,
    #[cfg(feature = "cloth-motion")]
    pub moves: bool,
}

impl Default for RenderCache {
    fn default() -> Self {
        Self {
            paints: Arc::new(Cache::new(0)),
            archives: None,
            meshes: Arc::new(Cache::new(0)),
            shared: Arc::new(Cache::new(0)),
            // A swatch has 16 KB at most.
            swatches: Arc::new(Cache::new(256)),
            trims: Arc::new(Cache::new(16)),
            binds: Arc::new(Cache::new(0)),
            fine_skin: false,
            blocks: Blocks::None,
            disk: None,
            #[cfg(feature = "cloth-motion")]
            cloth: Arc::default(),
            #[cfg(feature = "cloth-motion")]
            moves: false,
        }
    }
}

impl RenderCache {
    /// The cache of a world, for a worker, with the formats of the device that draws it.
    pub fn of(world: &World) -> Self {
        Self {
            blocks: Blocks::of_device(world),
            disk: world.get_resource::<HumanDiskCache>().cloned(),
            #[cfg(feature = "cloth-motion")]
            moves: crate::cloth_motion::runs(world),
            ..world.resource::<Self>().clone()
        }
    }
}

/// A program and its effective arguments (or the package content digest) fix the images. The
/// device fixes their formats.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PaintKey {
    version: u32,
    level: Level,
    id: AssetId,
    source: ContentDigest,
    body: bool,
    blocks: Blocks,
    stage: HumanStage,
}

impl PaintKey {
    fn new(id: &AssetId, source: ContentDigest, body: bool, cache: &RenderCache) -> Self {
        Self {
            version: human_core::build::PAINT_CACHE_VERSION,
            level: Level::L0,
            id: id.clone(),
            source,
            body,
            blocks: cache.blocks,
            stage: HumanStage::Complete,
        }
    }

    /// What the images on the disk depend on.
    fn parts(&self) -> impl Serialize + use<> {
        let maps = cfg!(feature = "material-maps");
        let device = (self.blocks as u8, maps);
        (
            "paint",
            self.version,
            self.id.clone(),
            self.source,
            self.body,
            device,
        )
    }
}

/// What the images of a paint hold: colour, normal, occlusion, surface, coat, thickness and
/// anisotropy. The occlusion of a package has its value in red. For the shader of the skin the
/// coat has the thickness too.
const CONTENTS: [Content; 7] = [
    Content::Color,
    Content::Normal,
    Content::Single,
    Content::Data,
    Content::Data,
    Content::Data,
    Content::Flow,
];

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MeshKey {
    level: Level,
    version: u32,
    fit: ContentDigest,
    indices: ContentDigest,
    gpu: bool,
    cpu: bool,
    tangents: bool,
}

struct RestMesh {
    vertices: usize,
    triangles: usize,
    bounds: Option<human_core::geometry::Bounds>,
    buffer: MeshBuffer,
    bytes: usize,
}

enum MeshBuffer {
    Cpu {
        template: Mesh,
        geometry: Arc<RenderGeometry>,
        weights: Arc<Vec<Vec<Influence>>>,
    },
    Shared(Upload<Mesh>),
}

struct Paint {
    material: NativeMaterial,
    images: [Option<Upload<Image>>; 7],
    kinds: BTreeSet<MapKind>,
    bytes: usize,
    decode_cost: usize,
    /// The fiber images of a hair surface. Its material is a hair material, and
    /// `images` is empty.
    hair: Option<hair::HairPaint>,
    /// The fabrics and the trims of a sewn garment.
    garment: Option<Arc<garment::GarmentPaint>>,
}

/// What an image of a paint holds. The sheet of a garment has data in each channel, also in its
/// first two images.
fn content(slot: usize, garment: bool) -> Content {
    if garment {
        Content::Data
    } else {
        CONTENTS[slot]
    }
}

impl Paint {
    fn content(&self, slot: usize) -> Content {
        content(slot, self.garment.is_some())
    }

    /// The maps with directions and the shaders of the hair, the eyes, the brows and the lashes
    /// need the frame of the surface. The cloth shader finds it on its own.
    fn needs_tangents(&self) -> bool {
        self.hair.is_some()
            || matches!(
                FaceKind::from_material(&self.material.id),
                Some(FaceKind::Eyes | FaceKind::Eyebrows | FaceKind::Lashes)
            )
            || (self.garment.is_none() && self.material.normal_texture.is_some())
            || self.kinds.contains(&MapKind::Anisotropy)
    }
}

#[derive(Clone)]
struct PreparedSurface {
    paint_key: Option<PaintKey>,
    part: HumanPart,
    proxy: bool,
    mesh: Arc<RestMesh>,
    paint: Arc<Paint>,
    overrides: Option<Surface>,
    /// The colour of the hair, for a surface with a hair paint.
    look: Option<bevy_human_hair::HairLook>,
    /// The dyes, the wear and the dirt of a sewn garment.
    dress: Option<GarmentLook>,
}

#[derive(Clone)]
pub(crate) struct Prepared {
    source: Option<Arc<detail::Source>>,
    /// The time of the images and the meshes of this set.
    pub times: HumanBuildTimes,
    pub spec: Spec,
    surfaces: Vec<PreparedSurface>,
    binds: Option<Arc<Upload<SkinnedMeshInverseBindposes>>>,
    /// What the solver of the garments needs.
    #[cfg(feature = "cloth-motion")]
    pub cloth: Option<crate::cloth_motion::Fit>,
}

#[cfg(feature = "cloth-motion")]
impl Prepared {
    /// Make what the solver of the garments needs. A human appears with it.
    pub fn fit_cloth(
        &mut self,
        variant: &crate::registry::Variant,
        stage: HumanStage,
        skinning: Option<Skinning>,
        cache: &RenderCache,
    ) {
        if !cache.moves {
            return;
        }
        let mesh = |part: &human_core::build::GeneratedPart| {
            let id = HumanPart::Attachment(part.asset.clone());
            let surface = self.surfaces.iter().find(|surface| surface.part == id)?;
            match (stage, &surface.mesh.buffer) {
                (HumanStage::Complete, _) => {
                    garment_mesh(part, surface.paint.needs_tangents(), skinning).ok()
                }
                (_, MeshBuffer::Cpu { template, .. }) => Some(template.clone()),
                // The simple form has meshes of its own, so they are not on the way to the GPU yet.
                (_, MeshBuffer::Shared(mesh)) => mesh.copy(),
            }
        };
        let products = &variant.products;
        self.cloth = crate::cloth_motion::fit(
            (products.keys.coverage, stage),
            (&products.generated, &variant.outfit),
            mesh,
            skinning,
            &cache.cloth,
        );
    }
}

/// The brows and the lashes. Their hairs are finer than a shadow map, and the strips below them
/// are shade already, so they cast no shadow.
pub(crate) fn is_face_hair(part: &HumanPart) -> bool {
    matches!(part, HumanPart::Attachment(id)
        if [FaceKind::Eyebrows, FaceKind::Lashes].iter().any(|kind| kind.asset() == *id))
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

/// The inverse bind pose for the skinning on the GPU.
fn binds(
    products: &GenerationProducts,
    skinning: Option<Skinning>,
    cache: &RenderCache,
) -> HumanResult<Option<Arc<Upload<SkinnedMeshInverseBindposes>>>> {
    if skinning != Some(Skinning::Gpu4) {
        return Ok(None);
    }
    let rig = products.generated.rig.as_ref();
    let rig = rig.ok_or_else(|| error("gpu4 requires a fitted rig"))?;
    let binds = cache.binds.get_or_build(products.keys.rig, || {
        Ok(Upload::new(SkinnedMeshInverseBindposes::from(
            rig.inverse_binds.clone(),
        )))
    });
    binds.map(Some)
}

pub(crate) fn prepare(
    materials: &Materials<'_>,
    products: &GenerationProducts,
    skinning: Option<Skinning>,
    cache: &RenderCache,
    cancelled: &std::sync::atomic::AtomicBool,
) -> HumanResult<Prepared> {
    let mut times = HumanBuildTimes::default();
    let generated = &products.generated;
    let keys = &products.keys;
    let mut budget = 576usize * 1024 * 1024;
    let mut surfaces = Vec::with_capacity(generated.attachments.len() + 1);
    let gpu = skinning == Some(Skinning::Gpu4);
    let binds = binds(products, skinning, cache)?;
    let recipe = materials.human.recipe.recipe();
    let mut sources = Vec::new();
    let resolved = human_core::face::resolved(recipe);
    let body_id = body_material(materials.human);
    for index in 0..=generated.attachments.len() {
        crate::registry::check_cancelled(cancelled)?;
        let (id, geometry, weights, fit) = if index == 0 {
            let fit = recipe
                .geometry
                .proxy
                .as_ref()
                .map_or(keys.rig, |id| keys.fits[id]);
            (&body_id, &generated.body, &generated.body_weights, fit)
        } else {
            let part = &generated.attachments[index - 1];
            let fit = keys
                .fits
                .get(&part.asset)
                .copied()
                .or_else(|| {
                    FaceKind::from_material(&part.material)
                        .and_then(|kind| keys.face.get(&kind).copied())
                })
                .or_else(|| keys.hair.get(&HairKind::of_part(&part.asset)?).copied())
                .ok_or_else(|| error("missing fitted surface identity").with_asset(&part.asset))?;
            (&part.material, &part.geometry, &part.skin_weights, fit)
        };
        let body = index == 0;
        let hair = HairKind::of_material(id);
        // The images of the hair depend only on its atlas. A recolour shares them.
        let hair_spec = hair.map(|kind| hair::spec(materials, kind)).transpose()?;
        let hair_atlas = hair_spec.as_ref().map(hair::atlas).transpose()?;
        let look = hair_spec.as_ref().map(bevy_human_hair::HairLook::new);
        let source = match &hair_atlas {
            Some(atlas) => atlas.key(),
            None => source(materials, id, &resolved)?,
        };
        let key = PaintKey::new(id, source, body, cache);
        let build_paint = |times: &mut HumanBuildTimes| match &hair_atlas {
            Some(atlas) => Ok(timed(&mut times.paint, || {
                hair::paint(id, atlas, cache.blocks)
            })),
            None => paint(materials, &key, budget, cache, times),
        };
        // The values of the recipe for this garment.
        let inputs = match (index, recipe.attachments.as_slice()) {
            (1.., list) => {
                let asset = &generated.attachments[index - 1].asset;
                let found = list.iter().find(|a| a.enabled && a.asset == *asset);
                found.map(|a| a.inputs.clone()).unwrap_or_default()
            }
            _ => GarmentInputs::default(),
        };
        let part = if body {
            HumanPart::Body
        } else if let Some(kind) = hair {
            kind.into()
        } else {
            HumanPart::Attachment(generated.attachments[index - 1].asset.clone())
        };
        let overrides = body.then(|| recipe.surface.clone());
        if let Some(archives) = &cache.archives {
            // An actor can change level after this job has released its recipe
            // and package inputs. Keep a lossless, handle-free source for it.
            let archive = archives.get_or_build(key.clone(), || {
                let paint = build_paint(&mut times)?;
                timed(&mut times.blocks, || detail::Archive::new(paint))
            })?;
            budget = budget
                .checked_sub(archive.decode_cost)
                .ok_or_else(over_budget)?;
            let dress = archive.dress(&inputs);
            sources.push(detail::Input::new(
                part, key, fit, geometry, archive, overrides, look, dress, recipe,
            ));
            continue;
        }
        let paint = cache
            .paints
            .get_or_build(key.clone(), || build_paint(&mut times))?;
        budget = budget
            .checked_sub(paint.decode_cost)
            .ok_or_else(over_budget)?;
        crate::registry::check_cancelled(cancelled)?;
        let tangents = paint.needs_tangents();
        // Coverage can change a subset of the surfaces. Only their index streams differ.
        let indices = ContentDigest::of(
            &geometry
                .indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        let cpu = skinning == Some(Skinning::CpuFull);
        let key = MeshKey {
            level: Level::L0,
            version: human_core::lod::REDUCTION_VERSION,
            fit,
            indices,
            gpu,
            cpu,
            tangents,
        };
        let mesh = cache.meshes.get_or_build(key, || {
            let atlas = paint.hair.as_ref().map(|hair| &**hair.atlas());
            let extras = Extras::Full {
                tangents,
                hair: atlas,
            };
            timed(&mut times.meshes, || {
                prepare_mesh(id, geometry, weights, skinning, extras)
            })
        })?;
        let dress = paint.garment.as_ref().map(|g| g.data.look(&inputs));
        surfaces.push(PreparedSurface {
            paint_key: None,
            part,
            proxy: false,
            mesh,
            paint,
            overrides,
            look,
            dress,
        });
    }
    let source = (!sources.is_empty()).then(|| Arc::new(detail::Source(sources)));
    Ok(Prepared {
        surfaces,
        times,
        binds,
        source,
        spec: Spec::default(),
        #[cfg(feature = "cloth-motion")]
        cloth: None,
    })
}

/// What the images of a surface depend on. Those of a hair depend on its atlas.
fn source(
    materials: &Materials<'_>,
    id: &AssetId,
    face: &human_core::recipe::Face,
) -> HumanResult<ContentDigest> {
    if let Some(kind) = FaceKind::from_material(id) {
        return human_core::face::image_key(kind, face);
    }
    if *id == human_core::skin::material() {
        let recipe = materials.human.recipe.recipe();
        let layout = human_core::skin::layout(&materials.human.model);
        let layout = layout.as_ref().as_ref().map_err(|why| error(why.clone()))?;
        return human_core::skin::image_key(
            &human_core::skin::resolved(recipe),
            recipe.face.seed,
            recipe.body.age,
            recipe.body.gender,
            layout,
            materials.fine_skin,
            materials.human.makeup_body()?,
        );
    }
    let mut packages = materials.packages.iter();
    let package = packages.find(|package| package.catalog.materials.contains(id));
    let package = package.ok_or_else(|| error("material package is absent").with_asset(id))?;
    Ok(package.manifest.content_digest)
}

/// Whether no program has to paint for a human in these clothes: all images are in the memory or
/// on the disk. Such a human needs no simple form.
pub(crate) fn at_hand(
    materials: &Materials<'_>,
    worn: &[Arc<AttachmentDefinition>],
    keys: &ProductKeys,
    cache: &RenderCache,
) -> bool {
    let disk = cache.disk.as_ref();
    let face = human_core::face::resolved(materials.human.recipe.recipe());
    let has = |id: &AssetId, body: bool| {
        let Ok(source) = source(materials, id, &face) else {
            return false;
        };
        let key = PaintKey::new(id, source, body, cache);
        cache.paints.contains(&key)
            || cache
                .archives
                .as_ref()
                .is_some_and(|all| all.contains(&key))
            || disk.is_some_and(|disk| {
                HumanDiskCache::key(&key.parts()).is_ok_and(|key| disk.has(key))
            })
    };
    let hairs = keys.hair.keys();
    let mut hairs = hairs.filter_map(|kind| materials.human.recipe.hair_of(*kind));
    // A proxy has the images of the body.
    let proxy = materials.human.recipe.recipe().geometry.proxy.as_ref();
    let mut worn = worn.iter().filter(|part| Some(&part.id) != proxy);
    has(&body_material(materials.human), true)
        && worn.all(|part| has(&part.material, false))
        && keys.face.keys().all(|kind| has(&kind.material(), false))
        && hairs.all(|spec| hair::at_hand(disk, &spec))
}

/// Whether the shader of the skin draws this material.
fn is_tissue(id: &AssetId) -> bool {
    *id == human_core::skin::material()
        || matches!(
            FaceKind::from_material(id),
            Some(FaceKind::Teeth | FaceKind::Tongue)
        )
}

fn over_budget() -> HumanError {
    HumanError::new(
        ErrorCode::HumanResourceLimit,
        "/surface",
        "selected decoded textures exceed the 576 MiB build budget",
    )
}

/// A paint without its images, as the disk keeps it.
#[derive(Serialize, Deserialize)]
struct PaintNote {
    material: NativeMaterial,
    kinds: Vec<usize>,
    /// Where each image belongs in [`Paint::images`].
    slots: Vec<usize>,
    decode_cost: usize,
}

fn paint(
    materials: &Materials<'_>,
    key: &PaintKey,
    budget: usize,
    cache: &RenderCache,
    times: &mut HumanBuildTimes,
) -> HumanResult<Paint> {
    if key.id == human_core::skin::material() {
        // The first skin of the process paints the tiles that its shader needs, on this thread.
        timed(&mut times.paint, || {
            crate::shading::prepare_relief(cache.blocks, cache.disk.as_ref())
        });
    }
    let mut drawn = false;
    let mut reading = std::time::Duration::ZERO;
    let (note, list) = timed(&mut reading, || {
        kept(cache.disk.as_ref(), &key.parts(), || {
            drawn = true;
            draw(materials, &key.id, key.body, budget, cache, times)
        })
    })?;
    if !drawn {
        times.data += reading;
    }
    let garment = note.material.garment.as_ref().map(|data| {
        let paint = || garment::GarmentPaint::new(materials, &key.id, data, cache);
        timed(&mut times.paint, paint).map(Arc::new)
    });
    let garment = garment.transpose()?;
    let mut images = [const { None }; 7];
    let mut bytes = 0;
    for (slot, mut image) in note.slots.into_iter().zip(list) {
        image.sampler = match garment {
            Some(_) => garment::sheet_sampler(),
            None => ImageSampler::linear(),
        };
        bytes += image.data.as_ref().map_or(0, Vec::len);
        let place = images.get_mut(slot);
        *place.ok_or_else(|| error("a kept image has no place"))? = Some(Upload::new(image));
    }
    let kinds = note.kinds.iter().filter_map(|kind| MapKind::ALL.get(*kind));
    Ok(Paint {
        material: note.material,
        kinds: kinds.copied().collect(),
        images,
        bytes,
        decode_cost: note.decode_cost,
        hair: None,
        garment,
    })
}

fn draw(
    materials: &Materials<'_>,
    id: &AssetId,
    body: bool,
    initial_budget: usize,
    cache: &RenderCache,
    times: &mut HumanBuildTimes,
) -> HumanResult<(PaintNote, Vec<Image>)> {
    let mut remaining = initial_budget;
    let mut resolved = timed(&mut times.paint, || {
        human_assets::export::resolve_material(materials, id, body.then_some(&Surface::default()))
    })
    .map_err(|e| error(e.to_string()).with_asset(id))?;
    if is_tissue(id) {
        timed(&mut times.paint, || {
            crate::shading::pack(&mut resolved.maps)
        });
    } else if !cfg!(feature = "material-maps") {
        // Skip the work for a map that the shader cannot use.
        resolved.maps.coat = None;
    }
    let material = resolved.material;
    let kinds = resolved.maps.kinds.iter();
    let kinds = kinds.filter_map(|kind| MapKind::ALL.iter().position(|known| known == kind));
    let kinds = kinds.collect();
    let textures = [
        resolved.color,
        resolved.normal,
        resolved.occlusion,
        resolved.maps.surface,
        resolved.maps.coat,
        #[cfg(feature = "material-maps")]
        resolved.maps.thickness,
        #[cfg(feature = "material-maps")]
        resolved.maps.anisotropy,
    ];
    let threads = blocks::threads();
    let (mut slots, mut images) = (Vec::new(), Vec::new());
    for (slot, texture) in textures.into_iter().enumerate() {
        let Some(texture) = texture else {
            continue;
        };
        let content = content(slot, material.garment.is_some());
        let mut image = timed(&mut times.paint, || {
            pixels(texture, content, &mut remaining)
        })?;
        timed(&mut times.blocks, || {
            blocks::add_levels(&mut image, content, threads);
            blocks::compress(&mut image, content, cache.blocks, threads);
        });
        if let Some(data) = &mut image.data {
            data.shrink_to_fit();
        }
        slots.push(slot);
        images.push(image);
    }
    let note = PaintNote {
        material,
        kinds,
        slots,
        decode_cost: initial_budget - remaining,
    };
    Ok((note, images))
}

/// The first level of a texture as RGBA8. Its memory comes out of the budget of the build.
fn pixels(texture: MaterialTexture, content: Content, budget: &mut usize) -> HumanResult<Image> {
    let usages = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
    let format = Blocks::None.format(content);
    match texture.image {
        TextureImage::Png(bytes) => {
            // Package validation has checked PNG header and chunk bounds. Bound decoded pixels before allocation.
            let dimensions = bytes
                .get(16..24)
                .ok_or_else(|| error("missing PNG dimensions"))?;
            let side = |at: usize| {
                let side = dimensions[at..at + 4].try_into().expect("four bytes");
                u32::from_be_bytes(side) as usize
            };
            // PNG expands to at most RGBA8 or RGBA16. Reserve twice its decoded size
            // for decoder storage and the retained image, before the decoder runs.
            let pixel_bytes = if bytes.get(24) == Some(&16) { 16 } else { 8 };
            let estimate = side(0)
                .checked_mul(side(4))
                .and_then(|n| n.checked_mul(pixel_bytes))
                .ok_or_else(|| error("texture allocation overflow"))?;
            *budget = budget.checked_sub(estimate).ok_or_else(over_budget)?;
            let image = Image::from_buffer(
                &bytes,
                ImageType::Extension("png"),
                CompressedImageFormats::NONE,
                format.is_srgb(),
                ImageSampler::linear(),
                usages,
            )
            .map_err(|e| error(format!("cannot decode {}: {e}", texture.path)))?;
            if image.texture_descriptor.format == format {
                return Ok(image);
            }
            let mut converted = image
                .convert(TextureFormat::Rgba8UnormSrgb)
                .ok_or_else(|| error(format!("{} has an unknown format", texture.path)))?;
            converted.texture_descriptor.format = format;
            converted.sampler = ImageSampler::linear();
            Ok(converted)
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
            // The smaller levels together are a third of the image.
            let size = pixels.len() + pixels.len() / 3;
            *budget = budget.checked_sub(size).ok_or_else(over_budget)?;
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
            Ok(image)
        }
    }
}

/// What a mesh has beside its places, its normals and its skin.
enum Extras<'a> {
    /// What the shaders of the complete human read, for the material of the surface.
    Full {
        tangents: bool,
        hair: Option<&'a bevy_human_hair::FiberImages>,
    },
    /// A colour for each vertex, for a standard material.
    Plain(Option<Vec<[f32; 4]>>),
}

fn prepare_mesh(
    id: &AssetId,
    geometry: &RenderGeometry,
    weights: &[Vec<Influence>],
    skinning: Option<Skinning>,
    extras: Extras<'_>,
) -> HumanResult<RestMesh> {
    let (full, tangents, hair, colors) = match extras {
        Extras::Full { tangents, hair } => (true, tangents, hair, None),
        Extras::Plain(colors) => (false, false, None, colors),
    };
    // The hair shades with the frame of the hair around each strip, normals included.
    let strands = hair.map(|atlas| bevy_human_hair::strand_attributes(geometry, atlas));
    // The brows and the lashes draw each hair around its middle line.
    let strips = matches!(
        FaceKind::from_material(id),
        Some(FaceKind::Eyebrows | FaceKind::Lashes)
    );
    let hairs = (full && strips).then(|| Strands::of(geometry));
    let turned = match (&strands, &hairs) {
        (Some(strands), _) => Some(RenderGeometry {
            normals: strands.normals.clone(),
            ..geometry.clone()
        }),
        (_, Some(hairs)) => Some(RenderGeometry {
            positions: hairs.positions.clone(),
            normals: hairs.normals.clone(),
            ..geometry.clone()
        }),
        _ => None,
    };
    let geometry = turned.as_ref().unwrap_or(geometry);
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
    let normals = &geometry.normals;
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
    if full && *id == human_core::skin::material() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, crate::shading::shape(geometry));
    }
    if let Some(colors) = colors {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    if skinning == Some(Skinning::Gpu4) {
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
    // The hair material reads the fitted frame and the strand values of each strip.
    if let Some(strands) = strands {
        hair::add_strand_attributes(&mut mesh, strands);
    } else if let Some(hairs) = hairs {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, hairs.tangents);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, hairs.widths);
    } else if tangents && *id == FaceKind::Eyes.material() {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_TANGENT,
            human_core::face::eye_tangents(geometry),
        );
    } else if tangents && !geometry.indices.is_empty() {
        // A normal map and an anisotropy map need the directions of the UV axes.
        let tangents = geometry.tangents();
        if tangents.iter().flatten().any(|v| !v.is_finite()) {
            return Err(error("material has invalid UV tangents").with_asset(id));
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    }
    let bytes = mesh.get_vertex_buffer_size()
        + mesh.get_index_buffer_bytes().map_or(0, |bytes| bytes.len());
    let buffer = if skinning == Some(Skinning::CpuFull) {
        MeshBuffer::Cpu {
            template: mesh,
            geometry: Arc::new(geometry.clone()),
            weights: Arc::new(weights.to_vec()),
        }
    } else {
        MeshBuffer::Shared(Upload::new(mesh))
    };
    Ok(RestMesh {
        vertices: geometry.positions.len(),
        triangles: geometry.indices.len() / 3,
        bounds: if geometry.positions.is_empty() {
            None
        } else {
            Some(human_core::geometry::Bounds::from_positions(
                &geometry.positions,
            )?)
        },
        buffer,
        bytes,
    })
}

/// The rest mesh of a hair surface, with the vertices that the views draw.
#[cfg(feature = "hair-motion")]
pub(crate) fn hair_mesh(
    part: &human_core::build::GeneratedPart,
    atlas: &bevy_human_hair::FiberImages,
    skinning: Option<Skinning>,
) -> HumanResult<Mesh> {
    part_mesh(part, skinning, true, Some(atlas))
}

/// The rest mesh of a garment, with the vertices that the views draw.
#[cfg(feature = "cloth-motion")]
pub(crate) fn garment_mesh(
    part: &human_core::build::GeneratedPart,
    tangents: bool,
    skinning: Option<Skinning>,
) -> HumanResult<Mesh> {
    part_mesh(part, skinning, tangents, None)
}

#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
fn part_mesh(
    part: &human_core::build::GeneratedPart,
    skinning: Option<Skinning>,
    tangents: bool,
    hair: Option<&bevy_human_hair::FiberImages>,
) -> HumanResult<Mesh> {
    let (geometry, weights) = (&part.geometry, &part.skin_weights);
    let extras = Extras::Full { tangents, hair };
    let mesh = prepare_mesh(&part.material, geometry, weights, skinning, extras)?;
    Ok(match mesh.buffer {
        MeshBuffer::Cpu { template, .. } => template,
        MeshBuffer::Shared(mesh) => mesh.into_buffer(),
    })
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

    /// The normal maps are painted for the axes that Bevy gives a mesh.
    #[test]
    fn the_tangents_agree_with_those_of_bevy() {
        // A bent sheet, with the second half of its texture mirrored.
        let side = 12u32;
        let mut geometry = RenderGeometry::default();
        for y in 0..=side {
            for x in 0..=side {
                let (u, v) = (x as f32 / side as f32, y as f32 / side as f32);
                let angle = u * 2.0;
                geometry
                    .positions
                    .push(Vec3::new(angle.sin(), v + 0.2 * u, angle.cos()));
                geometry
                    .normals
                    .push(Vec3::new(angle.sin(), 0.0, angle.cos()));
                geometry.uvs.push(Vec2::new(u * (1.0 + 0.3 * v), 1.0 - v));
            }
        }
        let first = geometry.positions.len() as u32;
        for (position, uv) in geometry
            .positions
            .clone()
            .into_iter()
            .zip(geometry.uvs.clone())
        {
            geometry.positions.push(position - Vec3::Y * 3.0);
            geometry.uvs.push(Vec2::new(-uv.x, uv.y));
        }
        geometry.normals.extend_from_within(..);
        for start in [0, first] {
            for i in (0..side * side).map(|i| start + i / side * (side + 1) + i % side) {
                let (a, b, c, d) = (i, i + 1, i + side + 2, i + side + 1);
                geometry.indices.extend([a, b, c, a, c, d]);
            }
        }
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, geometry.positions.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, geometry.normals.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, geometry.uvs.clone());
        mesh.insert_indices(Indices::U32(geometry.indices.clone()));
        mesh.generate_tangents().unwrap();
        let Some(VertexAttributeValues::Float32x4(expected)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        else {
            panic!("no tangents");
        };
        for (own, expected) in geometry.tangents().iter().zip(expected) {
            assert_eq!(own[3], expected[3]);
            let (own, expected) = (Vec3::from_slice(own), Vec3::from_slice(expected));
            assert!(own.dot(expected) > 0.999, "{own} {expected}");
        }
    }

    #[test]
    fn fine_hair_keeps_its_color_at_partial_coverage() {
        let mut hair = image(
            2,
            2,
            vec![255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            true,
        );
        blocks::add_levels(&mut hair, Content::Color, 1);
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
        blocks::add_levels(&mut data, Content::Data, 1);
        assert_eq!(data.texture_descriptor.mip_level_count, 3);
        let bytes = data.data.as_ref().unwrap();
        assert_eq!(bytes.len(), (8 + 2 + 1) * 4);
        assert_eq!(bytes[..32], pixels[..]);
        assert_eq!(bytes[32..40], [128, 128, 128, 255, 100, 100, 100, 255]);
        assert_eq!(bytes[40..44], [114, 114, 114, 255]);
        // Colour: the mean of the linear values. Half of white is the sRGB value 188.
        let mut color = image(4, 2, pixels, true);
        blocks::add_levels(&mut color, Content::Color, 1);
        let bytes = color.data.as_ref().unwrap();
        assert_eq!(bytes[32..40], [188, 188, 188, 255, 100, 100, 100, 255]);
        // An image of one colour keeps its colour at each level.
        let mut plain = image(8, 8, [197, 140, 106, 255].repeat(64), true);
        blocks::add_levels(&mut plain, Content::Color, 1);
        assert_eq!(plain.texture_descriptor.mip_level_count, 4);
        let bytes = plain.data.as_ref().unwrap();
        assert_eq!(bytes.len(), (64 + 16 + 4 + 1) * 4);
        assert!(bytes.chunks(4).all(|pixel| pixel == [197, 140, 106, 255]));
    }
}

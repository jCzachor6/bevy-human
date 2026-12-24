//! Reserve a complete replacement before the first upload. Stage assets over as
//! many frames as necessary. Only the final commit changes the actor hierarchy.
use super::*;
use crate::{
    HumanOwned, HumanPart, HumanResourceLimits,
    registry::BuiltBody,
    shading::{ClothMaterial, Shading, SurfaceMaterial},
};
use bevy::{mesh::skinning::SkinnedMesh, render::render_resource::Face};
use bevy_human_hair::HairMaterial;
use std::{
    any::Any,
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

/// Move a worker buffer into Assets exactly once. Subsequent actors get its handle.
pub(super) struct Upload<T: Asset> {
    pending: Mutex<Option<T>>,
    handle: OnceLock<Handle<T>>,
}

impl<T: Asset> Upload<T> {
    pub(super) fn new(value: T) -> Self {
        Self {
            pending: Mutex::new(Some(value)),
            handle: OnceLock::new(),
        }
    }

    pub(super) fn into_buffer(self) -> T {
        self.pending
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .expect("unpublished worker image")
    }

    /// The value while it is on the worker.
    #[cfg(feature = "cloth-motion")]
    pub(super) fn copy(&self) -> Option<T>
    where
        T: Clone,
    {
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.clone()
    }

    pub(super) fn advance(&self, world: &mut World, budget: &mut usize) -> bool {
        if self.handle.get().is_some() {
            return true;
        }
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        self.handle.get_or_init(|| {
            let buffer = self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .unwrap();
            world.resource_mut::<Assets<T>>().add(buffer)
        });
        true
    }

    pub(super) fn handle(&self) -> Handle<T> {
        self.handle
            .get()
            .expect("upload completed before installation")
            .clone()
    }
}

// One allocation per immutable product, and one per actor-owned writable buffer.
// A pending or installed binding holds a second strong reference. Only the cache's
// last reference is eligible for eviction. Private buffers never enter the idle LRU.
#[derive(Clone)]
struct Allocation {
    owner: Arc<dyn Any + Send + Sync>,
    bytes: usize,
    cacheable: bool,
}

impl Allocation {
    fn shared<T: Any + Send + Sync>(owner: &Arc<T>, bytes: usize) -> Self {
        Self {
            owner: owner.clone(),
            bytes,
            cacheable: true,
        }
    }

    fn private(bytes: usize) -> Self {
        Self {
            owner: Arc::new(()),
            bytes,
            cacheable: false,
        }
    }

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
    }
}

#[derive(Default)]
struct Pool {
    entries: VecDeque<Allocation>,
    bytes: usize,
}

impl Pool {
    fn trim(&mut self, limit: usize) {
        // A paint holds the images that it shares with others. They are idle only after it is gone.
        loop {
            let count = self.entries.len();
            self.entries.retain(|entry| {
                let idle = Arc::strong_count(&entry.owner) == 1;
                let goes = idle && (!entry.cacheable || self.bytes > limit);
                if goes {
                    self.bytes -= entry.bytes;
                }
                !goes
            });
            if self.entries.len() == count {
                break;
            }
        }
    }

    fn reserve(&mut self, requested: Vec<Allocation>, limit: usize, name: &str) -> HumanResult<()> {
        let mut added = 0usize;
        for (i, request) in requested.iter().enumerate() {
            if !self.entries.iter().any(|e| e.same(request))
                && !requested[..i].iter().any(|e| e.same(request))
            {
                added = added.saturating_add(request.bytes);
            }
        }
        self.trim(limit.saturating_sub(added));
        if added > 0 && added > limit.saturating_sub(self.bytes) {
            return Err(HumanError::new(
                ErrorCode::HumanResourceLimit,
                "/surface",
                format!(
                    "the replacement needs {added} more {name} bytes, {} resident, limit {limit}",
                    self.bytes
                ),
            ));
        }
        for mut request in requested {
            if let Some(i) = self.entries.iter().position(|e| e.same(&request)) {
                request.cacheable = self.entries.remove(i).unwrap().cacheable;
            } else {
                // Incomplete or abandoned uploads must not populate the idle cache.
                request.cacheable = false;
                self.bytes += request.bytes;
            }
            self.entries.push_back(request);
        }
        Ok(())
    }

    fn committed<T: Any + Send + Sync>(&mut self, value: &Arc<T>) {
        let key = Allocation::shared(value, 0);
        if let Some(entry) = self.entries.iter_mut().find(|e| e.same(&key)) {
            entry.cacheable = true;
        }
    }
}

#[derive(Resource, Default)]
pub(crate) struct Residency {
    images: Pool,
    meshes: Pool,
}

pub(crate) fn trim(
    mut resident: ResMut<Residency>,
    limits: Res<HumanResourceLimits>,
    jobs: Res<crate::lifecycle::BuildJobs>,
    mut removed: RemovedComponents<Binding>,
) {
    let released = removed.read().count() > 0;
    if !released && !limits.is_changed() && !jobs.is_changed() && !resident.is_changed() {
        return;
    }
    let resident = resident.bypass_change_detection();
    resident.images.trim(limits.image_bytes);
    resident.meshes.trim(limits.mesh_bytes);
}

/// Memory that an actor holds beside its surfaces. It counts against the limits of the host
/// until this drops.
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
pub(crate) struct Lease {
    _parts: [Allocation; 2],
}

#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
impl Residency {
    /// Reserve the bytes of `data`, once for all actors that hold it, and the bytes that this
    /// actor has for itself.
    pub fn lease<T: Any + Send + Sync>(
        &mut self,
        (data, shared): (&Arc<T>, usize),
        own: usize,
        limit: usize,
    ) -> HumanResult<Lease> {
        let parts = [Allocation::shared(data, shared), Allocation::private(own)];
        self.meshes.reserve(parts.to_vec(), limit, "mesh")?;
        Ok(Lease { _parts: parts })
    }
}

#[derive(Clone)]
struct PrivateImage {
    slot: usize,
    handle: Handle<Image>,
    _allocation: Allocation,
}

// Only explicitly edited pixels survive a trip to another detail level.
// A slot is stable even if Bevy gives the restored source a new asset ID.
#[derive(Component, Default)]
struct SavedEdits(std::collections::BTreeMap<(HumanPart, PaintKey), Vec<PrivateImage>>);

#[derive(Component, Clone)]
pub(crate) struct Binding {
    surface: PreparedSurface,
    // These references protect the inverse bind asset and private uploads until despawn.
    binds: Option<Arc<Upload<SkinnedMeshInverseBindposes>>>,
    cpu: Option<Allocation>,
    edits: Vec<PrivateImage>,
}

impl Binding {
    /// The image of a slot: the one that the host edited, or the shared one.
    fn image(&self, slot: usize) -> Option<Handle<Image>> {
        let shared = self.surface.paint.images[slot].as_ref()?.handle();
        let edited = self.edits.iter().find(|edit| edit.slot == slot);
        Some(edited.map_or(shared, |edit| edit.handle.clone()))
    }
}

#[cfg(feature = "hair-motion")]
impl Binding {
    /// The fiber atlas of a hair surface.
    pub fn hair_atlas(&self) -> Option<Arc<bevy_human_hair::FiberImages>> {
        let hair = self.surface.paint.hair.as_ref()?;
        Some(hair.atlas().clone())
    }
}

/// Make inactive detail buffers eligible for immediate release after the swap.
/// Live actors and still staged sets keep their own strong references.
pub(crate) fn retire(world: &mut World, entity: Entity) {
    let Some(binding) = world.get::<Binding>(entity) else {
        return;
    };
    let mesh = Allocation::shared(&binding.surface.mesh, 0);
    let paint = Allocation::shared(&binding.surface.paint, 0);
    if !binding.edits.is_empty()
        && let Some(key) = &binding.surface.paint_key
    {
        let root = world.get::<HumanOwned>(entity).unwrap().root;
        let key = (binding.surface.part.clone(), key.clone());
        let edits = binding.edits.clone();
        world
            .entity_mut(root)
            .entry::<SavedEdits>()
            .or_default()
            .into_mut()
            .0
            .insert(key, edits);
    }
    let mut pools = world.resource_mut::<Residency>();
    for entry in &mut pools.meshes.entries {
        if entry.same(&mesh) {
            entry.cacheable = false;
        }
    }
    for entry in &mut pools.images.entries {
        if entry.same(&paint) {
            entry.cacheable = false;
        }
    }
}

struct PartUpload {
    part: HumanPart,
    keep: Option<Entity>,
    binding: Binding,
    mesh: Option<Handle<Mesh>>,
    material: Option<SurfaceMaterial>,
}

#[derive(Default)]
pub(crate) struct Uploads {
    parts: Vec<PartUpload>,
}

impl Uploads {
    pub fn keeps(&self, entity: Entity) -> bool {
        self.parts.iter().any(|part| part.keep == Some(entity))
    }

    fn reserve(&mut self, world: &mut World, root: Entity, body: &BuiltBody) -> HumanResult<()> {
        let prepared = &body.surfaces;
        if prepared.surfaces.is_empty() {
            return Err(error("the visual set is incomplete"));
        }
        let mut images = Vec::new();
        let mut meshes = Vec::new();
        if let Some(binds) = &prepared.binds {
            meshes.push(Allocation::shared(
                binds,
                body.variant.inverse_binds.len() * size_of::<Mat4>(),
            ));
        }
        // The hair keeps its strips and the pixels of its atlas for the other levels.
        for build in body.variant.products.hair.values() {
            meshes.push(Allocation::shared(build, build.bytes()));
        }
        for fibers in prepared.fibers() {
            images.push(Allocation::shared(fibers, fibers.bytes()));
        }
        for surface in &prepared.surfaces {
            let part = surface.part.clone();
            let old = world
                .get::<Children>(root)
                .into_iter()
                .flatten()
                .find_map(|&child| {
                    if surface.proxy
                        || world.get::<HumanPart>(child)? != &part
                        || world.get::<HumanOwned>(child)?.root != root
                        || self.keeps(child)
                    {
                        return None;
                    }
                    Some((child, world.get::<Binding>(child)?))
                });
            let keep = old
                .filter(|(_, old)| Arc::ptr_eq(&old.surface.mesh, &surface.mesh))
                .filter(|(child, _)| world.get::<Mesh3d>(*child).is_some());
            let same_paint = old.filter(|(_, old)| Arc::ptr_eq(&old.surface.paint, &surface.paint));
            // A recolour of the hair shares the images but not the material.
            let same_material = same_paint.filter(|(_, old)| {
                old.surface.overrides == surface.overrides
                    && old.surface.look == surface.look
                    && old.surface.dress == surface.dress
            });
            let material = same_material.and_then(|(child, _)| SurfaceMaterial::of(world, child));
            let edits = same_paint
                .map(|(_, old)| old.edits.clone())
                .or_else(|| {
                    let key = surface.paint_key.as_ref()?;
                    world
                        .get::<SavedEdits>(root)?
                        .0
                        .get(&(part.clone(), key.clone()))
                        .cloned()
                })
                .unwrap_or_default();
            images.push(Allocation::shared(&surface.paint, surface.paint.bytes));
            if let Some(garment) = &surface.paint.garment {
                images.extend(garment.shared().map(|i| Allocation::shared(i, i.bytes)));
            }
            meshes.push(Allocation::shared(&surface.mesh, surface.mesh.bytes));
            let cpu = if matches!(surface.mesh.buffer, MeshBuffer::Cpu { .. }) {
                let allocation = keep
                    .and_then(|(_, old)| old.cpu.clone())
                    .unwrap_or_else(|| Allocation::private(surface.mesh.bytes));
                meshes.push(allocation.clone());
                Some(allocation)
            } else {
                None
            };
            self.parts.push(PartUpload {
                part,
                keep: keep.map(|(child, _)| child),
                binding: Binding {
                    surface: surface.clone(),
                    binds: prepared.binds.clone(),
                    cpu,
                    edits,
                },
                mesh: keep.map(|(child, _)| world.get::<Mesh3d>(child).unwrap().0.clone()),
                material,
            });
        }
        let limits = *world.resource::<HumanResourceLimits>();
        let mut resident = world.resource_mut::<Residency>();
        resident
            .images
            .reserve(images, limits.image_bytes, "image")?;
        resident.meshes.reserve(meshes, limits.mesh_bytes, "mesh")
    }

    pub fn advance(
        &mut self,
        world: &mut World,
        root: Entity,
        body: &BuiltBody,
        budget: &mut usize,
    ) -> HumanResult<bool> {
        if self.parts.is_empty() {
            if *budget == 0 {
                return Ok(false);
            }
            self.reserve(world, root, body)?;
        }
        if let Some(binds) = &body.surfaces.binds
            && !binds.advance(world, budget)
        {
            return Ok(false);
        }
        for part in &mut self.parts {
            let surface = &part.binding.surface;
            if let Some(old) = part.keep
                && world.get::<Binding>(old).is_none()
            {
                return Err(error("the host removed a surface during replacement"));
            }
            if part.material.is_none() {
                for image in surface.paint.images.iter().flatten() {
                    if !image.advance(world, budget) {
                        return Ok(false);
                    }
                }
                if let Some(hair) = &surface.paint.hair
                    && !hair.advance(world, budget)
                {
                    return Ok(false);
                }
                if let Some(garment) = &surface.paint.garment
                    && !garment.advance(world, budget)
                {
                    return Ok(false);
                }
                if *budget == 0 {
                    return Ok(false);
                }
                *budget -= 1;
                part.material = Some(match &surface.paint.hair {
                    Some(hair) => {
                        let look = surface
                            .look
                            .ok_or_else(|| error("the hair surface has no colour"))?;
                        let material = hair.material(world, look);
                        SurfaceMaterial::Hair(
                            world.resource_mut::<Assets<HairMaterial>>().add(material),
                        )
                    }
                    None => {
                        let level = body.surfaces.spec.level;
                        let shading = if surface.proxy || body.stage == HumanStage::Simple {
                            Shading::Standard
                        } else {
                            Shading::of(&surface.part, &surface.paint.material.id, level)
                        };
                        let base = material(&part.binding);
                        match (&surface.paint.garment, &surface.dress) {
                            // At each level: the sheet of a sewn garment holds data in place of
                            // colours, and only this material can read them.
                            (Some(garment), Some(look)) => {
                                let relief = part.binding.image(1);
                                let material = garment.material(base, relief, look);
                                SurfaceMaterial::Cloth(
                                    world.resource_mut::<Assets<ClothMaterial>>().add(material),
                                )
                            }
                            _ => {
                                let tissue = part.binding.image(4);
                                SurfaceMaterial::add(world, shading, base, tissue)
                            }
                        }
                    }
                });
            }
            if part.mesh.is_none() {
                part.mesh = Some(match &surface.mesh.buffer {
                    MeshBuffer::Cpu { template: mesh, .. } => {
                        if *budget == 0 {
                            return Ok(false);
                        }
                        *budget -= 1;
                        world.resource_mut::<Assets<Mesh>>().add(mesh.clone())
                    }
                    MeshBuffer::Shared(mesh) => {
                        if !mesh.advance(world, budget) {
                            return Ok(false);
                        }
                        mesh.handle()
                    }
                });
            }
        }
        Ok(true)
    }

    pub fn install(
        self,
        world: &mut World,
        root: Entity,
        generation: u64,
        body: &BuiltBody,
    ) -> Vec<String> {
        #[cfg(feature = "hair-motion")]
        crate::hair_motion::show_skinned(world, root);
        #[cfg(feature = "cloth-motion")]
        crate::cloth_motion::show_skinned(world, root);
        let joints = world
            .get::<crate::HumanSkeleton>(root)
            .map(|s| s.joints.clone())
            .unwrap_or_default();
        if world
            .get::<crate::HumanActive>(root)
            .is_some_and(|old| old.generation != generation)
        {
            world.entity_mut(root).remove::<SavedEdits>();
        }
        let mut warnings = Vec::new();
        for staged in self.parts {
            let PartUpload {
                part,
                keep,
                binding,
                mesh,
                material,
            } = staged;
            let surface = &binding.surface;
            let paint = &surface.paint;
            let mut resident = world.resource_mut::<Residency>();
            resident.images.committed(paint);
            resident.meshes.committed(&surface.mesh);
            if let Some(binds) = &binding.binds {
                resident.meshes.committed(binds);
            }
            warnings.extend(
                paint
                    .material
                    .diagnostics
                    .iter()
                    .map(|message| format!("{}: {message}", paint.material.id)),
            );
            let material = material.unwrap();
            let transmits = material
                .base(world)
                .is_some_and(|m| m.diffuse_transmission > 0.);
            let owned = HumanOwned { root, generation };
            let old = world
                .get::<Children>(root)
                .into_iter()
                .flatten()
                .copied()
                .find(|&child| {
                    world.get::<HumanPart>(child) == Some(&part)
                        && world
                            .get::<HumanOwned>(child)
                            .is_some_and(|o| o.root == root)
                });
            let required =
                old.is_some_and(|child| world.get::<crate::HumanMeshRequired>(child).is_some());
            let entity = if let Some(entity) = keep {
                world.entity_mut(entity).insert(owned);
                entity
            } else {
                let visibility = if !surface.proxy
                    && world
                        .get::<crate::HumanHiddenParts>(root)
                        .is_some_and(|hidden| hidden.is_hidden(&part))
                {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                };
                world
                    .spawn((
                        ChildOf(root),
                        owned,
                        Transform::default(),
                        Mesh3d(mesh.unwrap()),
                        visibility,
                    ))
                    .id()
            };
            if surface.proxy {
                // Bevy lights query Mesh3d directly. An empty visibility class
                // keeps this caster out of the main camera's draw lists.
                world.entity_mut(entity).insert((
                    crate::HumanShadowProxy,
                    bevy::camera::visibility::VisibilityClass::default(),
                ));
            } else if keep.is_none() {
                world.entity_mut(entity).insert(part.clone());
                if is_face_hair(&part) {
                    world
                        .entity_mut(entity)
                        .insert(bevy::light::NotShadowCaster);
                }
                if required {
                    world.entity_mut(entity).insert(crate::HumanMeshRequired);
                }
            }
            if body.surfaces.has_source()
                && let Some(layers) = world
                    .get::<bevy::camera::visibility::RenderLayers>(root)
                    .cloned()
            {
                world.entity_mut(entity).insert(layers);
            }
            if SurfaceMaterial::of(world, entity).as_ref() != Some(&material) {
                material.install(world, entity);
                if transmits {
                    world
                        .entity_mut(entity)
                        .insert(bevy::light::TransmittedShadowReceiver);
                } else {
                    world
                        .entity_mut(entity)
                        .remove::<bevy::light::TransmittedShadowReceiver>();
                }
            }
            if let Some(binds) = &binding.binds {
                if world
                    .get::<SkinnedMesh>(entity)
                    .is_none_or(|s| s.joints != joints || s.inverse_bindposes != binds.handle())
                {
                    world.entity_mut(entity).insert((
                        SkinnedMesh {
                            inverse_bindposes: binds.handle(),
                            joints: joints.clone(),
                        },
                        bevy::camera::visibility::DynamicSkinnedMeshBounds,
                    ));
                }
            } else if let MeshBuffer::Cpu {
                template: rest,
                geometry,
                weights,
            } = &surface.mesh.buffer
            {
                if let Some(mut skin) = world.get_mut::<crate::HumanCpuSkin>(entity) {
                    if skin.joints != joints {
                        skin.joints.clone_from(&joints);
                    }
                } else {
                    world.entity_mut(entity).insert(crate::HumanCpuSkin {
                        skeleton: root,
                        joints: joints.clone(),
                        inverse_binds: body.variant.inverse_binds.clone(),
                        weights: weights.clone(),
                        rest_geometry: geometry.clone(),
                    });
                }
                // Each surface keeps its fitted frame; the pose turns it with the skin.
                if world.get::<crate::skin::FittedTangents>(entity).is_none()
                    && let Some(VertexAttributeValues::Float32x4(rest)) =
                        rest.attribute(Mesh::ATTRIBUTE_TANGENT)
                {
                    world
                        .entity_mut(entity)
                        .insert(crate::skin::FittedTangents(rest.clone()));
                }
            }
            world.entity_mut(entity).insert(binding);
        }
        warnings
    }
}

fn material(binding: &Binding) -> StandardMaterial {
    let surface = &binding.surface;
    let paint = &surface.paint;
    let [
        color,
        normal,
        occlusion,
        surface_map,
        coat,
        thickness,
        anisotropy,
    ] = std::array::from_fn(|slot| binding.image(slot));
    let mut data = paint.material.clone();
    let mut kinds = paint.kinds.clone();
    let normal = if paint.garment.is_some() {
        // The cloth shader reads the dyes and the relief from its own values and images.
        data.color_srgba = [1.; 4];
        None
    } else {
        normal
    };
    if let Some(overrides) = &surface.overrides {
        human_assets::export::apply_surface(&mut data, overrides);
        if overrides.roughness.is_some() {
            kinds.remove(&MapKind::Roughness);
        }
    }
    let mut material = StandardMaterial {
        base_color: Color::srgba(
            data.color_srgba[0],
            data.color_srgba[1],
            data.color_srgba[2],
            data.color_srgba[3],
        ),
        base_color_texture: color,
        normal_map_texture: normal,
        occlusion_texture: occlusion,
        flip_normal_map_y: data.flip_normal_y,
        perceptual_roughness: data.roughness,
        metallic: data.metallic,
        double_sided: data.double_sided,
        cull_mode: if data.double_sided {
            None
        } else {
            Some(Face::Back)
        },
        alpha_mode: if let Some(cutoff) = data.alpha_cutoff {
            AlphaMode::Mask(cutoff)
        } else if data.alpha_blend {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        ..default()
    };
    // The shader of the skin reads its second image itself: see `shading::pack`.
    let coat = coat
        .filter(|_| kinds.contains(&MapKind::Clearcoat) || kinds.contains(&MapKind::Subsurface));
    crate::surfaces::apply_maps(
        &mut material,
        &kinds,
        &crate::surfaces::MapImages {
            surface: surface_map,
            coat,
            thickness,
            anisotropy,
        },
    );
    material
}

/// Edit the first level of a texture on one generated surface. Pass the entity
/// with HumanPart and a handle from its [`human_material`](crate::human_material). The callback
/// receives row-major RGBA bytes; a normal map has its x, y and z in them.
///
/// The first edit makes an RGBA8 copy for this actor, also where the shared image is compressed.
/// All slots of that material that use the packed image switch together. The smaller levels
/// are made again after each edit.
pub fn edit_human_image(
    world: &mut World,
    part: Entity,
    source: &Handle<Image>,
    edit: impl FnOnce(&mut [u8]),
) -> HumanResult<Handle<Image>> {
    let binding = world
        .get::<Binding>(part)
        .ok_or_else(|| error("expected a generated surface"))?;
    if binding.surface.paint.hair.is_some() {
        return Err(error("the hair material has no editable images"));
    }
    let known = binding.edits.iter().find(|edit| edit.handle == *source);
    let known = known.map(|edit| edit.slot);
    let shared = binding.surface.paint.images.iter().position(|image| {
        let image = image.as_ref();
        image.is_some_and(|image| image.handle.get() == Some(source))
    });
    let slot = known
        .or(shared)
        .ok_or_else(|| error("the image does not belong to this surface material"))?;
    let content = binding.surface.paint.content(slot);
    let handle = match known {
        Some(_) => source.clone(),
        None => own_image(world, part, slot, content, source)?,
    };
    let mut images = world.resource_mut::<Assets<Image>>();
    let mut image = images
        .get_mut(&handle)
        .ok_or_else(|| error("missing image"))?;
    let first = image.width() as usize * image.height() as usize * 4;
    let data = image.data.as_mut();
    let data = data.ok_or_else(|| error("missing image pixels"))?;
    data.truncate(first);
    edit(data);
    blocks::add_levels(&mut image, content, blocks::threads());
    Ok(handle)
}

/// Give a surface its own copy of a shared image, as RGBA8.
fn own_image(
    world: &mut World,
    part: Entity,
    slot: usize,
    content: Content,
    source: &Handle<Image>,
) -> HumanResult<Handle<Image>> {
    let surface =
        SurfaceMaterial::of(world, part).ok_or_else(|| error("missing surface material"))?;
    let mut material = surface
        .base(world)
        .ok_or_else(|| error("missing surface material"))?
        .clone();
    let slots = [
        &mut material.base_color_texture,
        &mut material.normal_map_texture,
        &mut material.occlusion_texture,
        &mut material.metallic_roughness_texture,
        #[cfg(feature = "material-maps")]
        &mut material.specular_texture,
        #[cfg(feature = "material-maps")]
        &mut material.clearcoat_texture,
        #[cfg(feature = "material-maps")]
        &mut material.clearcoat_roughness_texture,
        #[cfg(feature = "material-maps")]
        &mut material.diffuse_transmission_texture,
        #[cfg(feature = "material-maps")]
        &mut material.thickness_texture,
        #[cfg(feature = "material-maps")]
        &mut material.anisotropy_texture,
    ];
    if !slots.iter().any(|slot| slot.as_ref() == Some(source)) {
        return Err(error("the image does not belong to this surface material"));
    }
    let image = world
        .resource::<Assets<Image>>()
        .get(source)
        .ok_or_else(|| error("missing image"))?;
    let pixels = blocks::first_level(image)?;
    let mut copy = image.clone();
    copy.texture_descriptor.format = Blocks::None.format(content);
    let allocation = Allocation::private(pixels.len() + pixels.len() / 3);
    copy.data = Some(pixels);
    let limit = world.resource::<HumanResourceLimits>().image_bytes;
    world
        .resource_mut::<Residency>()
        .images
        .reserve(vec![allocation.clone()], limit, "image")?;
    let handle = world.resource_mut::<Assets<Image>>().add(copy);
    for slot in slots {
        if slot.as_ref() == Some(source) {
            *slot = Some(handle.clone());
        }
    }
    surface.edit(world, |base| *base = material);
    let mut binding = world.get_mut::<Binding>(part).expect("found above");
    binding.edits.push(PrivateImage {
        slot,
        handle: handle.clone(),
        _allocation: allocation,
    });
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_image_goes_with_the_last_paint_that_holds_it() {
        let image = Arc::new("image");
        let paint = Arc::new(image.clone());
        let mut pool = Pool::default();
        let list = vec![Allocation::shared(&image, 3), Allocation::shared(&paint, 4)];
        pool.reserve(list, 10, "image").unwrap();
        pool.committed(&image);
        pool.committed(&paint);
        drop(image);
        pool.trim(0);
        assert_eq!((pool.entries.len(), pool.bytes), (2, 7), "an actor uses it");
        drop(paint);
        pool.trim(10);
        assert_eq!(pool.entries.len(), 2, "it stays for the next actor");
        pool.trim(0);
        assert_eq!((pool.entries.len(), pool.bytes), (0, 0));
    }
}

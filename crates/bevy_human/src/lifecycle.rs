//! Request intake and one-generation commits. Workers never borrow the world.
use crate::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanFailed, HumanReady, HumanRequest,
    assets::HumanRecipeAsset,
    registry::{BuiltBody, HumanPackageRegistry},
};
use bevy::{
    asset::{AssetId, LoadState},
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
use human_core::deform::logical_position_digest;
use human_core::{ErrorCode, HumanError, HumanRecipe, recipe::Skinning, rig::gpu4_weights};

const MAX_ACTIVE_BUILDS: usize = 2;

#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum HumanSet {
    Collect,
    Commit,
}

#[derive(Clone, PartialEq)]
enum Fingerprint {
    Inline(HumanRecipe),
    Asset(AssetId<HumanRecipeAsset>, HumanRecipe),
}

#[derive(Component, Default)]
struct HumanRuntime {
    generation: u64,
    fingerprint: Option<Fingerprint>,
    settled: Option<u64>,
    failure_key: Option<String>,
}

enum Resolution {
    Waiting,
    Ready(Box<Fingerprint>),
    Failed(HumanError),
}

struct Job {
    entity: Entity,
    generation: u64,
    task: Task<human_core::HumanResult<BuiltBody>>,
}

#[derive(Resource, Default)]
pub(crate) struct BuildJobs {
    jobs: Vec<Job>,
}

pub fn collect(world: &mut World) {
    let Some(registry) = world.get_resource::<HumanPackageRegistry>().cloned() else {
        let pending = query_entities(world);
        for entity in pending {
            let generation = ensure_runtime(world, entity);
            let settled = world
                .get::<HumanRuntime>(entity)
                .and_then(|runtime| runtime.settled);
            if settled == Some(generation) && generation > 0 {
                continue;
            }
            let next = generation.max(1);
            if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
                runtime.generation = next;
            }
            fail(
                world,
                entity,
                next,
                HumanError::new(
                    ErrorCode::HumanInfrastructure,
                    "",
                    "install HumanPackageRegistry before requesting a human",
                ),
            );
        }
        return;
    };
    let server = world.resource::<AssetServer>().clone();
    let requests = query_requests(world);
    for (entity, request) in requests {
        ensure_runtime(world, entity);
        match resolve(world, &server, &request) {
            Resolution::Waiting => {
                if world.get::<HumanActive>(entity).is_none() {
                    world.entity_mut(entity).insert(HumanBuildState::Loading);
                }
            }
            Resolution::Failed(error) => settle_failure(world, entity, error),
            Resolution::Ready(fingerprint) => {
                start_if_needed(world, &registry, entity, *fingerprint)
            }
        }
    }
    refresh_in_flight(world);
}

pub fn commit(world: &mut World) {
    let taken = std::mem::take(&mut world.resource_mut::<BuildJobs>().jobs);
    let mut finished = Vec::new();
    let mut pending = Vec::new();
    for mut job in taken {
        // A running synchronous decoder cannot stop midway through a poll.
        // Keep even despawned roots' jobs in the bound until their buffers are released.
        match future::block_on(future::poll_once(&mut job.task)) {
            Some(result) => finished.push((job.entity, job.generation, result)),
            None => pending.push(job),
        }
    }
    world.resource_mut::<BuildJobs>().jobs = pending;
    for (entity, generation, result) in finished {
        apply(world, entity, generation, result);
    }
    refresh_in_flight(world);
}

fn query_entities(world: &mut World) -> Vec<Entity> {
    let mut query = world.query_filtered::<Entity, With<HumanRequest>>();
    query.iter(world).collect()
}

fn query_requests(world: &mut World) -> Vec<(Entity, HumanRequest)> {
    let mut query = world.query::<(Entity, &HumanRequest)>();
    query
        .iter(world)
        .map(|(entity, request)| (entity, request.clone()))
        .collect()
}

fn ensure_runtime(world: &mut World, entity: Entity) -> u64 {
    if world.get::<HumanRuntime>(entity).is_none() {
        world.entity_mut(entity).insert((
            HumanRuntime::default(),
            HumanBuildState::Loading,
            HumanDiagnostics::default(),
        ));
    }
    world
        .get::<HumanRuntime>(entity)
        .map(|runtime| runtime.generation)
        .unwrap_or(0)
}

fn resolve(world: &World, server: &AssetServer, request: &HumanRequest) -> Resolution {
    match request {
        HumanRequest::Recipe(recipe) => {
            Resolution::Ready(Box::new(Fingerprint::Inline((**recipe).clone())))
        }
        HumanRequest::Asset(handle) => match server.load_state(handle) {
            LoadState::Loaded => match world.get_resource::<Assets<HumanRecipeAsset>>() {
                Some(assets) => assets.get(handle).map_or_else(
                    || {
                        Resolution::Failed(HumanError::new(
                            ErrorCode::HumanMissingAsset,
                            "",
                            "loaded recipe asset is missing",
                        ))
                    },
                    |asset| {
                        Resolution::Ready(Box::new(Fingerprint::Asset(
                            handle.id(),
                            asset.0.recipe().clone(),
                        )))
                    },
                ),
                None => Resolution::Waiting,
            },
            LoadState::Failed(error) => Resolution::Failed(HumanError::new(
                ErrorCode::HumanSyntax,
                "",
                format!("recipe failed to load: {error}"),
            )),
            LoadState::NotLoaded | LoadState::Loading => Resolution::Waiting,
        },
    }
}

fn settle_failure(world: &mut World, entity: Entity, error: HumanError) {
    let key = error.to_string();
    let same = world.get::<HumanRuntime>(entity).is_some_and(|runtime| {
        runtime.failure_key.as_deref() == Some(key.as_str())
            && runtime.settled == Some(runtime.generation)
    });
    if same {
        return;
    }
    let generation = world
        .get::<HumanRuntime>(entity)
        .map(|runtime| runtime.generation.saturating_add(1))
        .unwrap_or(1);
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
        runtime.generation = generation;
        runtime.fingerprint = None;
        runtime.failure_key = Some(key);
    }
    fail(world, entity, generation, error);
}

fn start_if_needed(
    world: &mut World,
    registry: &HumanPackageRegistry,
    entity: Entity,
    fingerprint: Fingerprint,
) {
    let changed = world
        .get::<HumanRuntime>(entity)
        .is_none_or(|runtime| runtime.fingerprint.as_ref() != Some(&fingerprint));
    if changed {
        let generation = world
            .get::<HumanRuntime>(entity)
            .map(|runtime| runtime.generation.saturating_add(1))
            .unwrap_or(1);
        if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
            runtime.generation = generation;
            runtime.fingerprint = Some(fingerprint.clone());
            runtime.settled = None;
            runtime.failure_key = None;
        }
    }
    let Some(generation) = world
        .get::<HumanRuntime>(entity)
        .map(|runtime| runtime.generation)
    else {
        return;
    };
    let settled = world
        .get::<HumanRuntime>(entity)
        .and_then(|runtime| runtime.settled);
    if settled == Some(generation) {
        // A successful resubmission of the installed recipe reuses its generation.
        #[cfg(feature = "tinynedo")]
        if !changed
            && world
                .get::<HumanActive>(entity)
                .is_some_and(|active| active.generation == generation)
            && world
                .entity(entity)
                .get_ref::<HumanRequest>()
                .is_some_and(|request| request.is_changed())
            && let Some(mut epoch) = world.get_mut::<crate::cloth::ClothEpoch>(entity)
        {
            epoch.0 = epoch.0.wrapping_add(1);
        }
        return;
    }
    // Obsolete jobs still hold buffers until they finish. Count them in the bound.
    if world.resource::<BuildJobs>().jobs.len() >= MAX_ACTIVE_BUILDS {
        world.entity_mut(entity).insert(HumanBuildState::Loading);
        return;
    }
    let Some(pool) = AsyncComputeTaskPool::try_get() else {
        fail(
            world,
            entity,
            generation,
            HumanError::new(
                ErrorCode::HumanInfrastructure,
                "",
                "AsyncComputeTaskPool is not initialized",
            ),
        );
        return;
    };
    let recipe = match fingerprint {
        Fingerprint::Inline(recipe) | Fingerprint::Asset(_, recipe) => recipe,
    };
    let registry = registry.clone();
    let task = pool.spawn(async move { registry.build(recipe.validate()?) });
    world.resource_mut::<BuildJobs>().jobs.push(Job {
        entity,
        generation,
        task,
    });
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
        runtime.settled = Some(generation);
    }
    world.entity_mut(entity).insert(HumanBuildState::Building);
}

fn apply(
    world: &mut World,
    entity: Entity,
    generation: u64,
    result: human_core::HumanResult<BuiltBody>,
) {
    let current = world
        .get::<HumanRuntime>(entity)
        .map(|runtime| runtime.generation);
    if current != Some(generation) {
        return;
    }
    match result {
        Ok(body) => match install_body(world, entity, generation, body) {
            Ok(()) => {}
            Err(error) => fail(world, entity, generation, error),
        },
        Err(error) => fail(world, entity, generation, error),
    }
}

fn fail(world: &mut World, entity: Entity, generation: u64, error: HumanError) {
    let previous = world.get::<HumanActive>(entity).is_some();
    world.entity_mut(entity).insert((
        HumanBuildState::Failed(error.clone()),
        HumanDiagnostics {
            errors: vec![error.clone()],
            warnings: Vec::new(),
            generation,
            in_flight: 0,
        },
    ));
    if let Some(mut runtime) = world.get_mut::<HumanRuntime>(entity) {
        runtime.settled = Some(generation);
    }
    world
        .resource_mut::<Messages<HumanFailed>>()
        .write(HumanFailed {
            entity,
            error,
            previous_generation_active: previous,
        });
}

fn job_pairs(world: &World) -> Vec<(Entity, u64)> {
    world
        .resource::<BuildJobs>()
        .jobs
        .iter()
        .map(|job| (job.entity, job.generation))
        .collect()
}

fn refresh_in_flight(world: &mut World) {
    let pairs = job_pairs(world);
    let entities = query_entities(world);
    for entity in entities {
        let in_flight = pairs.iter().filter(|(root, _)| *root == entity).count();
        if let Some(mut diagnostics) = world.get_mut::<HumanDiagnostics>(entity) {
            diagnostics.in_flight = in_flight;
        }
    }
}

/// The parts of a built body every build installs, with or without a renderer.
struct Plan {
    generated: std::sync::Arc<human_core::build::GeneratedHuman>,
    skinning: Option<Skinning>,
    animation: Option<std::sync::Arc<human_core::animation::AdaptedClip>>,
    playback: Option<human_core::animation::ClipPlayback>,
    outfit: std::sync::Arc<human_core::attachment::OutfitAssets>,
    visible_min_y: f32,
    skin_stats: crate::HumanSkinning,
}

/// The parts of a built body that only a renderer shows.
#[cfg(feature = "render")]
struct RenderParts {
    surfaces: Vec<crate::surfaces::PreparedSurface>,
    #[cfg(feature = "tinynedo")]
    cloth_profile: bool,
    #[cfg(feature = "tinynedo")]
    profile: crate::cloth::Profile,
    #[cfg(feature = "tinynedo")]
    physics: human_core::recipe::Physics,
    #[cfg(feature = "tinynedo")]
    hair_profile: Option<crate::cloth::HairKind>,
}

/// Install one complete generation. Every step that can fail runs before the first
/// change of the world, so an error leaves the previous generation fully in place.
fn install_body(
    world: &mut World,
    entity: Entity,
    generation: u64,
    body: BuiltBody,
) -> human_core::HumanResult<()> {
    #[cfg(feature = "render")]
    if body.surfaces.len() != body.generated.attachments.len() + 1 {
        return Err(HumanError::new(
            ErrorCode::HumanInfrastructure,
            "",
            "prepared surface count differs",
        ));
    }
    let skin_stats = skin_statistics(&body.generated, body.skinning)?;
    #[cfg(feature = "render")]
    let mut render = RenderParts {
        surfaces: body.surfaces,
        #[cfg(feature = "tinynedo")]
        cloth_profile: body.cloth_profile,
        #[cfg(feature = "tinynedo")]
        profile: body.profile,
        #[cfg(feature = "tinynedo")]
        physics: body.physics,
        #[cfg(feature = "tinynedo")]
        hair_profile: body.hair_profile,
    };
    let plan = Plan {
        generated: std::sync::Arc::new(body.generated),
        skinning: body.skinning,
        animation: body.animation,
        playback: body.playback,
        outfit: body.outfit,
        visible_min_y: body.visible_min_y,
        skin_stats,
    };
    let previous = owned_entities(world, entity);
    install_skeleton(world, entity, generation, &plan);
    #[cfg(feature = "render")]
    let mut warnings = install_surfaces(world, entity, generation, &plan, &mut render);
    #[cfg(not(feature = "render"))]
    let mut warnings = Vec::new();
    for child in previous {
        // A parent joint can already have removed this descendant.
        let _ = world.try_despawn(child);
    }
    #[cfg(feature = "render")]
    finish_render(world, entity, &render);
    warnings.extend(
        plan.generated
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.to_string()),
    );
    if plan.skinning == Some(Skinning::Gpu4) && plan.skin_stats.gpu4_max_discarded_weight > 0.0 {
        warnings.push(format!(
            "gpu4 discarded weight: max {:.6}, total {:.6} across the body and attachments",
            plan.skin_stats.gpu4_max_discarded_weight, plan.skin_stats.gpu4_total_discarded_weight
        ));
    }
    commit_ready(world, entity, generation, plan, warnings);
    Ok(())
}

/// Count the weights the GPU path drops and the error of the bind pose. This is the only
/// fallible work of an installation besides the render checks.
fn skin_statistics(
    generated: &human_core::build::GeneratedHuman,
    skinning: Option<Skinning>,
) -> human_core::HumanResult<crate::HumanSkinning> {
    let Some(rig) = generated.rig.as_ref() else {
        return Ok(crate::HumanSkinning::default());
    };
    let gpu = gpu4_weights(&generated.body_weights)?;
    let mut max_discarded = gpu.max_discarded();
    let mut total_discarded = gpu.total_discarded();
    for part in &generated.attachments {
        let gpu = gpu4_weights(&part.skin_weights)?;
        max_discarded = max_discarded.max(gpu.max_discarded());
        total_discarded += gpu.total_discarded();
    }
    Ok(crate::HumanSkinning {
        mode: skinning,
        joints: rig.bones.len(),
        canonical_joints: rig.canonical_joints,
        gpu4_max_discarded_weight: max_discarded,
        gpu4_total_discarded_weight: total_discarded,
        bind_pose_max_error: human_core::rig::bind_pose_max_error_for(
            rig,
            &generated.logical_positions,
        )?,
        attachment_skin_vertices: generated
            .attachments
            .iter()
            .map(|part| part.skin_weights.len())
            .sum(),
    })
}

/// Every entity the plugin created for this root so far.
fn owned_entities(world: &mut World, root: Entity) -> Vec<Entity> {
    let mut query = world.query::<(Entity, &crate::HumanOwned)>();
    query
        .iter(world)
        .filter_map(|(child, owned)| (owned.root == root).then_some(child))
        .collect()
}

/// Replace the skeleton, the pose and the drivers of the root. A rebuild can remove a rig,
/// clip, or face layer, so no driver whose joint list belongs to the old skeleton stays.
fn install_skeleton(world: &mut World, entity: Entity, generation: u64, plan: &Plan) {
    let generated = &plan.generated;
    world.entity_mut(entity).remove::<(
        crate::HumanAnimation,
        crate::HumanFacialPose,
        crate::HumanRootMotion,
        crate::HumanSkeleton,
    )>();
    let Some(rig) = generated.rig.as_ref() else {
        return;
    };
    let mut joints = Vec::with_capacity(rig.bones.len());
    for (index, bone) in rig.bones.iter().enumerate() {
        let parent = bone
            .parent
            .map(|parent| joints[parent as usize])
            .unwrap_or(entity);
        let local = generated
            .pose
            .as_ref()
            .and_then(|pose| pose.local.get(index))
            .copied()
            .unwrap_or(bone.rest_local);
        let joint = world
            .spawn((
                ChildOf(parent),
                crate::HumanOwned {
                    root: entity,
                    generation,
                },
                crate::HumanJoint {
                    root: entity,
                    generation,
                    index: index as u32,
                },
                Transform::from_matrix(local.matrix()),
            ))
            .id();
        // Bevy stops propagating at an entity without a `Visibility`, so a joint needs one
        // to pass a hidden root or parent on to the items under it.
        #[cfg(feature = "render")]
        world.entity_mut(joint).insert(Visibility::Inherited);
        joints.push(joint);
    }
    world.entity_mut(entity).insert(crate::HumanSkeleton {
        root: entity,
        generation,
        names: rig.bones.iter().map(|bone| bone.name.clone()).collect(),
        joints: joints.clone(),
        inverse_binds: std::sync::Arc::new(rig.inverse_binds.clone()),
        canonical_joints: rig.canonical_joints,
        signature: rig.signature,
    });
    if let Some(animation) = plan.animation.clone() {
        let base_local = generated
            .pose
            .as_ref()
            .map(|pose| pose.base_local.clone())
            .unwrap_or_else(|| rig.bones.iter().map(|bone| bone.rest_local).collect());
        world.entity_mut(entity).insert((
            crate::HumanAnimation::new(
                entity,
                joints.clone(),
                animation,
                plan.playback.clone().unwrap_or_default(),
                base_local,
            ),
            crate::HumanRootMotion::default(),
        ));
    }
    if let Some(pose) = generated.pose.as_ref()
        && !pose.face.mask.is_empty()
    {
        world.entity_mut(entity).insert(crate::HumanFacialPose::new(
            entity,
            joints.clone(),
            pose.face.clone(),
        ));
    }
}

/// Mark the generation as the one shown and report it. The counts come from the
/// generated geometry, so they do not depend on a renderer.
fn commit_ready(
    world: &mut World,
    entity: Entity,
    generation: u64,
    plan: Plan,
    mut warnings: Vec<String>,
) {
    let Plan {
        generated,
        outfit,
        visible_min_y,
        skin_stats,
        ..
    } = plan;
    let render_vertices = generated.body.positions.len()
        + generated
            .attachments
            .iter()
            .map(|part| part.geometry.positions.len())
            .sum::<usize>();
    let triangles = (generated.body.indices.len()
        + generated
            .attachments
            .iter()
            .map(|part| part.geometry.indices.len())
            .sum::<usize>())
        / 3;
    warnings.sort();
    warnings.dedup();
    world.entity_mut(entity).insert((
        HumanBuildState::Ready,
        HumanActive {
            generation,
            build_key: generated.build_key,
            logical_vertices: generated.logical_positions.len(),
            render_vertices,
            triangles,
            rest_bounds: generated.rest_bounds,
            visible_min_y,
            position_digest: logical_position_digest(&generated.logical_positions),
        },
        HumanDiagnostics {
            errors: Vec::new(),
            warnings,
            generation,
            in_flight: 0,
        },
        skin_stats,
        crate::HumanInspection { generated, outfit },
    ));
    world
        .resource_mut::<Messages<HumanReady>>()
        .write(HumanReady { entity, generation });
}

/// Add the images, materials, meshes and skins of the surfaces under the root. Returns
/// the warnings of the materials.
#[cfg(feature = "render")]
fn install_surfaces(
    world: &mut World,
    entity: Entity,
    generation: u64,
    plan: &Plan,
    render: &mut RenderParts,
) -> Vec<String> {
    use bevy::render::render_resource::Face;
    let joint_entities = world
        .get::<crate::HumanSkeleton>(entity)
        .map(|skeleton| skeleton.joints.clone())
        .unwrap_or_default();
    let generated = &plan.generated;
    let skinning = plan.skinning;
    let inverse_bindposes = generated.rig.as_ref().map(|rig| {
        world
            .resource_mut::<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>()
            .add(bevy::mesh::skinning::SkinnedMeshInverseBindposes::from(
                rig.inverse_binds.clone(),
            ))
    });
    let mut warnings = Vec::new();
    // Keep fitted tangents so the host can enable cloth after the body is installed.
    #[cfg(feature = "tinynedo")]
    let pose_tangents = (render.profile.eligible
        || (render.cloth_profile
            && generated
                .attachments
                .iter()
                .any(|a| a.asset.as_str() == crate::cloth::TUNIC)))
        && crate::cloth::live_renderer(world)
        && skinning == Some(Skinning::CpuFull);
    // All fallible decoding and tangent work finished in the worker. Install one complete generation.
    for (index, surface) in std::mem::take(&mut render.surfaces).into_iter().enumerate() {
        warnings.extend(
            surface
                .material
                .diagnostics
                .iter()
                .map(|message| format!("{}: {message}", surface.material.id)),
        );
        let [
            color,
            normal,
            occlusion,
            surface_map,
            coat,
            thickness,
            anisotropy,
        ] = surface
            .images
            .map(|image| image.map(|image| world.resource_mut::<Assets<Image>>().add(image)));
        let data = surface.material;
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
        if let Some(finish) = surface.hair {
            // The afro consists of intersecting cards in one draw. Depth
            // coverage keeps the silhouette independent of triangle order.
            if finish.volume {
                material.alpha_mode = AlphaMode::AlphaToCoverage;
                // Keep both faces visible without reversing the outward normal.
                material.double_sided = false;
                material.cull_mode = None;
            }
            material.reflectance = finish.reflectance;
            material.anisotropy_strength = finish.anisotropy;
            material.anisotropy_rotation = finish.rotation;
        }
        crate::surfaces::apply_maps(
            &mut material,
            &surface.kinds,
            &crate::surfaces::MapImages {
                surface: surface_map,
                coat,
                thickness,
                anisotropy,
            },
        );
        // Light that passes through a thin part comes only from where the light reaches
        // its other side.
        let transmits = material.diffuse_transmission > 0.0;
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(material);
        // Preserve the fitted MikkTSpace tangent, including the sign at each UV seam.
        let keep_tangents = skinning == Some(Skinning::CpuFull)
            && (surface.hair.is_some() || surface.kinds.contains(&human_face::MapKind::Anisotropy));
        #[cfg(feature = "tinynedo")]
        let keep_tangents = keep_tangents || (index == 0 && pose_tangents);
        let fitted = match surface.mesh.attribute(Mesh::ATTRIBUTE_TANGENT) {
            Some(bevy::mesh::VertexAttributeValues::Float32x4(rest)) if keep_tangents => {
                Some(crate::skin::FittedTangents(rest.clone()))
            }
            _ => None,
        };
        let mesh = world.resource_mut::<Assets<Mesh>>().add(surface.mesh);
        let part = if index == 0 {
            crate::HumanPart::Body
        } else {
            crate::HumanPart::Attachment(generated.attachments[index - 1].asset.clone())
        };
        // A part inherits the visibility of the root unless the root keeps it hidden.
        let visibility = if world
            .get::<crate::HumanHiddenParts>(entity)
            .is_some_and(|hidden| hidden.is_hidden(&part))
        {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        let mesh_entity = world
            .spawn((
                ChildOf(entity),
                crate::HumanOwned {
                    root: entity,
                    generation,
                },
                part,
                Transform::default(),
                Mesh3d(mesh),
                MeshMaterial3d(material),
                visibility,
            ))
            .id();
        if transmits {
            world
                .entity_mut(mesh_entity)
                .insert(bevy::light::TransmittedShadowReceiver);
        }
        if let Some(tangents) = fitted {
            world.entity_mut(mesh_entity).insert(tangents);
        }
        #[cfg(feature = "tinynedo")]
        if let Some(kind) = render.hair_profile
            && index > 0
            && generated.attachments[index - 1].asset.as_str() == kind.asset()
        {
            world.entity_mut(mesh_entity).insert(kind);
        }
        #[cfg(feature = "tinynedo")]
        if render.cloth_profile
            && index > 0
            && generated.attachments[index - 1].asset.as_str() == crate::cloth::TUNIC
        {
            world.entity_mut(mesh_entity).insert(crate::cloth::Tunic);
        }
        if let Some(rig) = generated.rig.as_ref() {
            match skinning {
                Some(Skinning::Gpu4) => {
                    world.entity_mut(mesh_entity).insert((
                        bevy::mesh::skinning::SkinnedMesh {
                            inverse_bindposes: inverse_bindposes
                                .clone()
                                .expect("gpu4 has an inverse bind asset"),
                            joints: joint_entities.clone(),
                        },
                        bevy::camera::visibility::DynamicSkinnedMeshBounds,
                    ));
                }
                Some(Skinning::CpuFull) => {
                    let weights = if index == 0 {
                        generated.body_weights.clone()
                    } else {
                        generated.attachments[index - 1].skin_weights.clone()
                    };
                    let rest = if index == 0 {
                        &generated.body
                    } else {
                        &generated.attachments[index - 1].geometry
                    };
                    let mut skin =
                        crate::HumanCpuSkin::from_rig(entity, rig, &joint_entities, weights, rest);
                    if let Some(normals) = surface.volume_normals {
                        std::sync::Arc::make_mut(&mut skin.rest_geometry).normals = normals;
                    }
                    world.entity_mut(mesh_entity).insert(skin);
                }
                None => {}
            }
        }
    }
    warnings
}

/// Hand the cloth of the recipe to the host, after the previous generation has gone. The
/// root inherits the visibility of its parent unless the host has set one.
#[cfg(feature = "render")]
fn finish_render(world: &mut World, entity: Entity, render: &RenderParts) {
    if world.get::<Visibility>(entity).is_none() {
        world.entity_mut(entity).insert(Visibility::Inherited);
    }
    #[cfg(feature = "tinynedo")]
    crate::cloth::install(world, entity, render.profile, render.physics);
    #[cfg(not(feature = "tinynedo"))]
    let _ = render;
}

/// Set the visibility of the parts of each root whose `HumanHiddenParts` changed or was
/// removed. Runs before the visibility propagation, so a change shows in the same frame.
#[cfg(feature = "render")]
pub(crate) fn apply_hidden_parts(
    changed: Query<Entity, Changed<crate::HumanHiddenParts>>,
    mut removed: RemovedComponents<crate::HumanHiddenParts>,
    hidden: Query<&crate::HumanHiddenParts>,
    mut parts: Query<(&crate::HumanOwned, &crate::HumanPart, &mut Visibility)>,
) {
    let mut roots: Vec<Entity> = changed.iter().collect();
    roots.extend(removed.read());
    if roots.is_empty() {
        return;
    }
    for (owned, part, mut visibility) in &mut parts {
        if !roots.contains(&owned.root) {
            continue;
        }
        let is_hidden = hidden
            .get(owned.root)
            .is_ok_and(|hidden| hidden.is_hidden(part));
        visibility.set_if_neq(if is_hidden {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

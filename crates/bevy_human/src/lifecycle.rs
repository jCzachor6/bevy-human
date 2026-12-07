//! Request intake and one-generation commits. Workers never borrow the world.
use crate::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanFailed, HumanReady, HumanRequest,
    assets::HumanRecipeAsset,
    registry::{BuiltBody, HumanPackageRegistry},
};
#[cfg(feature = "render")]
use bevy::asset::RenderAssetUsages;
use bevy::{
    asset::{AssetId, LoadState},
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
#[cfg(feature = "render")]
use human_core::deform::logical_position_digest;
use human_core::{ErrorCode, HumanError, HumanRecipe};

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

#[cfg(feature = "render")]
#[derive(Resource)]
pub(crate) struct DefaultBodyMaterial(Handle<StandardMaterial>);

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
        if world.get_entity(job.entity).is_err() {
            continue;
        }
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

#[cfg(feature = "render")]
pub(crate) fn ensure_default_material(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
    existing: Option<Res<DefaultBodyMaterial>>,
) {
    if existing.is_some() {
        return;
    }
    commands.insert_resource(DefaultBodyMaterial(
        materials.add(StandardMaterial::default()),
    ));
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
        return;
    }
    let pairs = job_pairs(world);
    let active_roots = pairs
        .iter()
        .filter(|(root, job_generation)| {
            world
                .get::<HumanRuntime>(*root)
                .is_some_and(|runtime| runtime.generation == *job_generation)
        })
        .map(|(root, _)| *root)
        .collect::<Vec<_>>();
    let mut unique = active_roots.clone();
    unique.sort();
    unique.dedup();
    if unique.len() >= MAX_ACTIVE_BUILDS && !unique.contains(&entity) {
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
        Ok(body) => match install_body(world, entity, generation, &body) {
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

#[cfg(feature = "render")]
fn install_body(
    world: &mut World,
    entity: Entity,
    generation: u64,
    body: &BuiltBody,
) -> human_core::HumanResult<()> {
    use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
    let material = world
        .get_resource::<DefaultBodyMaterial>()
        .map(|material| material.0.clone())
        .ok_or_else(|| {
            HumanError::new(
                ErrorCode::HumanInfrastructure,
                "",
                "default body material is not initialized",
            )
        })?;
    let generated = &body.generated;
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        generated
            .body
            .positions
            .iter()
            .map(|position| position.to_array())
            .collect::<Vec<_>>(),
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        generated
            .body
            .normals
            .iter()
            .map(|normal| normal.to_array())
            .collect::<Vec<_>>(),
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        generated
            .body
            .uvs
            .iter()
            .map(|uv| uv.to_array())
            .collect::<Vec<_>>(),
    );
    mesh.insert_indices(Indices::U32(generated.body.indices.clone()));
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let previous: Vec<Entity> = {
        let mut query = world.query::<(Entity, &crate::HumanOwned)>();
        query
            .iter(world)
            .filter_map(|(child, owned)| (owned.root == entity).then_some(child))
            .collect()
    };
    for child in previous {
        if let Some(mesh) = world.get::<Mesh3d>(child) {
            let id = mesh.id();
            world.resource_mut::<Assets<Mesh>>().remove(id);
        }
        world.despawn(child);
    }
    world.spawn((
        ChildOf(entity),
        crate::HumanOwned {
            root: entity,
            generation,
        },
        crate::HumanPart::Body,
        Mesh3d(mesh),
        MeshMaterial3d(material),
        Visibility::Visible,
    ));
    // Mesh visibility is inherited. A host root that only carries a transform
    // would leave the body out of the visibility set.
    if world.get::<Visibility>(entity).is_none() {
        world.entity_mut(entity).insert(Visibility::Visible);
    }
    let digest = logical_position_digest(&generated.logical_positions);
    world.entity_mut(entity).insert((
        HumanBuildState::Ready,
        HumanActive {
            generation,
            build_key: generated.build_key,
            logical_vertices: generated.logical_positions.len(),
            render_vertices: generated.body.positions.len(),
            triangles: generated.body.indices.len() / 3,
            rest_bounds: generated.rest_bounds,
            visible_min_y: body.visible_min_y,
            position_digest: digest,
        },
        HumanDiagnostics {
            errors: Vec::new(),
            generation,
            in_flight: 0,
        },
    ));
    world
        .resource_mut::<Messages<HumanReady>>()
        .write(HumanReady { entity, generation });
    Ok(())
}

#[cfg(not(feature = "render"))]
fn install_body(
    world: &mut World,
    entity: Entity,
    generation: u64,
    body: &BuiltBody,
) -> human_core::HumanResult<()> {
    let _ = (world, entity, generation, body);
    Err(HumanError::new(
        ErrorCode::HumanInfrastructure,
        "",
        "the render feature is required to install a generated human",
    ))
}

//! The motion of the hair on the GPU.
//!
//! [`HairRig`] prepares the rest data of one hair on one dressed body. An entity with
//! [`HairMotion`] names that data, a mesh of its own and the pose of each frame. The solver
//! writes the moved vertices into the mesh before the views draw it, and
//! [`HairMotionStatus`] tells when it shows them.
mod groom;
mod rig;
mod solver;

pub use rig::{HairBody, HairBytes, HairObstacle, HairRig};
pub use solver::HairLiveSurface;

use crate::HairFrame;
use bevy::{
    core_pipeline::schedule::camera_driver,
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        diagnostic::RecordDiagnostics,
        mesh::{RenderMesh, allocator::MeshAllocator},
        render_asset::RenderAssets,
        render_resource::{DownlevelFlags, PipelineCache},
        renderer::{RenderAdapter, RenderContext, RenderDevice, RenderGraph, RenderQueue},
    },
};
use solver::{Gpu, Input, Solver};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Moves the hair of one actor. Remove it to release the buffers of the actor.
#[derive(Component, Clone)]
#[require(HairMotionStatus)]
pub struct HairMotion {
    /// The rest data. Actors with the same hair on the same dressed body share it.
    pub rig: Arc<HairRig>,
    /// The mesh that the solver writes: [`HairRig::mesh`], or another mesh with the same
    /// vertices and attributes. This entity is its only writer. Draw it once the status is
    /// [`HairMotionStatus::Simulated`].
    pub mesh: Handle<Mesh>,
    /// The entity that names the actor in [`HairLiveSurfaces`].
    pub actor: Entity,
    pub frame: HairFrame,
}

/// What the solver did for a [`HairMotion`] in its last frame.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum HairMotionStatus {
    /// The solver or the mesh is not ready.
    #[default]
    Pending,
    /// The mesh holds the moving hair. The counts are those of this actor.
    Simulated { steps: u64, starts: u64 },
    /// The solver stopped, for this reason. The mesh does not follow the actor.
    Failed(String),
}

/// The surfaces that other solvers move in this frame, by [`HairMotion::actor`]. It is a
/// resource of the render world. A solver adds its surfaces before [`HairMotionSystems`].
/// They hold for one frame.
#[derive(Resource, Default)]
pub struct HairLiveSurfaces(pub HashMap<Entity, Vec<HairLiveSurface>>);

/// The solver, in the schedule `RenderGraph` of the render world.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HairMotionSystems;

type Report = (Arc<HairRig>, HairMotionStatus);

#[derive(Resource, Default, Clone)]
struct Reports(Arc<Mutex<HashMap<Entity, Report>>>);

#[derive(Resource, Default)]
struct Inputs(Vec<Input>);

/// True where the installed renderer can move hair.
#[derive(Resource)]
struct Installed(bool);

pub(crate) fn install(app: &mut App) {
    let reports = Reports::default();
    app.insert_resource(reports.clone())
        .add_systems(PreUpdate, report);
    let renders = app.get_sub_app(RenderApp).is_some();
    app.insert_resource(Installed(renders));
    if !renders {
        return;
    }
    bevy::asset::embedded_asset!(app, "solver.wesl");
    let assets = app.world().resource::<AssetServer>();
    let shader = bevy::asset::load_embedded_asset!(assets, "solver.wesl");
    app.sub_app_mut(RenderApp)
        .insert_resource(reports)
        .insert_resource(Solver::new(shader))
        .init_resource::<Inputs>()
        .init_resource::<HairLiveSurfaces>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(
            RenderGraph,
            solve.in_set(HairMotionSystems).before(camera_driver),
        );
}

/// Take the reports of the solver.
fn report(
    reports: Res<Reports>,
    installed: Res<Installed>,
    mut actors: Query<(Entity, &HairMotion, &mut HairMotionStatus)>,
) {
    let mut reports = reports.0.lock().unwrap();
    reports.retain(|entity, _| actors.contains(*entity));
    for (entity, motion, mut status) in &mut actors {
        let next = match reports.get(&entity) {
            _ if !installed.0 => HairMotionStatus::Failed("the app has no renderer".into()),
            // Another rig needs its own report.
            Some((rig, next)) if Arc::ptr_eq(rig, &motion.rig) => next.clone(),
            _ => HairMotionStatus::Pending,
        };
        status.set_if_neq(next);
    }
}

fn extract(
    mut inputs: ResMut<Inputs>,
    mut live: ResMut<HairLiveSurfaces>,
    actors: Extract<Query<(Entity, &HairMotion)>>,
) {
    live.0.clear();
    inputs.0.clear();
    inputs.0.extend(actors.iter().map(|(entity, motion)| Input {
        entity,
        actor: motion.actor,
        rig: motion.rig.clone(),
        mesh: motion.mesh.id(),
        frame: motion.frame.clone(),
    }));
}

#[allow(clippy::too_many_arguments)]
fn solve(
    mut context: RenderContext,
    mut solver: ResMut<Solver>,
    inputs: Res<Inputs>,
    live: Res<HairLiveSurfaces>,
    reports: Res<Reports>,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
) {
    solver.retain(&inputs.0);
    if inputs.0.is_empty() {
        return;
    }
    let computes = adapter
        .get_downlevel_capabilities()
        .flags
        .contains(DownlevelFlags::COMPUTE_SHADERS);
    let gpu = Gpu {
        device: &device,
        queue: &queue,
        cache: &cache,
        meshes: &meshes,
        allocator: &allocator,
    };
    // With `RenderDiagnosticsPlugin` a host sees the time of the solvers as `hair_motion`.
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = context.command_encoder();
    let span = diagnostics.time_span(encoder, "hair_motion");
    let mut reports = reports.0.lock().unwrap();
    for input in &inputs.0 {
        // An actor that failed stays with its reason until it gets another rig.
        if let Some((rig, HairMotionStatus::Failed(_))) = reports.get(&input.entity)
            && Arc::ptr_eq(rig, &input.rig)
        {
            solver.release(input.entity);
            continue;
        }
        let surfaces = live.0.get(&input.actor).map_or(&[][..], Vec::as_slice);
        let status = if computes {
            solver.advance(&gpu, encoder, input, surfaces)
        } else {
            Err("the device has no compute shaders".into())
        };
        let status = status.unwrap_or_else(HairMotionStatus::Failed);
        reports.insert(input.entity, (input.rig.clone(), status));
    }
    span.end(encoder);
}

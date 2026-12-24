//! The surfaces of the simple form stay until the complete ones can be drawn.
//!
//! The first draw of a surface can wait for its shaders, which Bevy compiles beside the frames on most
//! systems. A human would have holes meanwhile. So the old surfaces stay some frames longer, below
//! the new ones, and follow the same skeleton. On macOS and in a browser the first frame waits for its
//! shaders, so both change in the same frame.
use super::retire;
use crate::HumanPart;
use bevy::{
    prelude::*,
    render::{Render, RenderApp, RenderSystems, render_resource::PipelineCache},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Whether a surface goes in the frame in which another one replaces it: where Bevy compiles the
/// shaders of a frame before it draws it.
#[derive(Resource)]
pub(crate) struct AtOnce(pub bool);

impl Default for AtOnce {
    fn default() -> Self {
        Self(cfg!(any(target_os = "macos", target_arch = "wasm32")))
    }
}

/// The frames that a surface stays at least: the new one goes to the renderer, and is drawn.
const LEAST: u32 = 3;
/// The frames after which it goes even if a shader is on its way: another part of the app can
/// compile without a pause.
const MOST: u32 = 600;

/// A surface that a new one replaced, with the frames since then.
#[derive(Component)]
pub(crate) struct Leaving(u32);

/// Whether a shader was on its way in the last frame of the renderer.
#[derive(Resource, Clone, Default)]
struct Compiling(Arc<AtomicBool>);

pub(crate) fn plugin(app: &mut App) {
    let compiling = Compiling::default();
    app.insert_resource(compiling.clone())
        .init_resource::<AtOnce>()
        .add_systems(Update, leave.after(crate::HumanSet::Commit));
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        let watch = |cache: Res<PipelineCache>, compiling: Res<Compiling>| {
            let waits = cache.waiting_pipelines().next().is_some();
            compiling.0.store(waits, Ordering::Relaxed);
        };
        render
            .insert_resource(compiling)
            .add_systems(Render, watch.in_set(RenderSystems::Cleanup));
    }
}

/// Let a replaced surface go soon. The host and the plugin find only the new one by its part.
pub(crate) fn begin(world: &mut World, surface: Entity) {
    if world.resource::<AtOnce>().0 {
        retire(world, surface);
        world.despawn(surface);
        return;
    }
    let mut surface = world.entity_mut(surface);
    surface.remove::<HumanPart>().insert(Leaving(0));
}

fn leave(world: &mut World, surfaces: &mut QueryState<(Entity, &mut Leaving)>) {
    if surfaces.query(world).is_empty() {
        return;
    }
    let waits = world.resource::<Compiling>().0.load(Ordering::Relaxed);
    let mut gone = Vec::new();
    for (surface, mut leaving) in surfaces.iter_mut(world) {
        leaving.0 += 1;
        if leaving.0 > MOST || leaving.0 > LEAST && !waits {
            gone.push(surface);
        }
    }
    for surface in gone {
        retire(world, surface);
        world.despawn(surface);
    }
}

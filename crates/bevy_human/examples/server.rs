//! Run a second of game time and load the saved actor in a new world.
//! cargo run -p bevy_human --no-default-features --example server -- assets/packs
mod common;

use bevy::{asset::AssetPlugin, prelude::*};
use bevy_human::prelude::*;
use std::time::{Duration, Instant};

fn server(registry: HumanPackageRegistry) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(registry);
    app
}

// Pump the asynchronous build without advancing the manual game clock.
fn wait_for_actor(app: &mut App, actor: Entity) -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(120) {
        app.update();
        let root = app.world().entity(actor);
        if let Some(HumanBuildState::Failed(error)) = root.get() {
            return Err(error.clone().into());
        }
        if let Some(HumanRestoreFailed(error)) = root.get() {
            return Err(error.clone().into());
        }
        if let Some(clips) = root.get::<HumanMotionClips>() {
            if !clips.is_ready(LocomotionRole::Walk) {
                return Err(format!("Cannot walk. {:?}", clips.problems()).into());
            }
            if !root.contains::<HumanRestoring>() {
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err("Timed out while preparing the actor.".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (recipe, registry) = common::walker()?;
    let mut app = server(registry.clone());
    let actor = app
        .world_mut()
        .spawn((
            HumanGameId("player-1".into()),
            HumanRequest::from_recipe(recipe),
            HumanCharacter::player(),
            HumanMotionSet::people(),
            HumanClock::manual(),
        ))
        .id();
    wait_for_actor(&mut app, actor)?;

    let dt = 1.0 / 60.0;
    let velocity = Vec3::Z * 1.4;
    for _ in 0..60 {
        let mut root = app.world_mut().entity_mut(actor);
        root.get_mut::<HumanMotion>().unwrap().velocity = velocity;
        root.get_mut::<Transform>().unwrap().translation += velocity * dt;
        root.get_mut::<HumanClock>().unwrap().advance(dt);
        app.update();
    }

    let save = HumanSnapshot::capture(app.world_mut(), actor)?;
    let mut next = server(registry);
    let restored = save.restore(next.world_mut())?;
    wait_for_actor(&mut next, restored)?;
    let root = next.world().entity(restored);
    let tick = root.get::<HumanClock>().unwrap().tick();
    let z = root.get::<Transform>().unwrap().translation.z;
    println!("Restored player-1 at tick {tick}, z = {z:.2} m.");
    Ok(())
}

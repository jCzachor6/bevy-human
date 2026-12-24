# A server, saves and rollback

Contents: [a server without a renderer](#a-server-without-a-renderer), [save and restore](#save-and-restore),
[rollback](#rollback), [what stays local](#what-stays-local).

## A server without a renderer

With `default-features = false` the plugin makes joints, clips, sizes and events, and no surfaces. It needs no window, GPU or C++ compiler.

```toml
[dependencies]
bevy = { version = "0.20.1", default-features = false, features = ["std", "async_executor", "multi_threaded", "bevy_asset"] }
bevy_human = { version = "=1.0.0", default-features = false }
serde_json = "1"
```

If client and server are one package, let a feature of the game turn the client on:
`client = ["bevy/default", "bevy_human/render", "bevy_human/ips"]`. Build the server in a Cargo run of its own: a combined build turns the features of the
client on for both.

```rust,server
use bevy::{asset::AssetPlugin, prelude::*};
use bevy_human::prelude::*;
use std::time::{Duration, Instant};

fn world() -> std::result::Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin, AssetPlugin::default(), HumanPlugin, HumanGamePlugin))
        .insert_resource(HumanPackageRegistry::from_package_root("assets/packs")?);
    Ok(app)
}

/// The build and the clips come from tasks. Run the app until they are there; the manual clock stands.
fn wait_for(app: &mut App, actor: Entity) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(60) {
        app.update();
        let root = app.world().entity(actor);
        if let Some(HumanBuildState::Failed(error)) = root.get() {
            return Err(error.clone().into());
        }
        if let Some(HumanRestoreFailed(error)) = root.get() {
            return Err(error.clone().into());
        }
        let clips = root.get::<HumanMotionClips>();
        if clips.is_some_and(|clips| clips.is_ready(LocomotionRole::Walk)) && !root.contains::<HumanRestoring>() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err("the actor is not ready".into())
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string("assets/humans/guard.human.json")?)?.into_recipe();
    let mut app = world()?;
    let guard = app
        .world_mut()
        .spawn((
            HumanGameId("guard-7".into()),
            HumanRequest::from_recipe(recipe),
            HumanCharacter::npc(),
            HumanMotionSet::people(),
            HumanClock::manual(), // the server decides when time passes
        ))
        .id();
    wait_for(&mut app, guard)?;

    let step = 1.0 / 30.0;
    for _ in 0..30 {
        let mut root = app.world_mut().entity_mut(guard);
        let velocity = Vec3::Z * 1.4;
        root.get_mut::<HumanMotion>().ok_or("no motion")?.velocity = velocity;
        root.get_mut::<Transform>().ok_or("no transform")?.translation += velocity * step;
        root.get_mut::<HumanClock>().ok_or("no clock")?.advance(step);
        app.update(); // one call is one tick
    }

    let save = HumanSnapshot::capture(app.world_mut(), guard)?;
    let bytes = serde_json::to_vec(&save)?;

    let mut other = world()?;
    let restored: HumanSnapshot = serde_json::from_slice(&bytes)?;
    let guard = restored.restore(other.world_mut())?;
    wait_for(&mut other, guard)?;
    let root = other.world().entity(guard);
    let tick = root.get::<HumanClock>().ok_or("no clock")?.tick();
    let place = root.get::<Transform>().ok_or("no transform")?.translation;
    println!("restored at tick {tick}, z = {:.2} m", place.z);
    Ok(())
}
```

**Check:** it prints `restored at tick 30, z = 1.40 m`.

- A server keeps the `hair` and `beard` of a recipe in its snapshots and builds none.
- Hits come from markers in `HumanAnimationEvent`, the same on server and client: both run the same clips on the same clock.
- `HumanDimensions` has the same values with and without a renderer.

## Save and restore

- Give each actor, and each item that is saved with it, a `HumanGameId` that is unique in the world and never changes. Leave local things,
  such as a camera on a socket, without one.
- `HumanSnapshot::capture(world, actor)` needs a ready actor with a `HumanCharacter`. Capture between two ticks.
- It holds the recipe, the digests of the packages, the transform, the grips of the items, motion, actions, clock and playheads.
- `restore(world)` finds actor and items by their ID and makes those that are missing. The game gives an item its look and its logic.
- The world that restores needs the same package revisions. Otherwise it fails with the difference.
- `restore` keeps the skinning and the physics of an actor that is there. `restore_with(world, skinning, physics)` sets them.

## Rollback

1. Restore the snapshot of the tick on the same world. The IDs find the same entities.
2. Wait until `HumanRestoring` is gone, and look at `HumanRestoreFailed`. The clock stands meanwhile.
3. Advance the clock once for each tick up to now, with the corrected input.
4. Throw away the events of the ticks that no longer count: they are in the queue of the game, not in the plugin.

## What stays local

Cameras, detail levels, hidden parts other than hair and beard, asset handles, and the state of moving hair and cloth. They start again from
the restored pose.

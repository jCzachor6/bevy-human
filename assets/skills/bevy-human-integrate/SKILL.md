---
name: bevy-human-integrate
description: Put generated people into a Bevy 0.20 app or game with the plugin bevy-human (crate bevy_human 1.0) - dependency and features, asset packages, HumanPlugin and HumanGamePlugin, a dressed and animated human from a JSON recipe, build states and loading screens, walking, running and attacking, items in the hands, colliders, changing or dyeing clothes in play, moving hair and cloth, first person, crowds and detail levels, memory limits, disk cache, prebuilt characters, a headless server with saves. Use it when someone wants to add a human, character, person, NPC or player to a Bevy game, names bevy-human, HumanRequest, HumanPackageRegistry or a HUMAN_ error, or asks why such a character does not appear, stays plain, stands still, slides over the ground or loads slowly. To design the person itself, use bevy-human-bodies-and-faces, bevy-human-hair or bevy-human-clothes.
---

# Put humans into a Bevy app

`bevy_human` makes people while the game runs. A person is a JSON file, the **recipe**: body, face, skin,
hair, clothes, rig and first clip. **Packages** hold the base mesh, the garments and the clips. One entity of
the game, the **root**, carries a `HumanRequest`. The plugin builds the human on a task and puts its surfaces
and joints under the root.

The game owns the root: its place, collision, input and AI. The plugin owns the joints and the surfaces.
Never move a joint to move a person, and never keep the entity of a joint: a change of clothes can replace it.

| Needs | Value |
| --- | --- |
| Rust | 1.97.1 or later |
| Bevy | 0.20.1 or later in the 0.20 series |
| `ips`, on by default | A C++20 compiler. No `wasm32` and no mobile targets |
| Packages | `bevy-human-packs-1.0.0.zip`, the archive of the same release as the crate |

[`examples/first-human`](examples/first-human) is the result of steps 1 to 6 as a small project. To start an
app from nothing, copy it, add the packages of step 2 and run it. For an app that exists, take the steps.

## Workflow

### 1. Add the crate

```toml
[dependencies]
bevy = "0.20.1"
bevy_human = "=1.0.0"

# People are generated on the CPU. Without this a debug build takes many times as long for each one.
[profile.dev.package."*"]
opt-level = 3
```

Pin the exact version: the packages belong to it. Add features only for what the game shows:

| Feature | When |
| --- | --- |
| `render`, `ips` (default) | Every client. `ips` paints the skin, the face parts, the hair and the makeup |
| `hair-motion` | Hair that swings. The recipe asks for it with `hair.motion` |
| `cloth-motion` | Skirts, coats and cloaks that swing. The recipe asks with `physics.cloth.enabled` |
| `material-maps` | Portraits: the clear coat of the eyes and the sheen of brows and lashes. It adds texture slots to every `StandardMaterial` of the app |
| `animation` | Only if the game itself needs `bevy_animation`. The clips of the humans do not |
| none, `default-features = false` | A server: joints, clips and events without surfaces. See [server.md](references/server.md) |

**Check:** `cargo check` passes. An error inside `infinite_props` means that no C++20 compiler was found.

### 2. Get the packages

Download the archive and its digest from the [release](https://github.com/jCzachor6/bevy-human/releases)
and extract it into the `assets` folder of the game:

```sh
shasum -a 256 -c bevy-human-packs-1.0.0.zip.sha256
unzip bevy-human-packs-1.0.0.zip -d assets
```

In a checkout of the repository the packages are in `assets/packs` already. Each revision has a folder:
`assets/packs/<package>/<revision>/manifest.human.pack.json`. The recipes of these skills pin four of them:

| Package | Revision | Holds |
| --- | --- | --- |
| `human.core` | `hm08-v1` | The body, its controls, the facial units and three expressions |
| `human.wardrobe` | `sewn-hm08-v4` | 63 garments |
| `human.motion` | `people-v1` | People who stand, listen and talk, and a dance for two |
| `ual.core` | `desktop-ual1-v3` | The rig and 120 clips, each in place and with root motion |

**Check:** `assets/packs/human.core/hm08-v1/manifest.human.pack.json` exists. A folder too deep
(`assets/bevy-human-packs-1.0.0/packs`) is the usual mistake.

### 3. Take a recipe

Copy [guard.human.json](examples/first-human/assets/humans/guard.human.json) to `assets/humans/`. The name
has to end in `.human.json`. For a game character keep this rig: `gpu4` moves the vertices on the GPU,
while the default `cpu_full` keeps all weights and is for a few people in a close view.

```json
"rig": { "asset": "ual.core/rigs/ual1", "skinning": "gpu4" }
```

**Check** each recipe before the game loads it, with the tool of the same version
(`cargo install human_tool --version 1.0.0 --locked`, or `cargo run --release -p human_tool --` in a checkout):

```sh
human_tool validate assets/humans/guard.human.json --package-root assets/packs
```

### 4. Add the plugins and spawn a human

The order matters: the Bevy plugins, then `HumanPlugin`, then `HumanGamePlugin`.

```rust
use bevy::asset::io::file::FileAssetReader;

fn main() -> Result<AppExit, Box<dyn std::error::Error>> {
    // Opens and checks every package in the folder. It blocks, so do it before the window opens.
    let packages = FileAssetReader::get_base_path().join("assets/packs");
    let registry = HumanPackageRegistry::from_package_root(packages)?;
    Ok(App::new()
        .add_plugins((DefaultPlugins, HumanPlugin, HumanGamePlugin))
        .insert_resource(registry)
        .add_systems(Startup, spawn_guard)
        .run())
}

fn spawn_guard(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn((
        HumanRequest::from_asset(assets.load("humans/guard.human.json")),
        HumanCharacter::npc(),
        HumanMotionSet::people(),
        Transform::from_xyz(2.0, 0.0, 0.0),
    ));
}
```

- The feet stand on the origin of the root. Units are meters, `+Y` is up, and the human faces `+Z`.
- `HumanRequest::from_recipe(recipe)` takes a recipe that the game makes or edits:
  `HumanRecipe::from_json(text)?.into_recipe()`.
- The base path is that of the asset server: the package folder under `cargo run`, else the folder of the executable.
  A bare `"assets/packs"` counts from the working directory, which a player's shortcut changes.
- `HumanCharacter` opts the root in to the game layer: locomotion, actions and detail levels. Without it a
  human plays the clip of its recipe and stays at full detail.
- Light it from all sides too: skin and hair look like plastic under one bare lamp. Put an environment map on the
  camera, if only `EnvironmentMapLight::hemispherical_gradient(&mut images, sky, walls, floor)`, and turn on the
  shadow maps of the main lamp. Give lamps a `radius`: a point gives hard shadows on a face.

**Check:** the human stands in the picture and the log has no `HUMAN_` error.

### 5. Wait for the right state

A human does not hold up the game. On an Apple M5 it appears in a simple form after half a second and has its details after three:

| Tells | Means | Wait for it to |
| --- | --- | --- |
| `HumanBuildState::Ready`, message `HumanReady` | Usable: joints, clip, sockets, clothes. Skin and clothes are plain, a cap stands for the hair | start its behaviour |
| `HumanStage::Complete`, message `HumanComplete` | All details are there. Hair and cloth start to move | end a loading screen, take a picture, edit an image or a material |
| `HumanBuildState::Failed(error)`, message `HumanFailed` | The error names a code and a place in the recipe | show the error |

```rust
fn end_loading(
    humans: Query<&HumanStage, With<HumanRequest>>,
    waiting: Query<(), (With<HumanRequest>, Without<HumanStage>)>,
    mut failed: MessageReader<HumanFailed>,
    mut done: Local<bool>,
) {
    for event in failed.read() {
        error!("{}: {}", event.entity, event.error);
    }
    if !*done && waiting.is_empty() && humans.iter().all(|stage| *stage == HumanStage::Complete) {
        *done = true;
        info!("all humans are complete");
    }
}
```

`app.insert_resource(HumanProgressive(false))` shows only complete humans. A request that failed is not
tried again by itself: insert it again. With `previous_generation_active` the last good look stays.

**Check:** the game reads `HumanFailed`. Without a reader a failure is silent on the screen.

### 6. Let it move

The game moves the root and reports the same velocity. The plugin picks and blends the clips: stand, walk,
run, sprint, strafe, back, jump, fall and land.

```rust
#[derive(Component)]
struct Walks(Vec3);

fn walk(time: Res<Time>, mut people: Query<(&Walks, &mut Transform, &mut HumanMotion), With<HumanActive>>) {
    for (Walks(velocity), mut root, mut motion) in &mut people {
        motion.velocity = *velocity; // meters per second in world space
        motion.grounded = true;
        root.translation += *velocity * time.delta_secs();
        if velocity.length_squared() > 0.01 {
            root.rotation = Quat::from_rotation_y(velocity.x.atan2(velocity.z));
        }
    }
}
```

The clips walk at about 1.4 m/s, run at 3.6 m/s and sprint at 5.6 m/s. Actions, hits, footsteps, items, gaze and dances are
in [motion.md](references/motion.md).

**Check:** the feet do not slide. If they do, the velocity in `HumanMotion` is not that of the root.

### 7. Hold things, collide, see

```rust
fn equip(mut commands: Commands, actors: Query<Entity, Added<HumanActive>>) {
    for actor in &actors {
        // The item is an entity of the game. It keeps its hand through every change of clothes.
        commands.spawn((Name::new("sword"), HumanSocket::right_hand(actor, Transform::from_xyz(0.0, 0.08, 0.0))));
    }
}

fn collider(actors: Query<(Entity, &HumanDimensions), Added<HumanDimensions>>) {
    for (actor, size) in &actors {
        if let Some(capsule) = size.capsule {
            info!("{actor}: capsule {} x {}, eyes at {}", capsule.radius, capsule.height, size.eye_height);
        }
    }
}
```

### 8. Change it while the game runs

Insert a new `HumanRequest` on the same root: another garment, a dye, another body. The old look stays until
the new one is ready, and place, clock, actions and items go on. See [change.md](references/change.md) for clothes,
hiding hair below a helmet, first person, wind, and edits of one material or image.

### 9. Keep it fast

- Give each person who is no hero `HumanCharacter::npc()`. Detail levels then follow the size on the screen.
- Reuse recipes: a crowd costs by its different looks, not by its size. People with the same recipe share their build, meshes and images; those with
  the same garments share the images of the clothes, whatever their dyes are.
- `app.insert_resource(HumanDiskCache::new("cache/humans", 2 << 30))` before the first request: the next
  start reads the painted images in place of painting them.
- `HUMAN_RESOURCE_LIMIT` with several heroes: raise `HumanResourceLimits`.

[budget.md](references/budget.md) has the levels, the limits, crowds, prebuilt characters and how to measure.

### 10. Ship it

- Ship each package that a recipe pins, with its `notices` folder, and `LICENSE-ASSETS.md`. The data is CC0 1.0.
- The crate is MIT. The runtime behind `ips` (`infinite_props`) is MPL-2.0: name it in the credits.
- `registry.notices(&recipe)?` gives the notice texts for a credits screen.
- Build in release mode, and test the first start without the folder of the disk cache.

## Mistakes

| Symptom or code | Cause and cure |
| --- | --- |
| Panic `HUMAN_INFRASTRUCTURE: install Bevy AssetPlugin before HumanPlugin`, or `add HumanPlugin before HumanGamePlugin` | The order of the plugins, see step 4 |
| `HUMAN_INFRASTRUCTURE ... install HumanPackageRegistry before requesting a human` | No registry when the request came. One that comes later starts the build |
| `No such file or directory` or `no package manifests under ...` from `from_package_root` | The path counts from another folder, or the archive lies too deep: see step 2 |
| `HUMAN_SYNTAX: recipe failed to load: Path not found` | The path of the recipe counts from the asset folder of Bevy, without `assets/` |
| `HUMAN_PACKAGE_REVISION /packages/N` | The recipe pins a revision that the registry does not have, or leaves out a package that another one needs: `human.motion` needs `ual.core`, and that needs `human.core` |
| `HUMAN_MISSING_ASSET /attachments/N/asset` | The name of a garment is wrong, or the wardrobe is not pinned |
| `HUMAN_RIG_REQUIRED` | `hair.motion`, `physics.cloth` or a pose without `rig` |
| Any other code with a pointer, such as `HUMAN_RANGE /hair/length` | That place of the recipe. The text names the range or the names that are allowed |
| `HUMAN_RESOURCE_LIMIT` | The images or meshes do not fit in `HumanResourceLimits`. The old look stays |
| "the build has no painter" | `default-features = false` on a client. Enable `ips` |
| Nothing happens, no error | The root was not spawned, or nobody reads `HumanFailed`. Look at `HumanBuildState` and `HumanDiagnostics` on the root |
| Plain skin and a cap in a screenshot | It was taken at `HumanReady`. Wait for `HumanComplete` |
| The human stands still while the root moves | `HumanGamePlugin`, `HumanCharacter`, `HumanMotionSet::people()` or the velocity is missing, or a manual clock does not advance. `HumanMotionClips::problems()` names clips that failed |
| Hair or cloth does not move | The feature, the switch in the recipe, or a detail level below L0. `HumanHairMotionStatus` and `HumanClothMotionStatus` on the root give the reason |
| The first human takes very long | A debug build without `opt-level = 3` for dependencies |
| An item falls off after new clothes | It was a child of a joint. Use `HumanSocket` |

## References

- [motion.md](references/motion.md): clock, actions and hits, footsteps, root motion, your own clips and IK, gaze,
  faces, two people in one clip, teleports.
- [change.md](references/change.md): clothes, dyes and bodies in play, hidden parts, moving hair and cloth, materials.
- [budget.md](references/budget.md): detail levels, crowds, limits, caches, prebuilt characters, measuring.
- [server.md](references/server.md): a server without a renderer, saves, late join and rollback.
- The [integration guide](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md) of the project has
  every component in full.

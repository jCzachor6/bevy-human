# Integration into a Bevy game

This page shows how to add generated humans to a game that uses Bevy 0.20.

## 1. Dependency

For a windowed game with the published crate, select the same release as your package archive.
Use the [standalone example setup](#run-outside-the-repository) to work from source.

```toml
[dependencies]
bevy = "0.20.1"
bevy_human = "=1.0.0"
```

`bevy_human` uses the `bevy` and `glam` versions of your game: Bevy `0.20.1` or later in the `0.20` series, glam `0.33`.
It needs Rust 1.97.1 or later and builds on stable and nightly toolchains. The code has no `unsafe`.

| Feature | Default | Function |
| --- | --- | --- |
| `render` | yes | Meshes, materials, textures, and skins, and the hair plugin `bevy_human_hair::HairPlugin`. A server can disable it and keep the joints. |
| `ips` | yes | Paints the face parts and the skin with the Infinite Props runtime. The runtime is C++ with the MPL-2.0 license, and Cargo compiles it with the C++ compiler of your system. A client without this feature supplies a painter. A server with rendering disabled needs no painter. See [face parts](face.md#build-conditions). |
| `animation` | no | Enables `bevy/bevy_animation`. Clip playback of the plugin does not need it. |
| `hair-motion` | no | Moves the scalp hair on the GPU. Includes `render`. |
| `cloth-motion` | no | Moves skirts, coats, cloaks and straps on the GPU. Includes `render`. |
| `material-maps` | no | Shows the clear coat of the eyes and the direction of the brow and lash highlights from the painted material maps. The skin, the teeth and the tongue have a [material of their own](skin.md#light) that shows all their maps without it. It enables the Bevy features `pbr_specular_textures`, `pbr_multi_layer_material_textures`, `pbr_transmission_textures`, and `pbr_anisotropy_texture`. These add textures to each `StandardMaterial` of the app, and an older GPU can go over its limit of textures. Without this feature the plugin shows only the roughness and the ambient occlusion of the maps. Includes `render`. |
| `example-window` | no | Adds `render`, logging, a window and keyboard input to the client examples. |
| `example-gltf` | no | Adds `render`, glTF and scene support for the export loader. |
| `debug` | no | Enables `bevy/bevy_gizmos`. |

The plugin adds the Bevy features that it needs. Your game selects the window and renderer features.

### Run outside the repository

The three [game examples](../crates/bevy_human/examples) use only Bevy and `bevy_human`.
Each one includes [walker.human.json](../crates/bevy_human/examples/common/walker.human.json)
at compile time. This recipe selects `gpu4`, the UAL1 rig, a walking clip and a complete outfit.
You do not need a recipe from the preview or an asset server path for the JSON.

Start in the root of the source tree. These commands create an independent Cargo project in a
temporary folder. They select this checkout of the plugin and copy the matching asset packages.

```sh
plugin="$PWD/crates/bevy_human"
src="$plugin/examples"
game="$(mktemp -d)"
mkdir -p "$game/examples" "$game/assets"
cp "$src/game.toml" "$game/Cargo.toml"
cp "$src/starter.rs" "$src/crowd.rs" "$src/server.rs" "$game/examples/"
cp -R "$src/common" "$game/examples/"
cp -R assets/packs assets/LICENSE-ASSETS.md "$game/assets/"
printf '\n[patch.crates-io]\nbevy_human = { path = "%s" }\n' "$plugin" >> "$game/Cargo.toml"
cd "$game"
```

For a release build, use the `examples` directory of the unpacked `bevy_human` crate.
Copy the same [game.toml](../crates/bevy_human/examples/game.toml) to `Cargo.toml`, the three
Rust files to `examples/` and the complete `common` folder to `examples/common/`.
Omit the local patch and the package copy. Download the matching ZIP and digest from
[Releases](https://github.com/jCzachor6/bevy-human/releases) into the new game folder.
For version 1.0.0, use the following commands.

```sh
shasum -a 256 -c bevy-human-packs-1.0.0.zip.sha256
mkdir -p assets
unzip bevy-human-packs-1.0.0.zip -d assets
```

Use the same commands for the examples in either game folder. You can replace `assets/packs`
with an absolute path. Close each window before you start the next command.

```sh
cargo run --features client --example starter -- assets/packs
cargo run --features client --example crowd -- assets/packs
cargo run --no-default-features --example server -- assets/packs
```

| Example | Dependencies and features | Expected result |
| --- | --- | --- |
| [starter](../crates/bevy_human/examples/starter.rs) | `client` enables `bevy_human/example-window` and `bevy_human/ips`. | A dressed player walks with a baton. Hold Shift to run or Space to stand. Press C to dye the jerkin. |
| [crowd](../crates/bevy_human/examples/crowd.rs) | The same `client` feature. | Seventeen actors share one appearance. Press Down to move back and Up to move closer. Read the active L0 to L3 counts in the window title. |
| [server](../crates/bevy_human/examples/server.rs) | Both dependencies have defaults off. Bevy uses `std`, `async_executor`, `multi_threaded` and `bevy_asset`. | A second world restores the player at tick 60 and Z = 1.40 m. The program exits. |

In the plugin workspace, use `-p bevy_human --features example-window` for the clients.
The plugin defaults already include `ips`. The external manifest defines `client` only in the game.
Build the server in a separate Cargo invocation. A combined build can enable client features
on a shared dependency. The server uses `MinimalPlugins`, `TransformPlugin` and `AssetPlugin`.
It needs no window, render device, C++ painter or Bevy animation graph.

### Move and equip the player

1. Install `HumanPlugin` after the Bevy plugins. Install `HumanGamePlugin` next.
   Insert the registry from [the recipe loader](../crates/bevy_human/examples/common/mod.rs).
2. Put the request, `HumanCharacter::player()` and `HumanMotionSet::people()` on the same root.
   In `Update`, turn the root, set `HumanMotion.velocity` in metres per second and apply
   `velocity * time.delta_secs()` to its translation. Set `grounded` from your controller.
   The starter stays on the ground. It uses in-place clips. For an extracted clip, apply the
   [motion step](#move-a-character-with-extract) once instead of moving the root twice.
3. Spawn the baton with `HumanSocket::right_hand(player, grip)`. The grip is a transform
   in hand space. Keep the item on its own entity. See [joint roles](#joint-roles).
4. On C, the starter changes the dye of the jerkin in the inline `HumanRequest`. Change it only on
   the key press. For an asset request, edit a copy and [submit it on the same root](#change-clothes-during-play).
   The game keeps the clock and the socket. Read `HumanReady` or `HumanFailed` for the result.
5. The starter fixes L0. The crowd uses `HumanLod::Automatic`. Move the camera and let the
   plugin select by projected height. Read `HumanLodState.active` after `HumanSet::Commit`.
   [Exclude a secondary camera](#whole-character-detail) with `HumanLodView::Exclude`.

For a server step, set the intent, move the root, call `HumanClock::advance(dt)` on a manual
clock and call `app.update()` once. The server waits for the walk clip before the first step.
It [saves and restores](#save-late-join-and-rollback) the actor by game ID.

### Recover from a failed setup or change

| Symptom | Action |
| --- | --- |
| A package or revision is missing | Pass the folder that contains `human.core`, `human.wardrobe`, `human.motion` and `ual.core`. Check the four pins in the walking recipe against the manifest paths below. Restore the matching ZIP if a checksum fails. Recreate the registry and submit the request again. |
| The actor has no attached item or no walk | Wait for `HumanReady`. Check `HumanSocket::missing()` and `HumanJointRoles::missing()`. Hide an unbound item or choose a supported role. For `HumanMotionClips::problems()`, check the clip IDs, rig and animation package. The supplied motion set needs UAL1. |
| Hair or a garment does not move | Enable `hair-motion` or `cloth-motion`, and set `hair.motion` or `physics.cloth.enabled` in the recipe. Read `HumanHairMotionStatus` or `HumanClothMotionStatus` on the root: it gives the reason. Both move at L0 only. |
| The request reports an incompatible model, rig or garment | Read `HumanFailed.error`. Match the garment and rig to the body topology. [Convert older recipes](exports.md#recipe-conversion-between-releases) with their source release. If `previous_generation_active` is true, keep that actor and correct the request on its root. |
| A runtime bake or snapshot is stale | Check `HumanBuildSource` and `HumanDiagnostics.warnings` for a bake fallback. Rebuild the bake with the selected packages. For a failed restore, supply the saved package revisions and digests before you retry. |
| The client reports a missing painter | Enable `ips` and install a C++ compiler, or register a [custom painter](face.md#build-conditions) before the first build. |

## 2. Asset packages

The plugin reads native packages from a disk folder or a byte source that the game supplies.
The repository holds the packages in `assets/packs` (see the [README](../README.md#in-your-game)).
Use the release archive `bevy-human-packs-<version>.zip` that matches the crate.
Copy or link the folder into your game, or extract the ZIP into the `assets` folder of your game:

```text
<game>/assets/packs/human.core/hm08-v1/manifest.human.pack.json
<game>/assets/packs/human.wardrobe/sewn-hm08-v4/manifest.human.pack.json
<game>/assets/packs/human.motion/people-v1/manifest.human.pack.json
<game>/assets/packs/ual.core/desktop-ual1-v3/manifest.human.pack.json
```

Ship the packages that your recipes use with the game. Each package has CC0 1.0 data and a `notices` folder.

```rust,ignore
app.add_plugins(HumanPlugin)
    .insert_resource(HumanPackageRegistry::from_package_root("assets/packs")?);
```

Add `HumanPlugin` after the Bevy `AssetPlugin` (it is part of `DefaultPlugins`).
`from_package_root` reads and checks all manifests at startup. This call blocks the caller.
Use `from_manifests` to select disk manifests explicitly.

### Shipped content

Use an absolute path from the game installation. `PackageSource::disk` resolves the root once.
Later reads use that root even if the working directory changes. For an archive, supply a
thread-safe callback that returns `human_assets::AssetResult<Vec<u8>>`. Limit each read to the
specified byte count, including decompression. The registry also checks the returned size.

```rust,ignore
let recipe = HumanRecipe::from_json(recipe_json)?;
let limits = PackageLimits::default();
let source = PackageSource::disk(install_dir.join("assets/packs"))?;
// For an archive, use this source instead.
// let source = PackageSource::from_reader(move |path, limit| archive.read(path, limit));
let registry = HumanPackageRegistry::for_recipe(&source, &recipe, &limits)?;
let notices = registry.notices(&recipe)?;
app.insert_resource(registry);
```

`for_recipe` selects only the package IDs and revisions in the recipe. For several recipes,
use `HumanPackageRegistry::from_source(&source, manifest_paths, &limits)`. Supply paths relative
to the source root with `/` as the separator. Both sources check paths, payload sizes and checksums.
Keep all notice files in the package. `source_locks(&recipe)` returns the selected revisions and digests.

### Prebuilt characters

Register a [runtime bake](exports.md#native-baked-file) before you insert the registry.
The bake and the packages can use different sources.

```rust,ignore
let builds = PackageSource::disk(install_dir.join("characters"))?;
let registry = registry.with_prebuilt(&recipe, builds, "guard.human.baked", &limits)?;
app.insert_resource(registry);
```

Submit the usual `HumanRequest`. On a cache miss the worker checks the bake against the pinned
packages, render variant, materials and clip. Keep the packages available for validation,
textures, clip adaptation and live builds. A valid bake skips target loading and rig fitting.
Read `HumanBuildSource` on the ready root. `Prebuilt` means the worker loaded the bake.
`Generated` means it built the actor from the recipe. `Rebuilt` means it rejected the bake and
used the pinned inputs. Read `HumanDiagnostics.warnings` for the reason. If a required input is
unavailable, loading fails.

## 3. Recipes

A recipe is a JSON file with the extension `.human.json`. It names the packages, the body shape,
the clothes, the face parts, the skin, the rig, and an optional clip. The `face` section gives each human its own eyes,
eyelashes, eyebrows, teeth, and tongue from a seed; see [face parts](face.md). The `skin` section gives each human
its own painted skin: a tone, freckles, moles, blush, and age marks; see [painted skin](skin.md). The `makeup` section
paints makeup over it; see [makeup](makeup.md).
See the [example recipes](../assets/humans),
the [JSON Schema](../schemas/human.schema.json), and the [semantic contract](../schemas/human.contract.md).

Put recipes in the Bevy asset folder and load them as assets, or build a recipe in code:

```rust,ignore
// From the asset folder. Bevy hot reload rebuilds the human.
commands.spawn(HumanRequest::from_asset(assets.load("humans/guard.human.json")));

// From text or from a value that your game makes.
let recipe = HumanRecipe::from_json(text)?.into_recipe();
commands.spawn((HumanRequest::from_recipe(recipe), Transform::from_xyz(4.0, 0.0, 2.0)));
```

For a game character, use a rig with `"skinning": "gpu4"`. The GPU then moves the vertices,
and the CPU updates the joints. `cpu_full` keeps all weights and updates the required meshes on the CPU.
Use it for close views of a few humans. See [performance](performance.md).

## 4. The entity that you get

The entity with `HumanRequest` is the root. The plugin builds the human on a task and adds children:
one mesh entity for each surface (`HumanPart`) and one entity for each joint (`HumanJoint`).

| Component on the root | Function |
| --- | --- |
| `HumanBuildState` | `Pending`, `Loading`, `Building`, `Ready`, or `Failed`. |
| `HumanStage` | `Simple` or `Complete`: whether [the details are there](#a-human-appears-at-once). |
| `HumanActive` | The generation that is shown, with bounds and counts. |
| `HumanBuildTimes` | How long each step of the latest build took on its worker. |
| `HumanSkeleton` | Joint entities and names. The first `canonical_joints` entries belong to the selected rig profile. |
| `HumanAnimation` | Clip playback. Present when the human plays a clip. |
| `HumanRootMotion` | Root motion for the `extract` policy: `delta` is the offset from the playback origin, `step` is the motion of the last frame. |
| `HumanDiagnostics` | Errors and warnings of the latest request. |
| `HumanInspection` | The generated data: rest geometry, fitted rig, weights. |
| `HumanHiddenParts` | Parts that stay hidden through rebuilds and when the root is shown again. Hiding the root hides every part. |

The messages `HumanReady` and `HumanFailed` report each result, and `HumanComplete` reports that all details are there.
The human stands on the origin of the root, in meters, with `+Y` up, and faces `+Z`.
Move, rotate, or parent the root as an ordinary entity. Despawn the root to remove the human.
To change the body or the clothes, insert a new `HumanRequest` on the same root.
The previous human stays visible until the new one is ready. If the build fails, the previous human stays.

The latest request wins. A new request that differs from the one in progress cancels that build at once,
even while the file of a new recipe asset still loads. The result of the cancelled build is dropped:
it sends no `HumanReady` and no `HumanFailed`. While the new recipe loads, the state is `Loading`.
A request that equals the installed human cancels the build and keeps the human, without a new generation.
To cancel a build without a replacement, remove `HumanRequest` and keep the entity.
The installed human stays and the state is `Ready`, or `Pending` if nothing is installed.
A request that you add later is a new request. A worker without subscribers stops between products.
Until it stops, it counts in `HumanDiagnostics::in_flight` and in the active build limit.

A request that failed is not tried again by itself. To retry, submit the request again: insert it,
or take it mutably, even with an equal value. The retry is a new generation. If a recipe file did not load,
the plugin loads the file again. Submitting the request of a human that is installed or that is building builds nothing.
A request that found no `HumanPackageRegistry` made no attempt, so a registry that you insert later starts its build.

### A human appears at once

The images of a skin and the strips of the hair take a few seconds. A human does not wait for them. In an app with a
renderer it appears in a simple form as soon as its shape is known, and gets its details while the game runs.

| `HumanStage` | What is there |
| --- | --- |
| `Simple` | The shape with its coarse triangles, the skeleton, the animation, the sockets and the clothes, which [move](#moving-garments) already. The skin has its tone, a garment its image with a few pixels, and a cap in the colour of the hair stands for the strips. |
| `Complete` | All that the recipe asks for. The hair starts to move. |

- `HumanBuildState::Ready` and the message `HumanReady` mean that a game can use the human: it stands, plays its clip and holds its
  items. They come once, with the first stage. The details keep the generation, the joints, the pose and the clip, and nothing changes its size.
- `HumanComplete { entity, generation }` tells that all details are there. Wait for it to end a loading screen, to take a picture, or
  to change the images and the material of a surface: the surfaces of the simple form go away.
- A human that is complete never gets simple again. It keeps its look until all of a new recipe is ready.
- The garments hang from the first picture on, and nothing moves them when the details come: one solver serves both forms.
- The complete human has the same bytes with and without the simple form.
- A human that shows nothing yet is built before the details of others, and among equals the nearest one comes first.
- A human has no simple form when all its images are there already: another human has them, or an earlier run
  [kept them](#keep-painted-humans-on-the-disk).
- Insert `HumanProgressive(false)` as a resource to show only complete humans. An app without a renderer has no simple form.

### Keep painted humans on the disk

To paint the images of a human takes seconds, and to read them takes milliseconds. With a `HumanDiskCache` an app
paints a human once, and each later start reads it:

```rust,ignore
app.insert_resource(HumanDiskCache::new("cache/humans", 2 << 30));
```

- Insert it before the first request. The folder comes into being with the first human.
- A human whose images are all there appears complete, without the simple form.
- A file has the images of one surface as the device reads them. Its name is the digest of all that they depend on: the
  programs and their inputs, the packages, the version of this crate and of the Infinite Props runtime, and the block formats of
  the device. So an old image never shows after a change, and nothing has to be cleaned.
- When the files take more than the limit in bytes, those that no human needed for the longest time go. The cache does not touch
  other files in its folder. It paints a damaged file again, and an app goes on without the disk where it cannot write.
- A game can bring the folder with the images of its heroes. Fill it with the release build on each platform: devices
  read different formats.
- A host with its own painter takes another folder for each version of it.

### Resource reuse and limits

The plugin reads changed requests and recipe asset events. A root with an unresolved handle waits for a load,
a failure or cancellation. A change to the recipe ID or metadata alone updates the request without a new generation.

Identical requests share a worker. Each root can cancel independently. The nearest active camera sets the distance
priority. Insert `HumanBuildFocus(position)` to use a world position instead. The default without cameras is the origin.
Each frame of waiting offsets one metre of distance, up to the maximum distance penalty of 120 frames.
A completed build holds its slot until the uploads finish. The plugin installs all dependent changes together.

These values are the defaults. Set them before you submit the requests.

```rust,ignore
app.insert_resource(HumanResourceLimits {
    max_active_builds: 2,
    max_uploads_per_frame: 32,
    max_commits_per_frame: 8,
    image_bytes: 512 * 1024 * 1024,
    mesh_bytes: 256 * 1024 * 1024,
});
let registry = HumanPackageRegistry::from_package_root("assets/packs")?
    .with_variant_limit(8)
    .with_clip_limit(32)
    .with_skin_memory(320 * 1024 * 1024);
app.insert_resource(registry);
```

- One upload adds one image, mesh, inverse bind asset or material to Bevy. Reuse of a handle costs no upload.
  The limit applies to new builds and detail changes. It excludes pose updates and the renderer's internal transfers.
  Set a scheduling limit to zero to pause that stage.
- The byte limits cover resident image data with mip levels and mesh vertex, index and inverse bind buffers.
  The mesh limit includes the CPU template and each writable copy. The plugin releases idle buffers in order of last use.
  Active actors and pending uploads keep their buffers. Allow space for both appearances during replacement.
- Hair adds its guides (less than 1 MB) and the pixels of its fiber atlas, once for all actors that share them.
  The atlas takes 17 MB in the main memory for its levels and as much again for the images of L0. There are four
  atlases. [Moving hair](#moving-hair) adds the buffers of its solver.
  If a replacement cannot fit, `HumanFailed` reports `HumanResourceLimit`. The previous appearance stays active.
- The registry keeps up to eight recent variants and four source models by default. `with_variant_limit` sets both counts.
  The adapted clip cache and the raw skin cache have separate limits. Set a cache limit to zero to release unused entries.
  These limits exclude temporary worker data and memory that the renderer or the host owns.

### Change one appearance

Actors can share immutable images, static meshes, GPU rest meshes and inverse binds. Each actor has its own joints,
material handles, CPU mesh writes and solver buffers. Change the factors on the material of the selected part.
For a pixel edit, give `edit_human_image` the entity with `HumanPart` and an image handle from its material.
The first edit makes an RGBA8 copy of the image for that part, also where the shared image is compressed.
The callback receives only the base level.
The plugin updates the mip levels and all material slots that use the same image.

```rust,ignore
let local = edit_human_image(world, part, &color, |rgba| {
    rgba[0..4].copy_from_slice(&[128, 80, 60, 255]);
})?;
```

Use the returned handle for subsequent edits. Direct writes to a shared `Assets<Image>` entry affect all users.
A tint or roughness change keeps the shape. A change to the brow arch, thickness or effective seed replaces
the patches and their atlas together. A face seed also supplies the skin and each face part without its own seed.
An outfit change fits the changed pieces and updates the coverage masks. A new body or rig updates the dependent
fits, weights, dimensions and clip adaptation.

### CPU meshes and visibility

The plugin checks the current camera and shadow visibility before it writes CPU vertices. It keeps the clock,
joints and sockets current while the mesh is hidden. Active solvers can still request the surfaces they need.
Put `HumanMeshRequired` on a part or on the root if a host operation needs current CPU vertices while hidden.
Read the mesh after `HumanPlaybackSet::Skinning`. The first visible frame uses the current pose, even for a paused clip.
In an app without Bevy's `VisibilityPlugin`, the hierarchy controls visibility.

### Attach an item

To attach an item to a hand, make it a child of the joint entity:

```rust,ignore
fn attach(skeletons: Query<&HumanSkeleton, Added<HumanSkeleton>>, mut commands: Commands) {
    for skeleton in &skeletons {
        if let Some(index) = skeleton.names.iter().position(|name| name == "hand_r") {
            commands.entity(skeleton.joints[index]).with_child(Name::new("sword socket"));
        }
    }
}
```

An outfit or body change can replace the joints. A paint change keeps them.
See [Change clothes during play](#change-clothes-during-play). Check the binding when `HumanSkeleton` changes.
For an item that follows a joint, use a `HumanSocket` instead: it needs no such system.

## 5. Animation

The plugin plays one clip for each human, independently of other humans. It runs in `PostUpdate`
in the set `HumanPlaybackSet::Animation`, before Bevy transform propagation.

Change the clip, speed, or time of a human that plays a clip:

```rust,ignore
fn run_when_moving(
    registry: Res<HumanPackageRegistry>,
    mut humans: Query<(&HumanInspection, &mut HumanAnimation)>,
) -> Result {
    let run = "ual.core/animations/in_place/Jog_Fwd_Loop".parse()?;
    for (human, mut animation) in &mut humans {
        animation.set_clip(registry.adapted_clip(human, &run)?);
        animation.set_speed(1.2);
    }
    Ok(())
}
```

`adapted_clip` fits a clip to the proportions of one human. The first call for a clip and a body shape
reads the clip from the package and adapts it; later calls use a cache of the 32 most recent clips.
The clip comes from the package revision that the recipe of the human pins, so two revisions with the
same clip id keep their own animation. The cache key covers the stored clip, its source file, the source
rigs, the fitted rig and the adapter version. Call it when the clip changes, not each frame.

Start playback on a rigged human whose recipe has no clip:

```rust,ignore
let clip = registry.adapted_clip(inspection, &walk)?;
if let Some(animation) = HumanAnimation::for_human(skeleton, inspection, clip) {
    commands.entity(root).insert((animation, HumanRootMotion::default()));
}
```

Clip IDs are `ual.core/animations/in_place/<name>` and `ual.core/animations/root_motion/<name>`.
`human_tool catalog --package <manifest>` prints all IDs.

Root motion has three policies (`HumanAnimation::set_root_motion`):

| Policy | Result |
| --- | --- |
| `in_place` | The root joint stays. Your game moves the root entity. |
| `preserve` | The root joint moves as in the clip. |
| `extract` | The root joint stays. `HumanRootMotion::delta` is the offset from the playback origin: apply it to a stored origin. `HumanRootMotion::step` is the motion of the last frame: apply it once per frame to your character controller. |

### Move a character with `extract`

`HumanRootMotion` has two values. They are not the same thing.

| Value | Meaning | How to apply it |
| --- | --- | --- |
| `delta` | The offset from the playback origin: the clip time since the baseline, plus the loops since it. It grows while the character walks. | To a stored origin: `origin.translation + origin.rotation * delta.translation`, and `origin.rotation * delta.rotation`. Never add the deltas of several frames. |
| `step` | The motion of the last frame, in the frame of the actor before that frame. | Once per frame, to a character controller. |

```rust,ignore
// Add it to `Update`. It runs once per frame and applies the step of the frame before.
fn walk(mut actors: Query<(&HumanRootMotion, &mut Transform)>) {
    for (motion, mut transform) in &mut actors {
        let rotation = transform.rotation;
        transform.translation += rotation * motion.step.translation;
        transform.rotation = (rotation * motion.step.rotation).normalize();
    }
}
```

The plugin writes `delta` and `step` once per frame, in `PostUpdate`, in `HumanPlaybackSet::Animation`.
`step` is replaced each frame, so a system that runs once per frame applies each step once.
A system that runs at another rate, for example in a fixed timestep, must add up the steps itself,
or it loses motion or applies a step twice. The steps of all frames since the origin compose to `delta`.

- A loop is no jump. The offset adds the whole cycles, so `step` stays one frame of motion.
- A paused playback gives an identity `step` and keeps `delta`.
- A seek, a clip change, a change of the policy and `HumanAnimation::reset_root_motion` restart `delta`
  at the current time. The next `step` is measured from that baseline, so the old offset is never a step.
  A seek, a clip change and a change of the policy also move the root joint to the clip root of the new time.
  `reset_root_motion` does not: the pose stays.
- A host that moves the character by itself, for example a teleport, writes the `Transform`
  and then calls `reset_root_motion`. The hair and the garments start again from the pose, as after a seek.
- A rebuild installs a new `HumanAnimation` and `HumanRootMotion`. If the new recipe plays the same clip as the
  installed one (the same `animation` section) on a compatible rig, the new playback goes on from the clip time,
  the speed and the pause of the old one, and the root motion baseline restarts at that time: `delta` restarts at the
  time and `step` is one frame of motion, never the offset since the start. A recipe that plays another clip, another
  start time, speed or policy, or a rig with other joints, starts as the recipe says, at its own time. The controller
  keeps its transform. The first steps are the identity or one frame of motion. The frame of the install can drop one
  frame of motion. An actor that the game layer drives keeps its clock and its playback through a rebuild: see
  [Change clothes during play](#change-clothes-during-play).
- Writing `playback.time` or `playback.root_motion` is no reset, and the next `step` holds that jump.
  Use `seek` and `set_root_motion`.
- The plugin updates `HumanRootMotion` only while the root has a `HumanAnimation`. Remove both together.

`HumanPlugin` does not blend clips. The optional game layer blends its locomotion clips, see
[Game characters](#game-characters-optional). For other blending, ragdolls, or inverse kinematics, correct the joints
in the sets below, or take the whole pose with `HumanHostPose`. Use clips and tools that match the selected skeleton.

### The order of the pose in a frame

The pose of a human is made in `PostUpdate`, in this order. Each step reads what the steps before it wrote in the same frame.

| Step | Set | What runs there |
| --- | --- | --- |
| 1 | `HumanGameSet` (with `HumanGamePlugin`) | `Clock`, `Motion`, `Prepare`, `Locomotion`, `Actions`, `Pose`: the tick, the locomotion, the actions and their events, and the joints of each actor that the game layer drives. |
| 2 | `HumanPlaybackSet::Animation` | The clip of each `HumanAnimation` that the game layer does not drive, and `HumanRootMotion`. Then the arms of both layers [move out of the body and its clothes](poses-and-animation.md#arms-and-clothes). |
| 3 | `HumanPlaybackSet::Face` | The joints of the face. |
| 4 | `HumanPlaybackSet::Corrections` | Your changes to the pose: an aim offset, a lean, a hit reaction. |
| 5 | `HumanPlaybackSet::Ik` | The hands of two humans [who hold each other](#two-humans-in-one-clip), and your inverse kinematics: a hand on a target, a foot on the ground. |
| 6 | `HumanPlaybackSet::Helpers` | The joints that only shape the skin take [their parts of the turns](rig-and-skinning.md#helpers) of the joints that they follow. |
| 7 | `HumanPlaybackSet::Sockets` | The items with a `HumanSocket` follow their joints. |
| 8 | `TransformSystems::Propagate` (Bevy) | Every joint, item and child of an item gets its `GlobalTransform`. |
| 9 | `HumanPlaybackSet::Skinning` | The CPU-skinned meshes (`cpu_full`) take the pose. |

Steps 2 to 7 run one after the other before the propagation, and step 9 after it. `HumanPlaybackSet::Skinning` is
configured with and without the `render` feature, so your systems can order against it in both builds; without `render`
it is empty.

`Corrections` and `Ik` are slots for the systems of your game. The plugin puts nothing in `Corrections`, and in `Ik` it only joins
the hands of a [`HumanPartner`](#two-humans-in-one-clip). A system there reads the joints with `TransformHelper` (the
`GlobalTransform` of this frame does not exist yet) and writes the local `Transform` of joints. For an arm, the library has the
solver `human_core::reach::reach`. For everything else the solver is yours:

```rust,ignore
fn reach(
    hands: Query<(&HumanJointRoles, &HandTarget)>,
    parents: Query<&ChildOf>,
    mut transforms: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (roles, target) in &hands {
        let Some(hand) = roles.get(JointRole::RightHand) else { continue };
        let Ok(arm) = parents.get(hand) else { continue };
        let Ok(arm) = transforms.p0().compute_global_transform(arm.parent()) else { continue };
        // Your solver here. This one only moves the hand onto the target.
        let local = arm.affine().inverse().transform_point3(target.0);
        if let Ok(mut transform) = transforms.p1().get_mut(hand) {
            transform.translation = local;
        }
    }
}
app.add_systems(PostUpdate, reach.in_set(HumanPlaybackSet::Ik));
```

The item in that hand, and every child of the item, such as a light, follow the corrected hand in the same frame.

- **A correction of a canonical joint never adds up.** The clips and the game layer write each canonical joint
  again in every frame, also on a pause and on a clock that does not advance. So a correction that turns such a joint by a
  fixed amount gives the pose of the frame turned by that amount, not that amount once more in each frame. A joint that
  nothing writes in every frame keeps what you wrote last: set it, do not add to it. These are the joints of a rigged human
  without a clip, and the joints of the face and the other supplementary joints, which the face layer writes only when the
  facial pose changes.
- **A correction is for some joints.** To take all canonical joints, use `HumanHostPose`.

### Take the pose over

Put `HumanHostPose` on the root to drive the canonical joints from your own animation graph or a ragdoll, and remove
it to give the pose back. The plugin never inserts or removes it, so it stays on the root through a rebuild.

```rust,ignore
commands.entity(actor).insert(HumanHostPose);    // the ragdoll starts
commands.entity(actor).remove::<HumanHostPose>(); // the character stands up again
```

- While the root has it, no system of the plugin writes a canonical joint. Write them yourself before
  `HumanPlaybackSet::Sockets`, in `Update` or in `HumanPlaybackSet::Corrections`, so that the items follow. A joint keeps
  what you wrote last. The face layer still writes the joints of the face when the facial pose changes.
- It covers the whole actor. There is no mask of joints: to change some joints and keep the others, use a correction.
- **An actor that plays a clip** (`HumanAnimation`, no game layer): the clip time stands while you own the pose, as on a
  pause. `HumanRootMotion::step` is the identity and `delta` stays. When you give the pose back, the clip goes on from the
  time where it stood: the first `step` is one frame of motion and no jump. The joints show the clip again in that frame,
  without a fade. Pose the joints close to the clip, or seek the clip, before you give the pose back.
- **An actor that the game layer drives** (`HumanGameDriven`): the actor stays driven and its simulation goes on. The clock
  ticks, the phase runs, the locomotion follows `HumanMotion`, the actions play, and the markers and foot contacts arrive
  as without you. Call `HumanActions::interrupt()` if you want no action events. When you give the pose back, the whole
  pose, with the actions, fades from the pose that the joints show then (your last pose) to the pose of the game layer, in
  `CROSSFADE_SECONDS` (0.15 s) of the clock of the actor. Nothing starts again: the phase, the weights, the running action,
  its instance and its time are those that ran on. `HumanMotionPlayback::returning()` tells that the fade runs. The fade
  advances with the ticks of the clock, so a clock that does not advance holds your last pose. Taking the pose again during
  the fade ends the fade.
- **A rebuild while you own the pose** keeps `HumanHostPose`. If it makes new joints, they show the initial pose until
  you write them. Find the joints in each frame through `HumanSkeleton` or `HumanJointRoles`, never through entities that
  you kept. The new skeleton appears in `HumanSet::Commit`, in `Update`: a system in `HumanPlaybackSet::Corrections`, or
  in `Update` after `HumanSet::Commit`, writes the new joints in the frame of the rebuild. A plain actor gets a new `HumanAnimation`, which stands at the clip time that the old one had (the same clip on a compatible rig) or at the time of the recipe (another clip) until you give the pose back. A game actor keeps its clock, its phase and its actions, and fades from your last pose to the pose of the game layer over the new joints when you give the pose back.

### Two humans in one clip

Some clips are made for two, such as the dance of `human.motion`. Give both humans the same `Transform`, start both clips at
the same time, and name the partner:

```rust,ignore
let man = commands.spawn((HumanRequest::from_recipe(man), place)).id();
commands.spawn((HumanRequest::from_recipe(woman), place, HumanPartner(man)));
```

The recipes play `human.motion/animations/in_place/Couple_Dance_Loop` and `human.motion/animations/in_place/Couple_Dance_F_Loop`. The two humans
can have any size: in `HumanPlaybackSet::Ik` the arms of both reach until the hands that [hold each
other](poses-and-animation.md#two-humans-who-hold-hands) meet. The time comes from the human who has the component, from the action that plays or from
`HumanAnimation`. If both humans have it, the pair is still joined once. A human with `HumanHostPose` keeps its pose, and then the
partner does too.

The two clips stay together as long as both advance by the same time. One of the two is ready first and starts alone, so bring the one
who gets ready later to the time of the partner:

```rust,ignore
fn join_in_time(
    mut ready: MessageReader<HumanReady>,
    pairs: Query<(Entity, &HumanPartner)>,
    mut dancers: Query<&mut HumanAnimation>,
) {
    for HumanReady { entity, .. } in ready.read() {
        for (own, partner) in &pairs {
            let other = if *entity == own {
                partner.0
            } else if *entity == partner.0 {
                own
            } else {
                continue;
            };
            if let Ok([mut late, other]) = dancers.get_many_mut([*entity, other]) {
                late.seek(other.playback.time);
            }
        }
    }
}
```

The roots of both stay in their place, and the clips carry the bodies. The couple of `human.motion` needs a free circle with a radius of
2 meters around that place.

### Hold an item

Put `HumanSocket` on the game entity that the human holds. It is not a child of a joint.

```rust,ignore
let grip = Transform::from_xyz(0.0, 0.02, 0.05).with_rotation(Quat::from_rotation_x(-FRAC_PI_2));
commands.spawn((Sword, HumanSocket::right_hand(actor, grip), ChildOf(actor)));
```

`actor` is the root entity of the human. `right_hand` and `left_hand` bind by role (see "Joint roles" below), and
`HumanSocket::new(actor, "name", grip)` binds any name of `HumanSkeleton::names`.
The grip is the frame of the item in the space of the joint, in meters. The item is where
the joint is, moved and turned by the grip.

The plugin sets the `Transform` of the item every frame in `PostUpdate`, in the set `HumanPlaybackSet::Sockets`.
That set runs after `Animation`, `Face`, `Corrections` and `Ik` and before Bevy transform propagation
(see [the order of the pose](#the-order-of-the-pose-in-a-frame)). So the item and its children move in the same frame
as the hand, also when your system corrected the hand in `Corrections` or `Ik`. The item can have any parent, or none:
the plugin writes the `Transform` in the space of the parent. Do not write the `Transform` of the item yourself.
Change `grip` to move the item in the hand.

A rebuild can replace the joints. The plugin finds the joint again by its name in `HumanSet::Commit`, in the frame in
which the new skeleton appears and before it despawns the old joints, so the item stays in the same hand and keeps
its entity. From that point on, in the same frame, no socket names a despawned joint: a system that runs after
`HumanSet::Commit` reads a joint of the new skeleton from `HumanSocket::joint()`.

While the item has no joint, it stays alive and keeps its last `Transform`. This happens before the human is
ready, for a recipe without a rig, for a rig without that joint name, and after the human is despawned.
An item that is a child of the actor is despawned with the actor. An item with another parent, or none, stays.
`HumanSocket::joint()` returns the joint entity, or `None` while the item is not attached.
`HumanSocket::binding()` also tells the skeleton generation.

If you spawn an entity as a child of a joint anyway, a rebuild does not despawn it. The plugin moves every child
of an old joint to the joint of the same name in the new skeleton and keeps its local `Transform`.
A child of an old joint that has no counterpart, a child of a removed part, and any child after a rebuild
without a rig move to the root and keep their place in the world. Use `HumanSocket` for items that must
follow a joint: it keeps the grip and works from the first frame after the rebuild.

### Joint roles

A role names a place on the body, not a joint of one rig. `JointRole` has `Head`, `Chest`, `Pelvis`,
`LeftShoulder`, `RightShoulder`, `LeftHand`, `RightHand`, `LeftFoot` and `RightFoot`. A `JointRoleMap`
(in `human_core::rig`) gives the joint name of each role for one rig. `human_core::profile::UAL1` has 65
canonical joints and can have additional face joints. The `COMPACT` fixture has eight joints.
It puts the right hand (`grip.R`) before the left hand (`grip.L`) and has no shoulders or face joints.
Use `RigProfile::for_names` to identify a known skeleton or `HumanJointRoles::resolve` with its role map.
The compact target uses a UAL source with a rig ID that ends in `/rigs/compact`. It keeps the mapped
joints and assigns the other weights to their nearest retained ancestors. The sample packs supply UAL1.
The compact fixture requires a host pose for animation. It has no UAL clip adapter.

Each generation of a rigged human has a `HumanJointRoles` component on the root. The plugin replaces it with the
skeleton, in the same frame. `get(role)` returns the joint entity of the current generation, or `None` when the rig
has no joint for the role. `missing()` lists the roles that the rig lacks and `map()` gives the map that was used.

### Hold an item by role

`HumanSocket::at_role(actor, role, grip)` binds the joint of a role. `right_hand` and `left_hand` are
`at_role` with `RightHand` and `LeftHand`. The same code and the same grip hold an item on a tall and a short body,
and on any rig that has the role:

```rust,ignore
commands.spawn((Torch, HumanSocket::at_role(actor, JointRole::LeftHand, grip)));
```

A `joint_name` that is not empty wins over the role, so writing `socket.joint_name` takes another joint.
An item whose role or joint is missing stays alive and keeps its `Transform`, as above, and reports
`HumanSocketBinding::Unbound`. `HumanSocket::missing()` tells the reason: `HumanSocketMissing::Skeleton`
(the actor is not ready, has no rig, or is gone), `HumanSocketMissing::Role(role)` (the rig has no joint for the role)
or `HumanSocketMissing::Joint` (the rig has no joint of that name). It is `None` while the item is attached.

### Fitted dimensions

Every ready human has `HumanDimensions` on the root, with and without `render`. The plugin measures the fitted body
alone: clothes and items never change it, so a dressed and an undressed human have the same values.
All positions are in the space of the root, in metres, +Y up, for the rest pose.

- `foot` is the point of the rest body on the ground: the lowest visible body vertex (the same height as
  `HumanActive::visible_min_y`), under the middle of the feet. With the feet origin, `foot.y` is 0.
- `eye_height` is the height of the eyes above `foot`. It comes from the centres of the eye helpers of the model, which
  the eye parts are built on, so it follows the fitted face and does not depend on whether the recipe turns the eyes on.
  `eye_source` says so (`EyeSource::Anchors`). A model without eye helpers uses the eye joints of the rig
  (`Joints`), and a body without either uses a part of the stature (`Stature`). `eye_point()` is the eyes in the space of the root.
- `bounds` is the box of the visible body, without helper, ground and shoe vertices. The rest pose has the arms out,
  so the box is as wide as the arm span. `height()` is its height.
- `capsule` is a default collider that stands on `foot`: `radius` is half the shoulder width, `height` is the total height
  of the body, and `center` is the middle. The cylinder between the half spheres is `cylinder_length()` long. It is `None`
  when the rig has no shoulder joints.

`HumanFittedDimensions` holds the values as measured. The plugin updates both components when the fitted dimensions change.

**The game owns collision.** The plugin proposes these values. It never builds a collider, never moves the root and
never reads a collider back. To use your own sizes, put `HumanDimensionsOverride` on the root. Each `Some` field replaces
the fitted value, and each `None` field keeps following the body:

```rust,ignore
commands.entity(actor).insert(HumanDimensionsOverride {
    capsule_radius: Some(0.3),   // the game wants a wider collider
    eye_height: Some(1.55),      // for a camera
    ..default()
});
```

The plugin never writes or removes the override, so it survives a rebuild. After a rebuild the non-overridden values
are those of the new body. A change or a removal of the override updates `HumanDimensions` in the next `PostUpdate`.
The capsule always stands on the effective `foot`; set `capsule_radius` and `capsule_height` together on a
body without shoulder joints. A value that is not finite, or a capsule size that is not positive, is ignored.

### Game characters (optional)

`HumanGamePlugin` is a plugin on top of `HumanPlugin`, not a cargo feature. Add it after `HumanPlugin`:
it panics at startup when `HumanPlugin` is missing. It works with and without `render`.
Its systems act only on roots that have a `HumanCharacter`. A root without it, and an app without the plugin,
behave as before: the recipe clip plays through `HumanAnimation`, and `set_clip`, `seek`, `set_speed` and
`set_root_motion` keep working.

```rust,ignore
app.add_plugins((DefaultPlugins, HumanPlugin, HumanGamePlugin));

commands.spawn((Guard, HumanRequest::from_asset(assets.load("humans/guard.human.json")), HumanCharacter::npc()));
commands.spawn((Hero, HumanRequest::from_asset(assets.load("humans/hero.human.json")), HumanCharacter::player()));

// Every frame, in `Update` or earlier, from the controller of the game:
fn report(mut actors: Query<(&Controller, &mut HumanMotion)>) {
    for (controller, mut motion) in &mut actors {
        motion.velocity = controller.velocity; // world space, m/s, +Y up
        motion.grounded = controller.on_ground;
    }
}
```

- `HumanCharacter::player()` and `HumanCharacter::npc()` are presets. `kind` is a label that you can read.
  The library never branches on it. Each difference is a value in `HumanCharacter::motion`
  (`HumanMotionSettings`) that the preset fills in and that you can override, for example
  `HumanCharacter::npc().with_motion(HumanMotionSettings { response: 0.1, ..HumanMotionSettings::NPC })`.
  `response` is the time constant in seconds with which the derived velocity follows your intent: 0.08 for a player and 0.25 for an NPC.
  `airborne_after` is the time in seconds that the intent must stay off the ground before the actor counts as airborne.
- `HumanMotion` is your intent, on the root. It has the world velocity `velocity` (the ground is `x` and `z`, the vertical speed is `y`),
  `grounded` and `facing`. `HumanFacing::Root` faces where the root `Transform` faces (+Z of the human), and
  `HumanFacing::Direction` faces a world direction. `HumanCharacter` adds a default `HumanMotion` if you spawn none.
- `HumanMotionState` is the read-only result. The plugin writes it once per tick of the [clock](#the-clock-of-an-actor)
  of each root with a `HumanCharacter`: `speed` (m/s, over the ground), `course` (degrees to the left of the facing:
  0 forward, 90 left, -90 right, 180 back), `vertical_speed`, `grounded`, `airtime`, and the flags `just_left_ground`
  and `just_landed`, which are true for one tick. Speed and course come from the velocity after smoothing. The course keeps
  its last value while the speed is below `COURSE_MIN_SPEED` (0.2 m/s). A [motion set](#motion-sets) maps this state to
  idle, walk, run, strafe, jump, fall and land.
- The systems run in `PostUpdate`, in `HumanGameSet`, before `HumanPlaybackSet::Animation` (see
  [the order of the pose](#the-order-of-the-pose-in-a-frame)). So they read the intent
  after all your `Update` systems, and everything runs before the transforms propagate. Write `HumanMotion` in `Update`
  or earlier; a system that reads `HumanMotionState` runs after `HumanGameSet::Motion`. The variants run in this order:
  `Clock` (the tick of each actor), `Motion` (the derived state), `Prepare` (the clips of the motion set and of the
  action set), `Locomotion` (the role, the weights of the clips, the phase and the fades), `Actions` (the requests, the
  time and the events of the actions, and the foot contacts) and `Pose` (the joints, with the actions layered over the
  locomotion).
- The game owns movement, collision, input and AI. The plugin never moves the root. Its components stay on the root through a rebuild.
- Until the clips of a motion set are ready, an opted-in actor still plays the clip of its recipe through `HumanAnimation`.

#### The clock of an actor

Each opted-in root has a `HumanClock`: `HumanCharacter` brings one. A tick is one step of the simulation of the actor:
its derived motion, its locomotion role, the phase of its gaits and its fades. Every game system of a tick uses the
step of the clock, `HumanClock::delta_secs()`, and never `Time`. The clock has `tick()` (the number of steps),
`time()` (the sum of the steps in seconds), `phase()` (the step cycle of the gaits, see below) and `advanced()`
(whether the clock advanced in this frame). The install never touches it, so a rebuild keeps the tick and the phase.

- `HumanClockMode::Frame`, the default: the plugin adds the delta of `Time` once per frame, in `HumanGameSet::Clock`.
- `HumanClockMode::Manual`: only your game advances the clock. Spawn `HumanClock::manual()` with the character and call
  `advance(seconds)` before `HumanGameSet::Clock` of the frame, for example in `FixedUpdate`:

```rust,ignore
commands.spawn((Hero, HumanRequest::from_asset(assets.load("humans/hero.human.json")),
    HumanCharacter::player(), HumanClock::manual()));

fn step_humans(time: Res<Time>, mut clocks: Query<&mut HumanClock, With<Hero>>) {
    for mut clock in &mut clocks {
        clock.advance(time.delta_secs()); // in FixedUpdate this is the fixed step
    }
}
app.add_systems(FixedUpdate, step_humans);
```

- The plugin makes at most one tick per frame. The time that you gave since the previous frame forms that tick: two
  `advance` calls in one frame make one tick of their summed length, and `tick()` counts both. The derived velocity
  follows your intent with an exponential, so one long tick and two short ones give the same velocity for the same intent;
  the phase can differ a little while the speed changes. A game that needs each of its steps as a tick of its own
  advances the clock once per frame.
- A frame without time is no tick. The actor then keeps its derived state, its role, its phase and its pose, whatever
  its `HumanMotion` says. A flag such as `just_landed` keeps its value too, so a system that counts events checks
  `advanced()`.
- Advancing the clock is the simulation. Showing the pose is separate: in `HumanGameSet::Pose` the plugin writes the
  joints from the state of the last tick, in every frame, and changes no state of the simulation. So showing a pose twice,
  or not at all, changes no result of the simulation. It only notes when you [take the pose over](#take-the-pose-over) or
  give it back.
- Each actor has its own clock. One actor on a paused clock does not change another one.

#### Motion sets

`HumanMotionSet` is data on the root that names a clip for each locomotion role: idle, walk, run, sprint, strafe left,
strafe right, back, jump, fall and land. A role may stay empty. `HumanMotionSet::people()` fills it: the idle is the
relaxed stand of `human.motion` (`RELAXED_STAND`), and the other roles have the `in_place` clips of `ual.core` (Walk_Loop,
Jog_Fwd_Loop, Sprint_Loop, Jog_Left_Loop, Jog_Right_Loop, Jog_Bwd_Loop, Jump_Start, Jump_Loop and Jump_Land). The recipe
of the actor pins both packages. Build your own with `HumanMotionSet::new().with(role, HumanMotionClip::measured(clip, speed_clip))`.
A moving role can name a `speed_clip`, the `root_motion` clip of the same gait, for the speed that the actor needs.

```rust,ignore
commands.spawn((
    HumanRequest::from_asset(assets.load("humans/guard.human.json")),
    HumanCharacter::npc(),
    HumanMotionSet::people(),
));
```

- The plugin prepares the clips on the `AsyncComputeTaskPool`: it adapts each clip to the body of the actor with
  `HumanPackageRegistry::adapted_clip`, which reads the package on a cache miss, and measures the gait speed of each
  `speed_clip` (the distance per cycle over the ground, divided by the duration, on this body).
  It starts when the set appears or changes, or when the fitted rig or package pins change.
  The result is `HumanMotionClips`, with the generation that it was made for. The set, `HumanMotionClips` and the playback
  stay on the root through a rebuild. The previous clips keep playing until the new ones are ready.
- A role is absent when the set leaves it empty or the pinned package does not have its clip. An absent role never stops the actor.
  `HumanMotionClips::problems()` lists the reason of each (`Empty`, `Clip(error)`, or `Speed(error)` for a role that plays
  without a measured speed), and `missing()` lists the roles that have no clip. A role that failed is prepared again when the set
  changes or the fitted rig or package pins change.
- The actor plays the first role with a clip in a fixed chain (`LocomotionRole::fallback`): run goes to walk and idle; sprint
  to run, walk and idle; walk to run and idle; strafe left, strafe right and back to walk, run and idle; jump to fall and idle;
  fall to jump and idle; land to idle; idle to walk. When no chain has a clip, the first role with a clip in the order
  of `LocomotionRole::ALL` plays. `HumanLocomotion::wanted` is what the movement asks for, and `HumanLocomotion::playing` is the
  role that leads the pose.
- The mapping is a state machine (`LocomotionMachine`) on `HumanMotionState`. On the ground the speed chooses idle, walk, run
  or sprint. The limits are the middle between the measured gait speeds (a gait that is not measured has
  `DEFAULT_WALK_SPEED`, `DEFAULT_RUN_SPEED` or `DEFAULT_SPRINT_SPEED`), a quarter of the walk speed for stopping, and a band of
  10 percent around each limit so that the role does not flicker. The course chooses a strafe (60 to 120 degrees to the left or
  the right) or the back (over 120 degrees), with a band of 15 degrees. Leaving the ground with a rise of more than
  `JUMP_MIN_SPEED` is a jump: the jump clip plays once, then the actor falls. Leaving it in another way is a fall.
  Reaching the ground plays the land clip once, which ends early when the actor moves on (after at least `LAND_MOVING_MIN`), and then the ground role follows.
  A jump or a land role without a clip is skipped.
- On the ground the pose blends the clips, and `HumanLocomotion::playing` is the role that leads it. The speed shares
  idle, walk, run and sprint: the two gaits around the speed, at their measured speeds, share it linearly. The course
  shares the moving part of the pose among the forward gaits, strafe left, back and strafe right: the two ways around the
  course share it linearly (forward at 0 degrees, left at 90, back at 180, right at -90). A way without a clip goes forward.
  `HumanMotionPlayback::weight(role)` reads the weights of the last tick.
- All moving clips play at one phase, `HumanClock::phase()`, so the feet stay in step through a change of speed or
  course. The plugin measures where the left foot of each moving clip comes down (`HumanMotionClips::lead`: the start
  of the longest stretch of the cycle in which the left foot stays near its lowest height) and samples each clip at
  the phase plus its lead, so the left foot of every clip comes down at the phase 0. In the UAL clips the left foot of
  the walk, the jog, the sprint and the strafes comes down within 0.07 of a cycle of each other, and that of the backward
  jog about 0.3 later. The phase runs at the distance travelled over the blended stride, the
  sum of weight times gait speed times cycle duration. So a gait plays at its own pace at its own speed, and slower
  when slower: the strafe of the UAL set, measured at 3.05 m/s, plays at a third of its pace at a walking speed.
  At most `QUICKEST_CYCLES` (in `human_core::locomotion`, 2.5 cycles per second); above that the feet slide.
  The phase stands while the actor stands. The idle has a time of its own.
- The weights follow the speed and the course. A sudden change still blends: the weights move by at most one whole weight
  in `CROSSFADE_SECONDS`. A change between the ground and a jump, a fall or a land, the takeover from the recipe clip
  and a set that replaces a clip that the pose shows fade from the pose that was shown, in `CROSSFADE_SECONDS`.
  A change during a fade starts from the blended pose, never from the old target, so nothing restarts and nothing pops.
  A jump and a land start at their beginning and hold their last pose; a fall loops. A set that replaces a moving clip
  that the pose shows starts the phase again.
- Each actor has its own `HumanMotionPlayback`, so two actors never share a time. It holds the state of the last tick:
  `time(role)`, `weight(role)`, `phase()`, `current()` and `leaving()`.
- While an actor has a ready clip, it has the marker `HumanGameDriven`. The game layer writes its canonical joints and
  `HumanRootMotion`, and `HumanPlaybackSet::Animation` skips the actor. Its recipe `HumanAnimation` stays on the root and stands
  still. The face layer is not affected. Removing the set, `HumanCharacter` or all ready clips gives the actor back to its recipe clip.
  To drive the joints yourself for a while, do not remove anything: [take the pose over](#take-the-pose-over) with `HumanHostPose`.
- **No duplicate movement: the game moves the actor.** The display clips are `in_place`, and the plugin keeps the root
  joint of every clip over its place, so the pose never carries the body forward. `HumanRootMotion` of a driven actor is
  always the identity, and the plugin never writes the root `Transform`. Move the root with your own controller.
  The gait speeds and the leads are read-only information for your controller and your animation choices.

#### Actions and animation events

An action is a clip that plays over the locomotion of an actor with a mask, and that has named markers.
`HumanActionSet` is host data on the root that defines the actions of an actor by name. Inserting it brings a
`HumanActions`, the state that plays them, and the foot contacts of any actor with a motion set use the same state.
The actor needs a motion set with at least one ready clip: actions layer over its pose.

```rust,ignore
commands.spawn((
    HumanRequest::from_asset(assets.load("humans/guard.human.json")),
    HumanCharacter::npc(),
    HumanMotionSet::people(),
    HumanActionSet::new().with(
        HumanAction::ual("attack", "Sword_Attack") // in_place/Sword_Attack of the UAL package
            .with_marker("hit", 0.4),               // a name and a time in the clip, in seconds
    ),
));

// In `Update` or earlier:
fn attack(mut guards: Query<&mut HumanActions, With<Guard>>) {
    for mut actions in &mut guards {
        let instance = actions.play("attack"); // unique for this actor; keep it to tell the events apart
    }
}

// After the game set (or in `Update`, where it reads the events of the last frame):
fn read(mut events: MessageReader<HumanAnimationEvent>) {
    for event in events.read() {
        match &event.kind {
            HumanAnimationEventKind::Marker { marker, .. } if &**marker == "hit" => { /* hurt */ }
            HumanAnimationEventKind::Completed { .. } => {}
            HumanAnimationEventKind::Cancelled { reason, .. } => { /* never a hit after this */ }
            HumanAnimationEventKind::Contact(foot) => { /* a footstep */ }
            _ => {}
        }
    }
}
app.add_systems(PostUpdate, read.after(HumanGameSet::Actions));
```

- **Definition.** A `HumanAction` has a unique `name`, a `clip` (use an `in_place` clip: the game moves the actor), a
  `mask`, `fade_in` and `fade_out` in seconds (defaults 0.1 and 0.2), a `rate` (seconds of the clip for each second of
  the clock), `looping`, and `markers`: a name and a time in seconds of the clip, before the rate. The packs hold no
  markers: they are your data. `HumanAction::ual(name, "Sword_Attack")` takes a clip of the UAL package, and
  `HumanActionSet::ual()` lists Sword_Attack (`sword_attack`), Sword_Attack_Standing, Punch_Jab (`punch`), Hit_Chest
  and Interact without markers; change one with `get_mut` or `with`. A marker must lie in `0..=duration` of a clip
  that plays once, and in `0..duration` of a looping one. Another marker is listed in `HumanActionClips::problems()` and
  never delivered; a marker at the end of a clip is delivered just before its completion.
- **Preparation.** The plugin prepares the clips of the set on the `AsyncComputeTaskPool`, as it does for the motion set:
  it adapts each clip to the body of the actor with `HumanPackageRegistry::adapted_clip`, which caches, and derives the
  masks. It starts when the set appears or changes, or when the fitted rig or package pins change. The result is
  `HumanActionClips`, with the generation that it was made for. The previous clips stay in use until the new ones are
  ready. An action whose clip the pinned package does not have, or whose rate is not a positive number, is not ready.
  `HumanActionClips::is_ready(name)` tells it, and `problems()` says why.
- **Play, interrupt, cancel.** `HumanActions::play(name)` returns a `HumanPlayInstance`. It is unique for the actor,
  starts at 1 and grows with each play; two actors can have the same number, so tell an event by its actor and its instance.
  `interrupt()` ends the action that plays, and `cancel(instance)` ends that play when it is the one that plays. Playing
  another action ends the one that plays too. Each request is queued and done in the next tick of the clock of the actor,
  in the order in which you made it, before any time passes: a clock that does not advance leaves the requests queued, and
  an action that you interrupt cannot deliver a marker from that tick on. `current()` gives the instance, the action
  and the seconds that it has played; `is_playing(instance)`, `last_instance()` and `pending()` read the rest.
- **When the clip is not ready.** A play does not wait. When the tick that starts it finds that the action cannot play, it
  refuses it: the instance gets `Cancelled` with the reason `NotReady` (the action is in the set, but its clip is not
  prepared yet, failed to prepare, or the actor is not driven by the game layer) or `Unknown` (no such action). The action that
  played before goes on. Check `HumanActionClips::is_ready` first when it matters. A game that needs the attack anyway
  can apply its effect without the marker.
- **Masks.** `HumanActionMask::UpperBody` (the default) moves the spine from `spine_01` up and everything on it: the arms,
  the hands, the neck and the head. The legs, the pelvis and the root keep following the locomotion and its foot sync. The
  mask is derived from the hierarchy and the roles of the rig, not from a list of indices: its first joint is the child of the
  pelvis role joint on the way to the chest role joint (`JointRoleMap::upper_body_mask`, and `FittedRig::upper_body_mask`).
  A rig whose roles give no spine cannot play an upper-body action. `HumanActionMask::WholeBody` moves every canonical joint;
  its root joint keeps its place over the actor, as in the locomotion clips, so no action moves the body.
- **Layering.** In `HumanGameSet::Pose` the plugin layers the action over the pose of the locomotion: a joint inside the
  mask blends from the locomotion to the clip by the weight of the action, and a joint outside it is the locomotion, bit for
  bit. The weight rises over `fade_in`, and for a clip that plays once falls over `fade_out` before its end. An action that
  is interrupted keeps playing for display and goes out over its `fade_out` from the weight that it had; only the last
  interrupted action fades out. The display changes no state. The time of an action advances only in a tick of the clock of
  the actor, by `delta_secs()` times the rate.
- **State.** `HumanActions` is plain game state: the instance, the name and the time of the action that plays, the one that
  goes out, the last instance number and the cursor of the foot contacts. It holds no clip, and the install never touches it.
  A rebuild keeps the running action, its time and its instance, and the action finds the clips of the new body by its name
  once they are ready. An action that leaves the set, or whose actor loses its motion set, ends with `Cancelled` and the reason `Removed`.

`HumanAnimationEvent { actor, instance, tick, kind }` is a Bevy `Message`, like `HumanReady`. The plugin registers it.

- `Contact(HumanFoot)` is a foot that comes down. It has the instance `HumanPlayInstance::LOCOMOTION` (0). The left foot is
  down at the phase 0 of the clock and the right foot at 0.5, see [the clock](#the-clock-of-an-actor). It is sent only while the
  moving clips have at least `CONTACT_MIN_WEIGHT` (0.5, in `human_core::locomotion`) together in the pose, so not while the
  actor stands, jumps or falls, and not in the first part of a change from idle to a walk. A contact that the weight suppresses is gone:
  it is not delivered later.
- `Marker { action, marker }` is a marker that the action played over.
- `Completed { action }` is the end of a clip that plays once. A looping action never completes.
- `Cancelled { action, reason }` is any other end: `Interrupted`, `Replaced`, `Unknown`, `NotReady` or `Removed`.

Each event is sent once. These rules hold for a long step as for many short ones:

- A step covers `[before, after)` of the clip time, or of the unwrapped phase for the contacts. A marker exactly at the end
  of one step belongs to the next one. The last step of a clip that plays once is closed, so a marker at its end is delivered
  with it and before `Completed`. The math is in `human_core::markers`.
- A step that crosses several markers sends them in the order of the clip. A loop that wraps, or a step that spans many
  cycles, sends a marker once for each crossing (at most 64 for a marker in one step).
- A tick that merges several host steps sends all its events with the final `HumanClock::tick()`.
- Each play ends with exactly one `Completed` or `Cancelled` and sends no marker after it. An action that you interrupt
  before its hit sends `Cancelled` and never the hit, even when the time of the hit passes. Despawning the actor sends nothing.
- A phase that starts again (a set that replaces the shown moving clip) is not a crossing: the cursor of the contacts goes
  to the next start of a cycle and sends nothing, and the left foot at 0 comes down when the phase moves on from it.
  A clock that you replaced, whose phase is no longer where the cursor is, makes the cursor follow it without events.
- The events of one tick come in this order: the contacts, then what the requests did, then the markers and the completion.

**Read the events once.** Bevy keeps a message for two frames, and each `MessageReader` has its own cursor. A system that
runs every frame reads each event once: either in `PostUpdate` after `HumanGameSet::Actions` (the same frame), or in `Update`
(the next frame). A system in `FixedUpdate` may not run in a frame and so lose events; collect them in an `Update` system if
you need them there. The plugin delivers the events in `HumanGameSet::Actions`, before the pose is written.

### Change clothes during play

Insert a new `HumanRequest` on the same root, as in [recipes](#3-recipes): a recipe with another garment
or a tint. This is the whole call. The previous human stays visible while the new one builds, and the new one
replaces it in `HumanSet::Commit`, in one frame.

```rust,ignore
// The recipe that the root asks for now: `HumanRequest::Recipe(recipe)`. A request from an asset
// has no recipe in the component; keep your own copy of the recipe, or build it again.
fn change_clothes(mut actors: Query<&mut HumanRequest, With<Player>>) -> Result {
    for mut request in &mut actors {
        let HumanRequest::Recipe(recipe) = &*request else { continue };
        let mut recipe = (**recipe).clone();
        let jerkin = recipe
            .attachments
            .iter_mut()
            .find(|attachment| attachment.asset.as_str() == "human.wardrobe/clothes/leather-jerkin")
            .ok_or("the recipe has no jerkin")?;
        jerkin.enabled = false;                    // take the jerkin off
        // or dye it:
        // jerkin.inputs.primary = Some("#4a1f1c".into());
        *request = HumanRequest::from_recipe(recipe);
    }
    Ok(())
}
```

- **What goes on.** The root, its `Transform`, the actor, and every item with a `HumanSocket` (same entity, same hand,
  same grip) stay. A game actor keeps its `HumanClock`, `HumanMotionPlayback` (the phase, the weights and the fades),
  `HumanLocomotion`, `HumanActions` (the running actions and their instances and markers), `HumanHostPose`,
  `HumanDimensionsOverride`, `HumanMotionSet` and `HumanActionSet`. The plugin reuses the clips when the fitted rig
  and the package pins are unchanged. Otherwise, the old clips play until the new clips are ready. The fitted dimensions come from
  the body alone, so a change of clothes or tint leaves `HumanDimensions` as it was. A plain actor keeps the time, the speed
  and the pause of its clip, and the root motion restarts at that time (see [Move a character with
  `extract`](#move-a-character-with-extract)).
- **Compatible rigs.** The rigs are compatible when the joints have the same names in the same order
  (`HumanSkeleton::is_compatible_with`). Every change of clothes, tint or skin of the same body model is
  compatible. A host reads the result from `HumanActive::rig_change` on the root, when it handles `HumanReady`:
  `Compatible`, `Initial` (the first generation, or the one before had no rig) or `Incompatible` (other joints, or no
  rig now). The message `HumanReady { entity, generation }` is the same as for the first build. After an
  `Incompatible` rebuild the sockets that name a joint that the rig lacks have no joint, see `HumanSocketMissing`, and a
  plain actor starts its clip from its recipe. A recipe without a rig leaves a game actor standing: the clock and the
  actions go on and send their events without a pose, the phase of the walk stays, and the items keep their last
  transform until a rig is back.
- **When it fails.** A request that cannot be built (a missing asset, for example) sends `HumanFailed { previous_generation_active: true }`
  and changes nothing: the last valid outfit stays with its joints, surfaces, `HumanActive`, `HumanInspection`, items and
  game state, and the actor keeps moving. `HumanBuildState::Failed` on such a root is no stopped actor. A failed
  attempt can use a generation number, so the generations of the installed outfits are not consecutive: compare them,
  do not count them. Submit a valid request that differs from the installed one to continue; a request equal to the
  installed one builds nothing.
- **What the host does.** A rebuild can replace joint entities. Do not retain them across an outfit change. Resolve a joint by its role (`HumanJointRoles::get`) or by its name (`HumanSkeleton`) in each frame, or
  when `HumanReady` arrives. Hold items with `HumanSocket`, not as children of a joint. A component that you added to the
  root stays; a `HumanAnimation` that you inserted on a root whose recipe has no animation is removed by the rebuild, so
  insert it again when `HumanReady` arrives.

### Save, late join and rollback

Install `HumanPlugin`, `HumanGamePlugin` and a package registry in each world. Give each
`HumanCharacter` and each item that you want to save a unique, stable `HumanGameId`.
Use `HumanSocket` for equipment. Leave local camera sockets without a game ID.

```rust,ignore
world.entity_mut(actor).insert(HumanGameId("guard-7".into()));
world.entity_mut(sword).insert(HumanGameId("sword-7".into()));
// Capture after the game systems finish a tick.
let save = HumanSnapshot::capture(world, actor)?;
let bytes = serde_json::to_vec(&save)?;

let restored: HumanSnapshot = serde_json::from_slice(&bytes)?;
let root = restored.restore(receiving_world)?;
```

The snapshot stores the installed recipe and source digests, local transform, equipment grips,
motion and action state, clock tick, playheads and event cursors. The recipe keeps its `hair` object
as the host gave it, also on a server that builds no hair. The snapshot also tells whether
`HumanHiddenParts` hides the hair. Other hidden parts belong to each world. Moving hair starts from
the restored pose. The receiver checks the pins before
it changes the actor. It reuses entities by game ID and resolves local joints and clips. If an item
is missing, it creates an entity for the ID and socket. The host supplies the item visuals and
game logic. An item removed by rollback stays alive and loses its socket.

Wait until `HumanRestoring` is absent and check `HumanRestoreFailed` before advancing the actor.
The clock stops during preparation. The next tick resumes at the saved event cursor.
For rollback, discard events from the abandoned timeline in the host event queue.
Camera, detail level, asset handles and solver state stay local. `restore` keeps the installed
skinning and physics choices on an existing actor. A new actor uses the defaults.
Use `restore_with(world, skinning, physics)` to select them explicitly.

### Whole-character detail

With the `render` feature, `HumanGamePlugin` selects a visual level for each root with `HumanCharacter`.
The default is `HumanLod::Automatic`. Roots without the game layer and exported files keep the authored level.
Read `HumanLodState` after `HumanSet::Commit`. Its `requested` and `active` fields can differ while a worker
prepares the next level. The `projected_height` field gives the height in physical pixels of the selected viewport.

| Level | Initial height | Visual set | Display samples |
| --- | --- | --- | --- |
| L0 | 650 px or more | Authored surfaces and maps, moving hair, garments and soft parts | Each frame |
| L1 | 240 to below 650 px | Reduced body and outfit, fewer brow clusters, hair of up to 18,000 triangles, skin up to 1024 px | 30 Hz |
| L2 | 90 to below 240 px | Coarser surfaces, curved brow strips, hair of up to 5,000 triangles, packed maps, skin up to 512 px and a shadow proxy | 15 Hz |
| L3 | Below 90 px | Merged opaque surfaces and a 256 px atlas with facial marks, and hair of up to 900 triangles | 8 Hz |

```rust,ignore
use bevy_human::prelude::*;

commands.entity(actor).insert(HumanLod::Fixed(HumanLodLevel::L1));
commands.entity(actor).insert(HumanLod::Automatic);
commands.entity(minimap).insert(HumanLodView::Exclude);
commands.entity(reflection).insert(HumanLodView::Finest(HumanLodLevel::L2));
commands.entity(camera).insert(HumanCameraCut);
```

The selector uses the fitted rest height, world transform, projection and viewport of each active camera.
It takes the finest eligible level across the views. Put `RenderLayers` on the root to select camera layers
for the actor. A view outside the body bounds cannot force a change. With no eligible view the actor keeps
its request. A new actor without a view starts at L0 unless you select a fixed level.

The default upgrade threshold is 115% of the boundary. The height must stay below 85% for 0.25 s
before a downgrade. Near a boundary the plugin prepares the adjacent level. On a camera cut, insert
or replace `HumanCameraCut` on the camera to request the destination immediately. The first view and a
large change in projected size also use the nominal thresholds. Set `HumanLodSettings` to change the
boundaries, hysteresis, delay, prefetch or display rates. A rate of zero gives the full display rate.

- The first build can start at L3. A change of level uses the fitted and masked surfaces and a lossless
  copy of the source maps. It does not submit a recipe, run the painter or send a second `HumanReady`.
  The logical body, fitted dimensions and `HumanInspection` stay at the authored resolution.
  `HumanActive` gives the current draw counts and rest bounds. These counts exclude the shadow proxy.
- Preparation and uploads use the [resource limits](#resource-reuse-and-limits). The old set stays visible
  through the last upload. A failed replacement sets `HumanLodState::problem`. Change the limits or select
  another level to retry. Allow space for both sets. The CPU source maps and the temporary worker data
  are separate from the resident render buffers. A private pixel edit applies to its level and texture layout.
- Use `HumanHiddenParts` for first-person masks. Add it before the first build, even if it is empty, to
  keep garments separate for immediate changes. If you add it later, the plugin separates merged garments
  on the next visual commit. The body mask takes effect immediately.
- Set `HumanLodShadows` on the root. `Automatic` uses the full set at L0, omits small face casters at L1,
  uses a skinned `HumanShadowProxy` at L2 and omits shadows at L3. Select `Geometry`, `Proxy` or `Disabled`
  to override it. The proxy casts the complete silhouette independently of first-person part masks.
  Hiding the root hides the proxy too.
- The display interpolates between staggered samples. The clock, root motion, action events and collision
  inputs stay on the host tick. A socket or `HumanMeshRequired` keeps the pose current. A visual change
  keeps the same joints, playhead and socket bindings. Secondary motion stops at reduced detail and
  resumes from the current skinned pose at L0.

In the interactive preview, press **L** to cycle through the four fixed levels and automatic selection.
Press **0** for automatic selection and **5** for a close view of the face. The status shows the requested
and active levels. Use the wheel to move from the face to the crowd view and back. Screenshot and
single-run commands keep L0.

### Playable reference scene

The examples show one complete game path. Run it with a window:

```sh
cargo run -p bevy_human --features example-window --example view_human -- --play assets/humans/dressed-walk.human.json assets/packs
```

- W, A, S and D, or the arrows, move. Shift runs and Space jumps.
- Tab swaps the player and the NPC. Each one keeps its own clock, motion and pose.
- E equips or unequips a prop in the right hand of the player.
- C changes the outfit of the player while it moves. The NPC is not rebuilt.
- F plays the sword attack of the player.

The headless probe runs the same path without a window. With a package folder it also checks the result:

```sh
cargo run --locked -p bevy_human --no-default-features --features animation --example minimal_host -- assets/packs
```

It checks that both props are in the right hands, that the outfit change keeps the rig compatible and the NPC
generation, that the walk phase does not jump, and that both clocks tick.

Both actors go through the same code, in `crates/bevy_human/examples/support/game.rs`:

- `steer_player` in `view_human.rs` reads the keyboard. `steer_npcs` runs the NPC script.
- `move_actors` calls `drive` for every actor. `drive` writes `HumanMotion` and moves the root. The game moves
  the root, not the plugin.
- `equip` and `unequip` hold an item with a `HumanSocket` in the right hand, and `change_outfit` edits a copy of the
  recipe and inserts a new `HumanRequest`.

The code finds joints only through `JointRole::RightHand` with `HumanJointRoles::get` and through `HumanSocket`.
It never reads the children of the root, a joint by index or a joint by name.

### Teleports

Insert `HumanSimulationReset` on the root when the game teleports it or replaces its pose abruptly.
The plugin takes the marker once, and the moving hair and garments start again from the current pose.
A seek, another clip, a new build, a root that moves more than 1 m and one that turns more than 75 degrees
in one frame do the same.

### Soft parts of the body

Flesh follows the bone under it a little late, and settles when the bone stops. In a walk, a stop, a landing and a dance
this makes a body look alive. `HumanPlugin` moves the belly, the chest, the seat, the thighs, the upper arms, the cheeks and the
flesh under the chin of every adult with the UAL1 rig. No feature is necessary, and `cpu_full` and `gpu4` both work.

It is on by default, and subtle. How far a part goes comes from the body: the belly of a heavy human swings by 6 mm in
a walk and by 15 mm in a landing, and no part of a lean body moves by a millimeter. Set `physics.jelly.strength` in the recipe, from `0` for
none over `1` to `2`, or change it on the root:

```rust,ignore
commands.entity(root).insert(HumanJelly { strength: 0.5 });
commands.entity(root).remove::<HumanJelly>();
```

- Each part has a joint of its own, such as `soft_belly`, under the joint that carries it. The plugin owns
  the transforms of these joints. They change the shape of no pose while they rest, so an exported file has the same shape.
- The clothes over a part go with it, and moving [hair](#moving-hair) and [garments](#moving-garments) see it.
- Gravity pulls at a part when the body leans or lies.
- The result hardly depends on the frame rate. A pause freezes it. A seek, another clip, a teleport and
  `HumanSimulationReset` throw nothing about.
- The parts move at the detail level L0 while the human is visible. This takes a few microseconds of CPU time for a human,
  and no pass on the GPU.

### Moving hair

Enable the `hair-motion` feature. `HumanPlugin` then moves the scalp hair of each recipe with
`hair.motion`. No other plugin or feature is necessary, and `cpu_full` and `gpu4` both work.

```rust,ignore
use bevy_human::prelude::*;

app.add_plugins(HumanPlugin).insert_resource(HumanWind(Vec3::new(3.0, 0.0, 0.0)));
// Move the hair of a recipe that does not ask for it, and stop it again.
commands.entity(root).insert(HumanHairMotion::default());
commands.entity(root).remove::<HumanHairMotion>();
```

- The hair moves at the detail level L0 while it is visible. At a reduced level, on a hidden
  human and with a hidden `HumanPart::Hair` the solver releases its memory. It starts from the
  current pose when the hair comes back.
- The solver uses the clock of the actor: `HumanClock` for a game actor, else `Time`. A pause
  freezes the hair. A seek, another clip, another root-motion policy, a teleport and
  `HumanSimulationReset` start it again from the current pose. A change of the tint or the gray
  of the hair does not disturb it.
- The hair lies on the shoulders and on the garments, also where these [move](#moving-garments). It
  applies no force to them.
- `HumanWind` is the velocity of the air in meters per second in world space. The solver adds
  the changes of a natural wind.
- The root can turn, move and have one scale on all axes.
- The solver counts against `HumanResourceLimits::mesh_bytes`.

Read `HumanHairMotionStatus` on the root:

| Status | Meaning |
| --- | --- |
| `Inactive` | There is no hair to move now: the human is not ready, has no hair, is hidden or is at a reduced detail level. |
| `Pending` | A task prepares the hair. It follows the skin meanwhile. |
| `Simulated { steps, resets }` | The hair moves. The first start counts as a reset. |
| `Skinned(reason)` | The solver cannot move this hair. The same hair follows the skin. |

`Skinned` names an app without a renderer, a device without compute shaders, a memory limit, a
root with different scales, and an error of the solver. A solver that waits for memory begins when
the limit allows it. To retry after an error, remove the marker and add it again.

Give the hair another surface that a solver of the host moves with
`bevy_human_hair::motion::HairLiveSurfaces`, before the set `HairMotionSystems` in `RenderGraph`.

### Moving garments

Enable the `cloth-motion` feature. `HumanPlugin` then moves the skirts, coats, cloaks and straps of each
recipe that asks for it. No other plugin or feature is necessary, and `cpu_full` and `gpu4` both work.

```json
{ "physics": { "cloth": { "enabled": true } } }
```

```rust,ignore
use bevy_human::prelude::*;

app.add_plugins(HumanPlugin).insert_resource(HumanWind(Vec3::new(3.0, 0.0, 0.0)));
// Move the garments of a recipe that does not ask for it, and stop them again.
commands.entity(root).insert(HumanClothMotion);
commands.entity(root).remove::<HumanClothMotion>();
```

- A garment moves where its package has [free cloth](package-format.md). The rest of it follows the skin.
- All moving garments of an actor have one solver. They touch each other, the body with the clothes that
  do not move, and a floor at the height of the root. The order of the layers in the package stays.
- A garment keeps the shape that its maker gave it while the actor stands. Cloth that lies on an arm in the
  rest pose falls when the arm goes down.
- No picture shows a start. In the frame of a start the solver brings the body from its rest pose into the pose of the
  frame, and lets the cloth fall until it hangs still. So a human appears with clothes that hang, also
  from the disk, in new clothes, and back from a reduced detail level.
- A start takes much of one frame on the GPU, so one human with moving garments appears in a frame, and the others of a group
  follow in the next ones.
- The shaders of the solver compile from the first frame of the app on. The simple form never waits for them: if they are not
  ready, its garments follow the skin. The complete form waits for up to 5 seconds, and the simple form stays in view
  meanwhile. After that the human appears without moving garments.
- The garments move at the detail level L0 while they are visible. At a reduced level and on a hidden
  human the solver releases its memory. It starts from the current pose when the garments come back.
- The solver uses the clock of the actor, as the hair does. It makes 120 steps in a second at any frame rate.
  A pause freezes the garments, and a teleport takes them along as they hang. A seek, another clip, another root-motion
  policy and `HumanSimulationReset` start them again.
- `HumanWind` moves the garments and the hair.
- The root can turn, move and have one scale on all axes.
- The solver counts against `HumanResourceLimits::mesh_bytes`.

Three things are left for a later release:

- At a reduced detail level the garments follow the skin in the shape that their maker gave them. When a human comes near enough for L0
  they hang, so their shape changes in one picture.
- In new clothes the folds of what the human keeps on lie one or two centimeters elsewhere, also in one picture.
- Moving hair has no such rest: it starts from its groomed shape, in view, when the complete human appears.

`HumanClothMotionStatus` on the root has the states of `HumanHairMotionStatus`: see [moving hair](#moving-hair). It is
`Pending` in the first frame of a human, whose garments hang already. After you insert `HumanClothMotion` yourself, a task prepares the
garments, and they follow the skin meanwhile.
For the cost, see [performance](performance.md).

## 6. Use an exported file as an alternative

If your game needs fixed characters only, export them one time and load them as ordinary glTF files.
The game then does not need `bevy_human` or the packages at run time.

```sh
human_tool export-glb guard.human.json --package-root assets/packs --all-clips --output guard.glb
```

See [build outputs and conversion](exports.md).

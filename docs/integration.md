# Integration into a Bevy game

This page shows how to add generated humans to a game that uses Bevy 0.20.

## 1. Dependency

```toml
[dependencies]
bevy_human = "0.3.0"
```

`bevy_human` uses the `bevy` and `glam` versions of your game: Bevy `0.20.1` or later in the `0.20` series, glam `0.33`.
It needs Rust 1.97.1 or later and builds on stable and nightly toolchains. The code has no `unsafe`.

| Feature | Default | Function |
| --- | --- | --- |
| `render` | yes | Meshes, materials, textures, and skins. A server can disable it and keep the joints. |
| `ips` | yes | Paints the face parts and the skin with the Infinite Props runtime. The runtime is C++ with the MPL-2.0 license, and Cargo compiles it with the C++ compiler of your system. Without this feature, your game supplies the painter. See [face parts](face.md#build-conditions). |
| `animation` | no | Enables `bevy/bevy_animation`. Clip playback of the plugin does not need it. |
| `debug` | no | Enables `bevy/bevy_gizmos`. |

The plugin adds the Bevy features that it needs. Your game selects the window and renderer features.

## 2. Asset packages

The plugin reads native packages from a folder on disk. The folder is not a Bevy asset source.
Make the packages one time with `scripts/setup-packs.sh` (see the [README](../README.md#quick-start)),
and copy or link the result into your game:

```text
<game>/assets/packs/mh2.core/4f00e666-hm08-v2/manifest.human.pack.json
<game>/assets/packs/human.wardrobe/system-20240414-hm08-v3/manifest.human.pack.json
<game>/assets/packs/ual.core/desktop-ual1-v2/manifest.human.pack.json
```

The three packages use 126 MB. Ship them with the game. Their data is CC0 1.0; each package has a `notices` folder.

```rust,ignore
app.add_plugins(HumanPlugin)
    .insert_resource(HumanPackageRegistry::from_package_root("assets/packs")?);
```

Add `HumanPlugin` after the Bevy `AssetPlugin` (it is part of `DefaultPlugins`).
`from_package_root` reads and checks all manifests one time. It is a blocking call; do it at startup.
Use `from_manifests` to select the packages explicitly.

## 3. Recipes

A recipe is a JSON file with the extension `.human.json`. It names the packages, the body shape,
the clothes, the face parts, the skin, the rig, and an optional clip. The `face` section gives each human its own eyes,
eyelashes, eyebrows, teeth, and tongue from a seed; see [face parts](face.md). The `skin` section gives each human
its own painted skin: a tone, freckles, moles, blush, and age marks; see [painted skin](skin.md).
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
and a frame costs only the joint transforms. `cpu_full` keeps all weights and writes the meshes on the CPU each frame;
use it for close views of a few humans. See [performance](performance.md).

## 4. The entity that you get

The entity with `HumanRequest` is the root. The plugin builds the human on a task and adds children:
one mesh entity for each surface (`HumanPart`) and one entity for each joint (`HumanJoint`).

| Component on the root | Function |
| --- | --- |
| `HumanBuildState` | `Pending`, `Loading`, `Building`, `Ready`, or `Failed`. |
| `HumanActive` | The generation that is shown, with bounds and counts. |
| `HumanSkeleton` | Joint entities and names. The first 65 joints are the UAL1 joints. |
| `HumanAnimation` | Clip playback. Present when the human plays a clip. |
| `HumanRootMotion` | Root displacement of the last frame for the `extract` policy. |
| `HumanDiagnostics` | Errors and warnings of the latest request. |
| `HumanInspection` | The generated data: rest geometry, fitted rig, weights. |

The messages `HumanReady` and `HumanFailed` report each result.
The human stands on the origin of the root, in meters, with `+Y` up, and faces `+Z`.
Move, rotate, or parent the root as an ordinary entity. Despawn the root to remove the human.
To change the body or the clothes, insert a new `HumanRequest` on the same root.
The previous human stays visible until the new one is ready. If the build fails, the previous human stays.

A new skin takes about a second of CPU time to paint (see [performance](performance.md)). The registry keeps the
skins of the most recent humans (128 MiB, four skins), so a new request with the same skin values does not paint again:
for example new clothes or a new clip. To keep more skins, or none:

```rust,ignore
let registry = HumanPackageRegistry::from_package_root("assets/packs")?.with_skin_memory(256 * 1024 * 1024);
```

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

A rebuild makes new joint entities. Run such a system again when `HumanSkeleton` changes.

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
Call it when the clip changes, not each frame.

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
| `extract` | The root joint stays and `HumanRootMotion::delta` has the displacement of the frame. Apply it to the root entity or to your character controller. |

The plugin does not blend clips. For blending, ragdolls, or inverse kinematics, your game can write the
`Transform` of the joint entities after `HumanPlaybackSet::Animation`, or remove `HumanAnimation` and
drive the joints itself. The joint names and order are those of the UAL1 skeleton, so clips and tools
made for that skeleton apply.

## 6. Use an exported file as an alternative

If your game needs fixed characters only, export them one time and load them as ordinary glTF files.
The game then does not need `bevy_human` or the packages at run time.

```sh
human_tool export-glb guard.human.json --package-root assets/packs --all-clips --output guard.glb
```

See [build outputs and conversion](exports.md).

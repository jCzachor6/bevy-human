# Integration into a Bevy game

This page shows how to add generated humans to a game that uses Bevy 0.20.

## 1. Dependency

The following example uses the published crate. For Jelly and the `physics` section,
use the [local source dependency](#optional-jelly-simulation).

```toml
[dependencies]
bevy_human = "0.4.0"
```

`bevy_human` uses the `bevy` and `glam` versions of your game: Bevy `0.20.1` or later in the `0.20` series, glam `0.33`.
It needs Rust 1.97.1 or later and builds on stable and nightly toolchains. The code has no `unsafe`.

| Feature | Default | Function |
| --- | --- | --- |
| `render` | yes | Meshes, materials, textures, and skins. A server can disable it and keep the joints. |
| `ips` | yes | Paints the face parts and the skin with the Infinite Props runtime. The runtime is C++ with the MPL-2.0 license, and Cargo compiles it with the C++ compiler of your system. Without this feature, your game supplies the painter. See [face parts](face.md#build-conditions). |
| `animation` | no | Enables `bevy/bevy_animation`. Clip playback of the plugin does not need it. |
| `tinynedo` | no | Enables GPU simulation of hm08 Jelly and the casual-suit shirt. Includes `render`. |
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

### Optional shirt simulation

Enable the `tinynedo` feature in the dependency from section 1. The crate includes the tinyNeDO v3 shaders and model weights.

```toml
[dependencies]
bevy_human = { version = "0.4.0", features = ["tinynedo"] }
```

Add the cloth plugin after `DefaultPlugins` and `HumanPlugin`. Add the marker to each human that needs cloth.

```rust,ignore
use bevy_human::prelude::*;

app.add_plugins((HumanPlugin, HumanClothPlugin));
commands.spawn((HumanRequest::from_recipe(recipe), HumanCloth));
```

Use the `casual-suit` from wardrobe revision `system-20240414-hm08-v3`, the UAL1 rig, `cpu_full` skinning, and a world scale of 1. The bottom 45% of the fitted shirt can move. The upper shirt and sleeves follow the skeleton. The trousers and two capsules on the pelvis and lower torso provide moving contact surfaces. See the [walking recipe](../assets/humans/dressed-walk.human.json).

Check the hem during fast movements. A raised thigh can pass through the shirt during a sprint.

Each human has an independent tinyNeDO v3 solver. The contact calculation uses all 810 logical shirt vertices and all 886 trouser vertices. The network uses the free vertices and one ring of adjacent pinned vertices. In the walking recipe, this gives 238 free vertices and 40 pins. The renderer maps the result back to each copy of a vertex at a UV seam.

The device uses FP16 weights when available and FP32 weights otherwise. The solver runs five iterations per 1/300 s step in world space. A pause freezes the cloth. A seek, clip change, root-motion policy change, or successful reload starts it from the current pose. A frame that needs more than eight steps also starts it from the current pose.

Read `HumanClothStatus` on the root. `Waiting` means that the human or the GPU mesh is not ready. `Simulating` gives the step and reset counts. `Skinned` gives the reason the renderer uses the skinned outfit. A host without a renderer can keep the plugin installed. To retry after a GPU error, submit the request again.

The game selects which shirts to simulate. For a distant human, remove the marker. Add the marker again when the human approaches the camera. The solver starts from the current pose. Use different distances for these two changes to prevent frequent switches.

```rust,ignore
// When the human leaves the near range
commands.entity(root).remove::<HumanCloth>();
// When the human enters the near range again
commands.entity(root).insert(HumanCloth);
```

For a marked human in the supported outfit, the CPU transforms the fitted body tangents with the joints. It makes them perpendicular to the posed normals and keeps the original sign at UV seams. This saves the cost of a new MikkTSpace calculation for the body at each pose. Clothing keeps its own tangent calculation. When you remove the marker, the plugin clears the status and releases the solver. Unmarked humans use the standard skinning path.

### Optional Jelly simulation

Use the `0.5.0` workspace with the `tinynedo` feature. For local development, set the path to your copy.

```toml
[dependencies]
bevy_human = { path = "../bevy-human/crates/bevy_human", features = ["tinynedo"] }
```

Add the plugins after `DefaultPlugins`. They share one set of systems. Each human has its own solver.

```rust,ignore
use bevy_human::prelude::*;

app.add_plugins((HumanPlugin, HumanSoftBodyPlugin, HumanClothPlugin));
commands.spawn(HumanRequest::from_recipe(recipe));
```

Set the switches in the recipe. For a human without the suit, omit `cloth` or set its switch to `false`.
Both switches default to `false`.

```json
{
  "physics": {
    "breasts": { "enabled": true, "stiffness": 1.0, "damping": 1.0 },
    "cloth": { "enabled": true }
  }
}
```

- Use the adult hm08 body (`mh2.core` revision `4f00e666-hm08-v2`, `age` at least `0.5`) without a proxy.
  Use UAL1, `cpu_full` skinning, and a world scale of 1.
- The solver fits two tetrahedral volumes to the body. The shape sets the mass distribution.
  The firmness sets the elastic modulus. Use `stiffness` to change resistance to deformation.
  Increase `damping` to reduce oscillation. Both multipliers accept 0.5 to 2.0 and default to 1.0.
- With both switches on, use the v3 casual-suit from the preceding section. The front panel can move.
  The fit targets a 3 mm gap. The skin under the shirt participates in contact even where the garment hides it.
  The shirt can compress the body and the body can push the shirt. Inspect folds during fast movements.
  Contact does not guarantee a gap at all times. Other outfits do not have this coupling.
- The renderer updates the GPU vertices, normals, and available tangents. CPU meshes and exports keep their skinned shape.
  The solver uses eight iterations per 1/300 s step. It resets after a seek, a change of clip or root motion,
  a successful reload, a frame that needs more than 16 steps, or an abrupt displacement of the chest.
  Pause stops the solver.

To override the recipe, put `HumanSoftBody { stiffness: 1.0, damping: 1.0 }` or `HumanCloth` on the root
with the request. To stop one simulation, remove its component. The solver starts again in the remaining mode.
Read `HumanSoftBodyStatus` on the root. This is the same component as `HumanClothStatus`.
On failure, `Skinned` gives the reason. Without the feature or a physics plugin, the mesh uses ordinary skinning.

See the [mannequin](../assets/humans/jelly-mannequin.human.json) and
[casual-suit](../assets/humans/jelly-casual-suit.human.json) examples.

## 6. Use an exported file as an alternative

If your game needs fixed characters only, export them one time and load them as ordinary glTF files.
The game then does not need `bevy_human` or the packages at run time.

```sh
human_tool export-glb guard.human.json --package-root assets/packs --all-clips --output guard.glb
```

See [build outputs and conversion](exports.md).

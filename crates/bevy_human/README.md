# bevy_human

A Bevy plugin that generates humans at run time from a JSON recipe: body shape, clothes, hair,
materials, a fitted 65-joint rig, and animation clips of the Universal Animation Library.
The generator is original Rust code. It uses MakeHuman II `hm08` asset data from the asset packages.
The plugin builds the eyes, the eyelashes, the eyebrows, the teeth, and the tongue itself, and paints them
and the skin of the body from a seed.

| `bevy_human` | Bevy |
| --- | --- |
| 0.6 | 0.20.1 or later in 0.20 |
| 0.5 | 0.20 |
| 0.4 | 0.20 |
| 0.3 | 0.20 |
| 0.2 | 0.20 |
| 0.1 | 0.20 |

## Quick start

Use Rust 1.97.1 or later and Bevy 0.20.1. The window examples need a GPU for rendering
and a C++ compiler for the built-in painter. The server needs neither. For the 0.6.0 source
build, clone the repository or run the Cargo commands in your existing checkout.

```sh
git clone https://github.com/jCzachor6/bevy-human
cd bevy-human
cargo run --locked -p bevy_human --features example-window --example starter -- assets/packs
```

A dressed player walks in a circle with a baton in the right hand. Hold **Shift** to run.
Hold **Space** to stand. Press **C** to change the tunic material while the player moves.

```sh
cargo run --locked -p bevy_human --features example-window --example crowd -- assets/packs
cargo run --locked -p bevy_human --no-default-features --example server -- assets/packs
```

- In the crowd, press **Down** to move back and **Up** to move closer.
  The window title shows the number of actors at each active detail level.
- The server steps the player 60 times and restores the saved actor in a second world.
  It prints the tick and the distance along the Z axis, then exits.

All three [examples](https://github.com/jCzachor6/bevy-human/tree/main/crates/bevy_human/examples) include the same [walking recipe](https://github.com/jCzachor6/bevy-human/blob/main/crates/bevy_human/examples/common/walker.human.json).
They read only the package folder from disk. The source tree has the packages in `assets/packs`.
The crate includes the examples and recipe. It does not include the packages.

### Use the examples in a game

Follow [Run outside the repository](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md#run-outside-the-repository) to copy the
examples and their Cargo manifest into an empty folder. For a published crate, get the matching
`bevy-human-packs-<version>.zip` and its SHA-256 file from the
[release](https://github.com/jCzachor6/bevy-human/releases). Check the digest and extract the ZIP
into the game’s `assets` folder. This puts the manifests below `assets/packs`. Keep `LICENSE-ASSETS.md`
and the package notices. The packages use CC0 1.0 and include animations from the
[Universal Animation Library](https://quaternius.com).

Use these dependencies for a windowed game.

```toml
[dependencies]
bevy = "0.20.1"
bevy_human = "=0.6.0"
```

Add `HumanPlugin` and then `HumanGamePlugin` after the Bevy plugins.
Install a `HumanPackageRegistry` and spawn a `HumanRequest` with `HumanCharacter::player()` and
`HumanMotionSet::ual()`. The game moves the root and supplies the same velocity to `HumanMotion`.
See [the starter systems](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md#move-and-equip-the-player) and
[the migration guide](https://github.com/jCzachor6/bevy-human/blob/main/docs/exports.md#upgrade-to-06).

### Eye contact and blinking

Add `HumanFaceMotion` to a rigged root with the hm08 face controls. The component is optional.
Choose a different seed for each actor if you need repeatable blinks.

```rust
use bevy::prelude::*;
use bevy_human::prelude::*;

fn look_at_player(mut commands: Commands, actor: Entity, position: Vec3) {
    commands.entity(actor).insert(HumanFaceMotion {
        target: Some(position),
        seed: Some(23),
        ..default()
    });
}
```

Update `target` with the world position of the point to follow. Set it to `None` to release
the gaze smoothly. Set `blink` to `false` for eye contact alone. Remove the component to
restore the authored face. The plugin skips automatic motion on hidden actors and at L2 and L3.
See the [face guide](https://github.com/jCzachor6/bevy-human/blob/main/docs/face.md#eye-contact-and-blinking).

## Features

| Feature | Default | Function |
| --- | --- | --- |
| `render` | yes | Meshes, materials, textures, and skins. Without it the plugin makes only the data and the joints. |
| `ips` | yes | Paints the face parts and the skin with the Infinite Props runtime (C++, MPL-2.0; Cargo compiles it with the C++ compiler of your system). For a client without `ips`, register a painter with `bevy_human::human_face::set_painter`. A server with rendering disabled needs no painter. |
| `animation` | no | Enables `bevy/bevy_animation` for hosts that need it. Clip playback of the plugin does not need it. |
| `tinynedo` | no | Adds `HumanSoftBodyPlugin` for hm08 Jelly, `HumanClothPlugin` for the tunic, and `HumanHairPlugin` for hair. Enables `render`. |
| `material-maps` | no | Shows the specular reflection, the clear coat, the light through thin parts, and the direction of the hair highlights from the painted material maps. Enables four texture features of the Bevy PBR shader, which add textures to each `StandardMaterial`. Without it, only the roughness and the ambient occlusion of the maps show. Enables `render`. |
| `example-window` | no | Adds `render`, window and input support for `starter`, `crowd` and `view_human`. Keep the defaults for the built-in painter. |
| `example-gltf` | no | Adds `render` and the Bevy glTF loader for `load_export`. |
| `debug` | no | Enables `bevy/bevy_gizmos`. |

### Jelly

Add `HumanSoftBodyPlugin` after `DefaultPlugins` and `HumanPlugin`. Set `physics.breasts.enabled`
in the recipe or put `HumanSoftBody::default()` on the root. Use an adult hm08 body, the UAL1 rig,
`cpu_full` skinning, and unit scale. For two-way contact, add the tunic and set
`physics.cloth.enabled`. Read `HumanSoftBodyStatus` for the state of the shared solver.

### Hair

Add `HumanHairPlugin` after `HumanPlugin`. Use hm08 with the UAL1 rig, `cpu_full` skinning, and unit scale.
Select one of the five `assets/humans/hair-*.human.json` recipes. Set `physics.hair.enabled` to `true`
or put `HumanHair::default()` on the root. Read `HumanHairStatus` to check the simulation.
Set `HumanHairWind` to the air velocity in world metres per second.
Long hair follows the current body and shirt surfaces. Hair does not move the body or shirt.
The renderer applies the hair material also when simulation is off.

## More

- [Repository and full documentation](https://github.com/jCzachor6/bevy-human)
- [Shirt simulation with tinyNeDO](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md#optional-shirt-simulation)
- [Jelly simulation](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md#optional-jelly-simulation)
  and [hair simulation](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md#optional-hair-simulation)
- [Face parts](https://github.com/jCzachor6/bevy-human/blob/main/docs/face.md): the `face` section of a recipe, its seeds and inputs
- [Painted skin](https://github.com/jCzachor6/bevy-human/blob/main/docs/skin.md): the `skin` section of a recipe, its layers, seeds and inputs
- [Recipe schema](https://github.com/jCzachor6/bevy-human/blob/main/schemas/human.schema.json) and
  [semantic contract](https://github.com/jCzachor6/bevy-human/blob/main/schemas/human.contract.md)
- [Example recipes](https://github.com/jCzachor6/bevy-human/tree/main/assets/humans)
- `human_tool`: the command line tool that imports packages, validates recipes, and writes GLB files.
- `human_preview`: a preview window with reload and animation controls.

## License

The Bevy plugin code has the MIT license. The tinyNeDO shaders and pretrained weights use the Apache License, Version 2.0. See the [cloth source and notices](https://github.com/jCzachor6/bevy-human/blob/main/crates/bevy_human/src/cloth/upstream/README.md).
The default feature `ips` links the Infinite Props runtime, which has the MPL-2.0 license.
The packages of the quick start declare CC0 1.0 for their data.

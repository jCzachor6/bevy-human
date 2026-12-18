# bevy_human

A Bevy plugin that generates humans at run time from a JSON recipe: body shape, clothes, hair,
materials, a fitted 65-joint rig, and animation clips of the Universal Animation Library.
The generator is original Rust code. It uses MakeHuman II `hm08` asset data, which you import offline.
The plugin builds the eyes, the eyelashes, the eyebrows, the teeth, and the tongue itself, and paints them
and the skin of the body from a seed.

| `bevy_human` | Bevy |
| --- | --- |
| 0.5 | 0.20 |
| 0.4 | 0.20 |
| 0.3 | 0.20 |
| 0.2 | 0.20 |
| 0.1 | 0.20 |

## Quick start

### 1. Get the asset packages

The repository holds the body, wardrobe, hair, and animation packages in `assets/packs`.
The crates do not include these packages. The build needs a C++ compiler for the default feature `ips`.

```sh
git clone https://github.com/jCzachor6/bevy-human
cd bevy-human
```

The packages are CC0 1.0; see [asset licenses](https://github.com/jCzachor6/bevy-human/blob/main/assets/LICENSE-ASSETS.md).
The animation package is made from the Universal Animation Library of [Quaternius](https://quaternius.com).
A crate from crates.io has no packages. Download `bevy-human-packs-<version>.zip` of the same version from the
[releases](https://github.com/jCzachor6/bevy-human/releases) and extract it into the `assets` folder of your game:
the packages are then in `assets/packs`. The `.sha256` file next to the ZIP gives its SHA-256 digest.

### 2. See a human

```sh
cargo run --release -p bevy_human --example view_human -- assets/humans/dressed-walk.human.json assets/packs
```

To play the same recipe as a player and an NPC in a small scene, add `--play`. Tab swaps the two, E equips a prop, C changes the outfit and F attacks:

```sh
cargo run --release -p bevy_human --example view_human -- --play assets/humans/dressed-walk.human.json assets/packs
```

### 3. Use the plugin in your game

For the shirt, Jelly, and hair simulation, enable the `tinynedo` feature. See [features](#features).

```toml
[dependencies]
bevy = "0.20.1"
bevy_human = "0.5.0"
```

```rust,no_run
use bevy::prelude::*;
use bevy_human::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, HumanPlugin))
        // Read the package folder one time. The path is relative to the working directory.
        .insert_resource(HumanPackageRegistry::from_package_root("assets/packs").unwrap())
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    // `assets/humans/dressed-walk.human.json` in the Bevy asset folder.
    commands.spawn((
        HumanRequest::from_asset(assets.load("humans/dressed-walk.human.json")),
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
}
```

The human is a child hierarchy of the entity with `HumanRequest`. It stands on the origin of that entity,
uses meters, has `+Y` up, and faces `+Z`. Move the entity to move the human.
`HumanReady` and `HumanFailed` messages report the result. Replace the `HumanRequest` to rebuild the human;
the previous human stays until the new one is ready.
See [integration](https://github.com/jCzachor6/bevy-human/blob/main/docs/integration.md) for animation control, root motion, and feature flags.

## Features

| Feature | Default | Function |
| --- | --- | --- |
| `render` | yes | Meshes, materials, textures, and skins. Without it the plugin makes only the data and the joints. |
| `ips` | yes | Paints the face parts and the skin with the Infinite Props runtime (C++, MPL-2.0; Cargo compiles it with the C++ compiler of your system). Without it, give a painter to `bevy_human::human_face::set_painter`. |
| `animation` | no | Enables `bevy/bevy_animation` for hosts that need it. Clip playback of the plugin does not need it. |
| `tinynedo` | no | Adds `HumanSoftBodyPlugin` for hm08 Jelly, `HumanClothPlugin` for the tunic, and `HumanHairPlugin` for hair. Enables `render`. |
| `material-maps` | no | Shows the specular reflection, the clear coat, the light through thin parts, and the direction of the hair highlights from the painted material maps. Enables four texture features of the Bevy PBR shader, which add textures to each `StandardMaterial`. Without it, only the roughness and the ambient occlusion of the maps show. Enables `render`. |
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
- [Shirt simulation with tinyNeDO](https://github.com/jCzachor6/bevy-human/blob/v0.5.0/docs/integration.md#optional-shirt-simulation)
- [Jelly simulation](https://github.com/jCzachor6/bevy-human/blob/v0.5.0/docs/integration.md#optional-jelly-simulation)
  and [hair simulation](https://github.com/jCzachor6/bevy-human/blob/v0.5.0/docs/integration.md#optional-hair-simulation)
- [Face parts](https://github.com/jCzachor6/bevy-human/blob/main/docs/face.md): the `face` section of a recipe, its seeds and inputs
- [Painted skin](https://github.com/jCzachor6/bevy-human/blob/main/docs/skin.md): the `skin` section of a recipe, its layers, seeds and inputs
- [Recipe schema](https://github.com/jCzachor6/bevy-human/blob/main/schemas/human.schema.json) and
  [semantic contract](https://github.com/jCzachor6/bevy-human/blob/main/schemas/human.contract.md)
- [Example recipes](https://github.com/jCzachor6/bevy-human/tree/main/assets/humans)
- `human_tool`: the command line tool that imports packages, validates recipes, and writes GLB files.
- `human_preview`: a preview window with reload and animation controls.

## License

The Bevy plugin code has the MIT license. The tinyNeDO shaders and pretrained weights use the Apache License, Version 2.0. See the [cloth source and notices](https://github.com/jCzachor6/bevy-human/blob/v0.5.0/crates/bevy_human/src/cloth/upstream/README.md).
The default feature `ips` links the Infinite Props runtime, which has the MPL-2.0 license.
The packages of the quick start declare CC0 1.0 for their data.

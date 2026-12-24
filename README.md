# Bevy Human

**Realistic, dressed, animated humans for [Bevy](https://bevy.org), made by code.** One JSON recipe gives a person:
body, face, skin, hair, beard, makeup, clothes and motion. No modelling program, no texture files, no downloads at run time.

![Twelve people of the cast in a courtyard at dusk](docs/images/cast.jpg)

| | | |
| --- | --- | --- |
| ![Ilse, a herbalist](docs/images/ilse.jpg) | ![Mei, a noblewoman](docs/images/mei.jpg) | ![Rafael, a hunter](docs/images/rafael.jpg) |
| ![Runa, a traveller](docs/images/runa.jpg) | ![Osric, a veteran](docs/images/osric.jpg) | ![Leila, a noblewoman](docs/images/leila.jpg) |

Every picture on this page was rendered with Bevy by `human_stage`, a tool of this repository. The people are not real.

[![A couple dances in a courtyard](docs/images/dance.webp)](https://github.com/jCzachor6/bevy-human/releases/tag/v1.0.0)

## What you get

- **Bodies and faces.** Age, weight, muscle, origin and many single measures on the MakeHuman base, and
  [a cast of twelve people](docs/bodies.md#the-cast) to start from.
- **Skin.** Pores, freckles, moles, stubble, dirt, the lines of an expression, and light that travels in the tissue.
  [Makeup](docs/makeup.md) from natural to evening.
- **Hair and beards.** [Seven hairstyles and six beards](docs/hair.md), any colour and amount of gray. They move on the GPU.
- **Clothes.** [63 garments for eleven outfits](docs/wardrobe.md), with dyes, wear and dirt. Skirts, coats and cloaks move.
- **Motion.** 120 clips of the Universal Animation Library, relaxed stands and a [dance for two](docs/poses-and-animation.md)
  whose hands meet, facial expressions, blinks, gaze, and soft parts of the body that follow a movement a little late.
- **Made for games.** A simple human stands in the world at once, and its [details arrive while the game runs](docs/integration.md#a-human-appears-at-once).
  Detail levels for crowds, shared meshes and images, a cache on the disk, sockets for items, a server without a renderer.
- **Export.** Rigged [GLB files](docs/exports.md) with clips, under CC0.

## Quick start

You need Rust 1.97.1 or later, a GPU, and a C++ compiler for the painter.

```sh
git clone https://github.com/jCzachor6/bevy-human
cd bevy-human
cargo run --release --locked -p bevy_human --features example-window --example starter -- assets/packs
```

A dressed player walks in a circle with a baton in the hand. Hold **Shift** to run and **Space** to stand.
Press **C** to dye the jerkin while the player moves.

### In your game

```toml
[dependencies]
bevy = "0.20.1"
bevy_human = "1.0.0"
```

1. Get `bevy-human-packs-1.0.0.zip` from the [release](https://github.com/jCzachor6/bevy-human/releases) and unpack it into the
   `assets` folder of the game. The crates do not contain the packages.
2. Add `HumanPlugin` after the Bevy plugins, and `HumanGamePlugin` for players and other characters.
3. Insert a `HumanPackageRegistry` and spawn a `HumanRequest`.

The [starter](crates/bevy_human/examples/starter.rs) shows all of it in one file, and [Integration](docs/integration.md) explains each part.

## A person is a recipe

```json
{
  "body": { "gender": 0.0, "age": 0.53, "muscle": 0.5, "weight": 0.45 },
  "hair": { "style": "loose_waves", "tint": "#7a2f16" },
  "makeup": { "eyeliner": {}, "eyeshadow": {} },
  "attachments": [
    { "slot": "clothes", "asset": "human.wardrobe/clothes/wool-dress", "inputs": { "primary": "#26345c" } }
  ]
}
```

This is a part of one. Complete recipes are in [`assets/humans`](assets/humans), the people of the pictures in
[`assets/humans/cast`](assets/humans/cast). Look at one, change it, and look again:

```sh
cargo run --release --locked -p human_preview --features hair-motion,cloth-motion -- \
  --human assets/humans/cast/ilse.human.json --package-root assets/packs --watch
```

## Skills for Claude Code

[`assets/skills`](assets/skills) has four skills that teach Claude to use this project:

| Skill | For |
| --- | --- |
| [`bevy-human-integrate`](assets/skills/bevy-human-integrate/SKILL.md) | Humans in a Bevy app: features, packages, players, crowds, servers |
| [`bevy-human-bodies-and-faces`](assets/skills/bevy-human-bodies-and-faces/SKILL.md) | Bodies, faces, skin, makeup and animation |
| [`bevy-human-hair`](assets/skills/bevy-human-hair/SKILL.md) | Hairstyles and beards, also new ones |
| [`bevy-human-clothes`](assets/skills/bevy-human-clothes/SKILL.md) | Outfits from the wardrobe, and new garments |

Copy a folder to `.claude/skills` of your project.

## Documentation

| Topic | |
| --- | --- |
| [Integration](docs/integration.md) | The plugin in a game: requests, motion, sockets, changes of clothes, crowds, servers |
| [Bodies](docs/bodies.md), [faces](docs/face.md), [skin](docs/skin.md), [makeup](docs/makeup.md), [hair](docs/hair.md), [wardrobe](docs/wardrobe.md) | What a recipe can say |
| [Poses and animation](docs/poses-and-animation.md) | Clips, expressions, root motion |
| [Stage](docs/stage.md) | Stills and films like the ones above |
| [Exports](docs/exports.md) | GLB and baked files, and upgrades from earlier releases |
| [Performance](docs/performance.md) | Measured times and memory |
| [Recipe schema](schemas/human.schema.json) and [contract](schemas/human.contract.md) | Every field and its exact meaning |
| [Development](docs/development.md) | The crates, all commands, tests, rules of a release |

## Known limits of 1.0

- The wide smile that shows the teeth does not look natural yet. The small smile, surprise and anger do.
- In strong movement folds can pass through each other, most of all in the red dancing skirt, and some sleeve ends look torn
  above the bracers. [The wardrobe](docs/wardrobe.md) lists what is known for each outfit.
- Long hair in a close-up costs about 2 ms of an Apple M5. Beards shimmer a little with four samples per pixel.

## License

The code has the [MIT license](LICENSE-MIT). The packages in `assets/packs` are CC0 1.0: the MakeHuman II base, the garments and
motions of this project, and the [Universal Animation Library](https://quaternius.com). An exported human is yours without conditions.
See [the terms of the assets](assets/LICENSE-ASSETS.md).

The feature `ips`, on by default, links the [Infinite Props](https://crates.io/crates/infinite_props) runtime, a separate work under the MPL-2.0.

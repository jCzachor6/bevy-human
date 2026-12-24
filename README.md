# Bevy Human

**Realistic, dressed, animated humans for [Bevy](https://bevy.org), made by code.** One JSON recipe gives a person:
body, face, skin, hair, beard, makeup, clothes and motion. No modelling program and no texture files.

[![Amara and Jiro dance in a courtyard at dusk](docs/images/dance.webp)](https://github.com/jCzachor6/bevy-human/releases/tag/v1.0.0)

*Rendered in Bevy. Hair and clothes move on the GPU. Click for the whole film in full quality.*

## Four skills: tell Claude what you want

The easiest way to work with Bevy Human. [`assets/skills`](assets/skills) teaches [Claude Code](https://claude.com/claude-code) this
project; copy the folders into `.claude/skills` of your game and ask in your own words.

| Skill | Ask, for example |
| --- | --- |
| [**bevy-human-integrate**](assets/skills/bevy-human-integrate/SKILL.md) | *"Add a guard who walks around to my Bevy game."* |
| [**bevy-human-bodies-and-faces**](assets/skills/bevy-human-bodies-and-faces/SKILL.md) | *"Make a friendly woman of about forty with freckles."* |
| [**bevy-human-hair**](assets/skills/bevy-human-hair/SKILL.md) | *"Give him a long tied tail and a short gray beard."* |
| [**bevy-human-clothes**](assets/skills/bevy-human-clothes/SKILL.md) | *"Dress her as a traveller, in dark green, without the cloak."* |

## Try it in a minute

You need Rust 1.97.1 or later, a GPU, and a C++ compiler for the painter.

```sh
git clone https://github.com/jCzachor6/bevy-human
cd bevy-human
cargo run --release --locked -p bevy_human --features example-window --example starter -- assets/packs
```

A dressed player walks in a circle. Hold **Shift** to run, **Space** to stand, and press **C** to dye the jerkin while he moves.

## What you get

### Skin and makeup

![Four women in evening makeup and gowns](docs/images/makeup.jpg)

Pores, freckles, moles, stubble, dirt, and light that travels in the tissue. [Makeup](docs/makeup.md) from natural to evening,
matched to the tone of the [skin](docs/skin.md).

### Hair and beards

![Hairstyles and beards](docs/images/hair.jpg)

[Seven hairstyles and six beards](docs/hair.md) in every colour, length and amount of gray. They swing, fall on the shoulders and
answer the wind.

### Clothes

![Eleven outfits of the wardrobe](docs/images/outfits.jpg)

[63 garments for eleven outfits](docs/wardrobe.md), sewn by programs: dye them, wear them out, make them dirty, mix them.

### Faces that live

![Ilse smiles, looks aside, wonders and frowns](docs/images/expressions.webp)

[Expressions](docs/poses-and-animation.md) with the lines of the skin, blinks and gaze, on top of every clip.

### Bodies for everyone

![Eight bodies from slender to heavy, from young to old](docs/images/bodies.jpg)

Age, weight, muscle, height, origin and many single measures. [Soft parts](docs/integration.md#soft-parts-of-the-body) follow a
movement a little late, as they do in life.

### There at once

![A human appears in a simple form, and the details follow](docs/images/appear.webp)

A human [stands in the world after 0.4 seconds](docs/integration.md#a-human-appears-at-once) and has all details after three, while
the game runs. The next time it comes from the disk: complete in a quarter of a second. (Measured on an Apple M5; see
[Performance](docs/performance.md).) Detail levels are there for crowds, and a server needs no renderer.

### And out again

Export any human as a rigged [GLB](docs/exports.md) with its clips, for Blender or another engine, under CC0.

## In your game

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

## Documentation

| Topic | |
| --- | --- |
| [Integration](docs/integration.md) | The plugin in a game: requests, motion, sockets, changes of clothes, crowds, servers |
| [Bodies](docs/bodies.md), [faces](docs/face.md), [skin](docs/skin.md), [makeup](docs/makeup.md), [hair](docs/hair.md), [wardrobe](docs/wardrobe.md) | What a recipe can say |
| [Poses and animation](docs/poses-and-animation.md) | Clips, expressions, root motion |
| [Stage](docs/stage.md) | Stills and films like the ones on this page |
| [Exports](docs/exports.md) | GLB and baked files, and upgrades from earlier releases |
| [Performance](docs/performance.md) | Measured times and memory |
| [Recipe schema](schemas/human.schema.json) and [contract](schemas/human.contract.md) | Every field and its exact meaning |
| [Development](docs/development.md) | The crates, all commands, tests, rules of a release |

### Known limits of 1.0

- The wide smile that shows the teeth does not look natural yet. The small smile does.
- In strong movement folds can pass through each other, most of all in the red dancing skirt, and some sleeve ends look torn
  above the bracers. [The wardrobe](docs/wardrobe.md) lists what is known for each outfit.
- Long hair in a close-up costs about 2 ms of an Apple M5. Beards shimmer a little with four samples per pixel.

## License

The code has the [MIT license](LICENSE-MIT). The packages in `assets/packs` are CC0 1.0: the MakeHuman II base, the garments and
motions of this project, and the [Universal Animation Library](https://quaternius.com).
See [the terms of the assets](assets/LICENSE-ASSETS.md). The feature `ips`, on by default, links the
[Infinite Props](https://crates.io/crates/infinite_props) runtime, a separate work under the MPL-2.0.

## Twelve people for your game

![The twelve people of the cast in a courtyard at dusk](docs/images/cast.jpg)

They are yours: take one as it is, or change a few lines and get somebody new. None of them is a real person.

| | | | |
| :---: | :---: | :---: | :---: |
| ![Ilse](docs/images/ilse.jpg)<br>[Ilse](assets/humans/cast/ilse.human.json) | ![Mei](docs/images/mei.jpg)<br>[Mei](assets/humans/cast/mei.human.json) | ![Amara](docs/images/amara.jpg)<br>[Amara](assets/humans/cast/amara.human.json) | ![Leila](docs/images/leila.jpg)<br>[Leila](assets/humans/cast/leila.human.json) |
| ![Runa](docs/images/runa.jpg)<br>[Runa](assets/humans/cast/runa.human.json) | ![Sybil](docs/images/sybil.jpg)<br>[Sybil](assets/humans/cast/sybil.human.json) | ![Rafael](docs/images/rafael.jpg)<br>[Rafael](assets/humans/cast/rafael.human.json) | ![Kofi](docs/images/kofi.jpg)<br>[Kofi](assets/humans/cast/kofi.human.json) |
| ![Jiro](docs/images/jiro.jpg)<br>[Jiro](assets/humans/cast/jiro.human.json) | ![Osric](docs/images/osric.jpg)<br>[Osric](assets/humans/cast/osric.human.json) | ![Torben](docs/images/torben.jpg)<br>[Torben](assets/humans/cast/torben.human.json) | ![Emrys](docs/images/emrys.jpg)<br>[Emrys](assets/humans/cast/emrys.human.json) |

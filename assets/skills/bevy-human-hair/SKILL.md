---
name: bevy-human-hair
description: Give a person of bevy-human 1.0 hair and a beard, or make a new hairstyle - choose and tune one of seven styles (long loose waves, short crop, braid, high ponytail, coils or afro, low knot at the nape, half-up) and six beards (stubble, short, full, long, moustache, goatee), length, density, curl, natural and dyed colors, gray, a bald or shaved head, hair that swings in motion and in the wind, what it costs - and write a new style as an Infinite Props program (.ips) with its Rust lines, tests and renders. Use it when someone asks for hair, a haircut, ponytail, braid, bun, bob, curls, afro, fringe, a bald man, a beard, a moustache or gray hair on a bevy-human character, wants blond, red or dyed hair, says that the hair looks flat, too red, too thin, stiff or like a helmet, edits "hair" or "beard" in a .human.json, or works in assets/ips/hair or in the crate bevy_human_hair. For the face use bevy-human-bodies-and-faces, for the game code bevy-human-integrate.
---

# Hair and beards

Hair is an object of the recipe with a style and a few numbers. Programs of the project draw it for the head of this person, so it fits every
head and needs no package. Two tasks, very different in size:

- **Tune one of seven styles or six beards**: a few lines of JSON, steps 1 to 6. Always try this first: length, curl, density, color and seed carry far.
- **Make a new style**: a program, a few lines of Rust and a render loop, step 7. Only for a shape that no number gives, such as a bob, a clipper cut or two braids.

Tools: `human_tool` checks a recipe and `human_stage` renders it. The skill bevy-human-bodies-and-faces tells how to get both.

## Workflow

### 1. Choose the style

| Asked for | `hair.style` | At `length` 0.7, 1 and 1.3 it ends | Own `curl` |
| --- | --- | --- | --- |
| Long loose hair, waves, straight long hair (`curl` 0), ringlets (`curl` 1) | `loose_waves` | 11, 21 and 31 cm below the chin | 0.35 |
| Half-up: the upper hair tied back, the rest loose, locks at the face | `half_tail` | 16, 26, 36 cm below the chin | 0.35 |
| High ponytail, long tied tail | `tied_tail` | 11, 25, 39 cm below the chin | 0.30 |
| Braid, plait | `woven_braid` | 20, 29, 39 cm below the chin | 0.25 |
| Tidy hair, a low knot or tail at the nape. There is no real bun: `0.7` comes nearest | `low_knot` | 5, 14, 26 cm below the chin | 0.30 |
| Short hair, a man's cut, a boyish cut | `textured_crop` | 2 to 3 cm above the head, short sides | 0.20 |
| Afro, tight curls, coils | `tight_coils` | 4, 6, 8 cm above the head | 0.85 |
| Bald and smooth | Leave out `hair` | | |
| Shaved head | No `hair`, but `"skin": { "layers": { "scalp": { "inputs": { "strength": 0.3, "tint": "#2a1c14" } } } }` | Roots in the skin | |

Every style fits women and men. The body moves the hairline: farther back at the temples on a man, and most on an old one. What each style looks like at the ends of its
numbers: [styles.md](references/styles.md).

### 2. Write it

```json
{
  "hair": { "style": "tied_tail", "length": 1.3, "density": 1.1, "tint": "#3f2a1e", "seed": 6, "motion": true },
  "beard": { "style": "short_beard", "gray": 0.8 }
}
```

| Field | Range, default | What it does |
| --- | --- | --- |
| `style` | Required | See above. `beard` has styles of its own |
| `length` | `0.7` to `1.3`, `1` | Scales the locks. The style stays what it is: `0.7` makes no short cut of long hair |
| `density` | `0.6` to `1.4`, `1` | Thin to thick. Below `0.8` more of the scalp shows |
| `curl` | `0` to `1`, that of the style | `0` is straight, `1` as curly as the style allows. A braid and a tail keep their structure |
| `tint` | `#rrggbb` | The mean color. Without it the hair takes the color of the brows, or a natural one from the seed |
| `gray` | `0` to `1`, `0` | The share of gray hairs, spread hair by hair |
| `seed` | That of the face | Part, locks, ends and stray hairs. The part falls to the other side with some seeds |
| `motion` | `false` | It swings. See step 6 |

Leave out what you do not want to decide. Check at once: `human_tool validate person.human.json --package-root assets/packs`.

### 3. Color

The tint is a value of the material: with its shine the hair looks **lighter and warmer** than the hex. So take it darker and grayer than you want it to look, best from
[the color table](references/styles.md#colors), and never from a photo of shining hair.

- Black `#17110f`, dark brown `#3f2a1e`, ash brown `#4a3c30`, chestnut `#54382b`, auburn `#5c3322`, ginger `#86512e`, dark blond `#8a6a44`, ash blond `#95826a`, golden blond `#a9814f`.
- The brows and lashes follow `hair.tint` and are a little darker. Set `face.eyebrows.inputs.tint` only for another color, such as dark brows under dyed hair.
- `gray` acts early: `0.1` is the first gray, `0.3` salt and pepper, `0.45` mostly gray, `0.7` gray, `1` white. The brows turn gray later by themselves.
- Dyed: any hex works. Keep it dark: `#4a1424` burgundy, `#1f3a44` petrol.

### 4. Beard

`beard` has the same fields. Without it a man has the faint shade of a shaved beard, and a woman has none.

| `beard.style` | Look |
| --- | --- |
| `stubble` | Hairs of 2 mm on cheeks, chin, lip and throat |
| `short_beard` | Trimmed: 10 mm at the chin, 6 mm on the jaw |
| `full_beard` | Up to 21 mm at the chin, with a moustache over the lip |
| `long_beard` | Locks down to the chest, 14, 20 and 25 cm below the chin at `length` 0.7, 1 and 1.3 |
| `moustache` | From the nose to the lip and past the corners of the mouth |
| `goatee` | Moustache, chin and the line between them |

- It takes the color of the hair, a little lighter and warmer, and its gray, unless you set them. A beard turns gray before the hair, and `0.4` is already a gray one.
- `density` below 1 makes a young, patchy beard. Under `tight_coils` it is coiled.
- `"skin": { "layers": { "stubble": { "enabled": false } } }` gives a man a really smooth chin.

### 5. Look at it from three sides

A portrait from the front hides the back. Copy [`examples/turns.stage.json`](examples/turns.stage.json) beside the recipe, write its name into the three places, and draw:

```sh
human_stage film turns.stage.json --at 0 -o turns.png
human_stage portrait person.human.json --look tavern --yaw 22 --size 1000x1100 -o person.png
```

`portrait` with a `--yaw` past 90 looks behind the backdrop, so the script turns the human and not the camera. `middle` is the height of the picture in meters: `1.45` for a woman
of 1.65 m, `1.62` for a man of 1.85 m.

Judge it at the size of the game first, then close:

- **The outline**: does it read as this style from 5 m? Is it even and round like a helmet? Then try other seeds, `density` below 1, or more `curl`.
- **The color** in the light of the game. `studio` is bright and makes brown hair copper, `tavern` is warm, `day` is the neutral one.
- **Brows, beard and hair together**: one family of color.
- **Clothes**: a hood, a high collar or a fur covers short hair and cuts through long hair. Take a low knot or a tail for them.
- Two or three seeds side by side. The seed is the cheapest change with a large effect.

### 6. Let it move, and pay for it

Motion needs three things: `"motion": true` on `hair` (or on `beard` with `long_beard`, no other beard moves), a `rig` in the recipe, and the feature `hair-motion` of the crate, of
`human_stage` or of the preview. In a game, `HumanWind` blows in it, and `HumanHairMotionStatus` tells why hair stands still. The skill bevy-human-integrate has the code.

What swings: loose locks below the crown, a tail past its tie, the braid as one piece. A crop and coils only tremble by millimeters, so leave `motion` off for them.

| | Triangles near | Next levels | GPU of an Apple M5, the head fills the picture |
| --- | --- | --- | --- |
| Long hair | Up to 55,000 | 18,000, 5,000, 900 | About 2 ms, and 1 to 2 ms more in motion |
| `textured_crop` | 30,000 to 41,000 | The same limits | 0.7 ms |
| `tight_coils` | 20,000 to 31,000 | The same limits | |
| Beard | 5,000 to 25,000 | 7,000, 1,800, 300 | In the times above |

For a crowd: short styles, no `motion`, one of few seeds. People with the same recipe share their hair, and four images of fibers serve all hair of the game.

### 7. A new style

Only when steps 1 to 5 cannot give the shape. It needs a checkout of the project and the Infinite Props SDK 2.2.0, and your game then builds these crates from your checkout. Read
[new-style.md](references/new-style.md) first: the lists that a program returns, the chart of the head, layers and tiles, the Rust side, and every rule of the tests.

1. **Describe the shape in words**: where is the part, where does it leave the head, where does it end, what is tied, what frames the face. Get a picture of the haircut from several sides if you
   can, as a reference for the shape and never for a person.
2. **Copy the nearest style** and change numbers, or start a short one from [`examples/buzz_cut.ips`](examples/buzz_cut.ips), a whole style in 136 lines.
3. **Compile and check in seconds**: `ipc my_style.ips -o my_style.iprop`, then [`scripts/check_layout.py`](scripts/check_layout.py) of this skill:
   `python3 check_layout.py my_style.iprop --png my_style.png`. It applies the rules of the loader and draws the guides from the front, the side and the back. Stay in this loop until the
   shape is right.
4. **Add it to Rust**: the variant and its name, the list of programs, the comb of the outline. Four files, about ten lines.
5. **`scripts/build-ips.sh "$IPROP_SDK/bin/ipc" --hair-only`, then the tests** of `bevy_human_hair` and `every_style` in `human_assets`: they put it on five heads and find bare scalp, hair in
   the eyes and broken detail levels.
6. **Render** it on a woman and a man, light and dark, from three sides, then a film with motion. Expect several rounds.
7. **Write the schema, the docs and an example recipe**, and commit sources and programs together.

The language: the skill [iprop-asset](https://github.com/jCzachor6/iprop-asset-skill), and `share/iprop/LLM_REFERENCE.md` in the SDK.

## Mistakes

| Symptom or code | Cause and cure |
| --- | --- |
| `HUMAN_STRUCTURE /hair/style: unknown variant ...` | Styles have fixed names, and the text lists them. A beard style belongs to `beard` |
| `HUMAN_STRUCTURE /hair: missing field 'style'` | `style` has no default |
| `HUMAN_UNKNOWN_FIELD /hair/color` | It is `tint`. To take hair away write `"hair": null`, there is no `enabled` |
| `HUMAN_RANGE /hair/length` | `0.7` to `1.3`: a share, not centimeters. `gray` is `0` to `1`, not percent |
| `HUMAN_RANGE /hair/tint: expected a colour as #rrggbb` | Six hex digits, no names, no `#abc` |
| `HUMAN_RIG_REQUIRED /hair/motion` | Add `"rig": { "asset": "ual.core/rigs/ual1" }` |
| `HUMAN_STRUCTURE /attachments/.../slot` | Hair is no attachment. Use the object `hair` |
| `HUMAN_INVALID_ID /packages/...` | Do not pin `human.hair`: the project draws hair without a package |
| The hair looks like a helmet or a wig | `density` `0.8`, another seed, a little `curl`, a darker tint, `gray` `0.05` |
| It is too red or too bright | A tint from a photo, or the look `studio`. Take a darker and grayer value and look at it in `day` |
| Long hair stands off the back in a still | Without `hair-motion` it stays as it was drawn. Build the stage with the feature and set `motion` |
| Hair goes through a hood or a high collar | Another style, or hide `HumanPart::Hair` under a closed helmet |
| The scalp shows | `density` below `0.8` on long hair, or the wanted part. Raise `density` |
| A new color does not reach the brows | `face.eyebrows.inputs.tint` is set in the recipe, as in every recipe of the cast. Take it out or change it too |
| `skin.layers.scalp.inputs.bald` changes nothing | It is accepted and without effect in 1.0. A bald top with a rim of hair needs a new style |
| A shaved head looks painted on | `strength` of the layer `scalp` at `0.3` |

## References

- [styles.md](references/styles.md): every style and beard at the ends of its numbers, sizes, colors, good pairs, known flaws.
- [new-style.md](references/new-style.md): the contract of a hair program, the chart, layers, the Rust side, tests, motion.
- [hair.md of the project](https://github.com/jCzachor6/bevy-human/blob/main/docs/hair.md): the material, the detail levels and the solver.

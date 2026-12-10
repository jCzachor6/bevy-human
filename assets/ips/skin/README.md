# Skin programs

The [Infinite Props](https://infiniteprops.dev) programs that paint the skin of a generated human:
one program for the tone, seven for the base, and eleven for the layers blush, age, freckles, and
moles. Realistic style. Each program has one output besides its image, the normal map `relief`,
when it paints relief. See [painted skin](../../../docs/skin.md) for the recipe, the regions, the
seams, and the rules that each program follows.

Each program paints one region for the right side of the human. bevy-human puts the image into the
skin image of 2048 by 2048 pixels as a pixel copy for the right side and as a mirror image for the
left side, or runs the program a second time for the left side (`side` = 1).

## Features and files

| File | Canvas | Variety | Features |
| --- | --- | --- | --- |
| `skin.ips` | (library) | | The material `Skin`: the tones that each program derives from the skin tone (shadow, warm, under the eye, eyelid, palm, nail, nail edge, areola, lips), and the material `Mouth`: the wet skin inside the mouth and the eyelids. |
| `tone.ips` | 1 x 1 | medium | The skin tone: from very light to very dark, the same probability for each part of the range, and a small shift of the undertone to yellow or to pink. |
| `head.ips` | 690 x 730 | low | Large patches, lips with a pinker middle of the lower lip, the upper eyelid and its fold, the skin under the eye, the edge of the lid, the inner corner of the eye, redder cheek, nose, and ear, the dark nostril and the shadow of the ear. Relief: pores (deeper on the nose and the cheek), lines across the lips. |
| `torso.ips` | 766 x 1051 | low | Large patches, the areola and the nipple, the navel, the elbow, the armpit. Relief: pores, the nipple, small bumps on the areola, wrinkles at the elbow. |
| `legs.ips` | 766 x 673 | low | Large patches, the knee, the inner ankle, the skin over the pubic bone. Relief: pores, wrinkles over the knee. |
| `hand.ips` | 403 x 389 | low | Large patches, the palm, five nails with a light free edge, redder joints of the fingers. Relief: pores, the nails, wrinkles over the middle joints. |
| `foot.ips` | 352 x 336 | low | Large patches, the sole, five nails with a light free edge. Relief: pores, the nails. |
| `mouth.ips` | 175 x 264 | low | Wet pink skin, dark at the back of the mouth, with small patches. Relief: small bumps. |
| `socket.ips` | 142 x 184 | low | Wet pink skin at the edge of the eyelids, dark behind the eye, with small patches. Relief: flat. |
| `blush_head.ips`, `blush_body.ips`, `blush_hand.ips` | head, body, hand | medium | Soft redness: cheeks, nose, ears, chin, forehead; shoulder, upper chest, elbow, knee, buttock; the joints of the fingers. |
| `age_head.ips`, `age_hand.ips` | head, hand | medium | Brown age spots and darker skin under the eye. Relief: wrinkles on the forehead, between the brows, at the corner of and under the eye, from the nose to the mouth, from the mouth down, over the upper lip, on the neck; fine crossed lines and wrinkles over the joints of the hand. |
| `freckles_head.ips`, `freckles_body.ips`, `freckles_hand.ips` | head, body, hand | high | Freckles of two sizes in clusters, part of them faded: most on the nose and the cheeks, the arm, the shoulder, the upper back and chest, and the back of the hand. |
| `moles_head.ips`, `moles_body.ips` | head, body | high | Small dark moles, most of them a little raised; rarely a light brown or a red birthmark on the body. Relief: the raised moles. |

The base is low variety on purpose: the tone and the layers give the variety of the skin.

## Streams

A layer that is painted for each side forks the streams of the places of its marks on `side`.
The streams that roll the family of a layer have the same name in each program of the layer, and do not
fork on `side`, so both sides and all regions of one human agree.

| Program | Stream | Roll |
| --- | --- | --- |
| `tone.ips` | `tone` | The place in the range of tones, and the undertone. |
| `head.ips`, `mouth.ips` | `lips` | The shade and the redness of the lip color. |
| `head.ips` | `lip lines` | The places of the lines on the lips. |
| `torso.ips` | `areola`, `bumps` | The size and the shade of the areola; its bumps. |
| `torso.ips`, `legs.ips` | `warm`, `dark`, `pores` | Noise in the coordinates of the full body canvas: the same in the rows that both programs paint. |
| `blush_*.ips` | `blush`, `blush tint` | The strength (0.1 to 1, mostly light) and the color. |
| `age_*.ips` | `wrinkles`; `age spots` with the side | Small shifts of the wrinkles; the places of the spots. |
| `freckles_*.ips` | `freckles`, `freckle tint` | Whether there are freckles (for half of the seeds), how many, and their color. |
| `freckles_*.ips` | `freckle spots`, `small freckles`, `freckle keep`, `freckle clusters`, with the side | The places of the freckles. |
| `moles_*.ips` | `moles` | How many moles (at least one when the recipe does not set `amount`). |
| `moles_*.ips` | `mole spots` with the side | The place, size, and color of each mole. |
| `moles_body.ips` | `birthmark`, `birthmark kind`, `birthmark side`, `birthmark shape` | A birthmark for three seeds in 24: its kind, side, place, size, and shape. |

## Inputs

Each program has the inputs `tone` (a transparent color paints with the default tone `#c58c6a`),
`side` (0 or 1), and `age` (0 to 1, from `body.age`). bevy-human sets them for each run.

| Program | Input | Values |
| --- | --- | --- |
| `tone.ips` | `tone` | A transparent color rolls. A different color is the tone. |
| base | `lips` | A transparent color rolls. A different color is the lip color. `socket.ips` does not use it. |
| `blush_*.ips` | `strength` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `blush_*.ips` | `tint` | A transparent color rolls. |
| `age_*.ips` | `strength` | `-1`: the strength follows `age` (nothing before `0.55`, the full strength at `1`). bevy-human accepts `0` to `1`. |
| `freckles_*.ips` | `amount` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `freckles_*.ips` | `tint` | A transparent color rolls a brown of the tone. |
| `moles_*.ips` | `amount` | `-1` rolls. bevy-human accepts `0` to `1`. |

The table `human_core::skin::LAYERS` has the same names and ranges. A test compares the names and the
kinds with the compiled programs, and the size of the image of each program with its canvas.

## Check and compile

Check each program with the [iprop-asset skill](https://github.com/jCzachor6/iprop-asset-skill), with the
inputs that make a layer paint:

```sh
node <skill>/scripts/check-asset.mjs assets/ips/skin/head.ips --style realistic
node <skill>/scripts/check-asset.mjs assets/ips/skin/age_head.ips --style realistic --uniform age=0.9
node <skill>/scripts/check-asset.mjs assets/ips/skin/freckles_body.ips --style realistic --uniform amount=0.8
```

These warnings are correct and not a fault: `edge` and `silhouette` (a program paints its full canvas, or a
layer of a full canvas), `level` of `tone.ips` (one pixel), `light` (the relief of the skin is not the relief of a
prop lit from the upper left), and `input lips` of `socket.ips`. Without `amount`, about half of the seeds of the
freckle programs paint nothing, as the family of the freckles asks: the `empty` check of those runs is not a fault.

| Program | Largest fuel of the seeds 1 to 200 |
| --- | ---: |
| `tone.ips` | 246 |
| `head.ips` | 10 182 679 (41% of the budget) |
| `torso.ips` | 13 637 931 (55%) |
| `legs.ips` | 8 742 948 (35%) |
| `hand.ips` | 6 424 631 (26%) |
| `foot.ips` | 4 674 634 (19%) |
| `mouth.ips` | 580 861 |
| `socket.ips` | 400 915 |
| `blush_head.ips` | 716 093 |
| `blush_body.ips` | 1 829 394 |
| `blush_hand.ips` | 223 418 |
| `age_head.ips` with `age=0.9` | 3 714 160 (15%) |
| `age_hand.ips` with `age=0.9` | 1 893 125 |
| `freckles_head.ips` with `amount=0.8` | 3 768 510 (15%) |
| `freckles_body.ips` with `amount=0.8` | 12 753 193 (51%) |
| `freckles_hand.ips` with `amount=0.8` | 6 441 689 (26%) |
| `moles_head.ips` | 3 682 687 (15%) |
| `moles_body.ips` | 12 467 078 (50%) |

Compile the programs with `ipc` of the Infinite Props SDK 1.1.0, then run the tests:

```sh
scripts/build-ips.sh path/to/sdk/bin/ipc
cargo test --locked -p human_core -p human_face
```

The script compiles each file with an asset into `crates/human_core/programs/skin`, and writes one hash of all
skin sources.

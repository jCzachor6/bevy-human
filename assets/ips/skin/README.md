# Skin programs

The [Infinite Props](https://infiniteprops.dev) programs that paint the skin of a generated human:
one program for the tone, seven for the base, and eleven for the layers blush, age, freckles, and
moles. Realistic style. Besides its image, a program has the normal map `relief` when it paints
relief, and the material maps of its skin (see [material maps](#material-maps)). See
[painted skin](../../../docs/skin.md) for the recipe, the regions, the seams, and the rules that each
program follows.

Each program paints one region for the right side of the human. bevy-human puts the image into the
skin image of 2048 by 2048 pixels as a pixel copy for the right side and as a mirror image for the
left side, or runs the program a second time for the left side (`side` = 1).

## Features and files

| File | Canvas | Variety | Features |
| --- | --- | --- | --- |
| `skin.ips` | (library) | | The material `Skin`: the tones that each program derives from the skin tone (shadow, warm, under the eye, eyelid, palm, nail, nail edge, areola, lips), and the material `Mouth`: the wet skin inside the mouth and the eyelids. |
| `tone.ips` | 1 x 1 | medium | The skin tone: from very light to very dark, the same probability for each part of the range, and a small shift of the undertone to yellow or to pink. |
| `head.ips` | 690 x 730 | low | Large patches, lips with a pinker middle of the lower lip, the upper eyelid and its fold, the skin under the eye, the edge of the lid, the inner corner of the eye, redder cheek, nose, and ear, the shadow of the ear, and the dark nostril through the mesh region `nostril`. Relief: pores (deeper on the nose and the cheek), lines across the lips, and through the region a soft rim around the nostril, without pores. |
| `torso.ips` | 766 x 1051 | low | Large patches, the areola and the nipple, the navel, the elbow, the armpit. Relief: pores, the nipple, small bumps on the areola, wrinkles at the elbow. |
| `legs.ips` | 766 x 673 | low | Large patches, the knee, the inner ankle, the skin over the pubic bone. Relief: pores, wrinkles over the knee. |
| `hand.ips` | 403 x 389 | low | Large patches, the palm, redder joints of the fingers, and five nails through the mesh regions `little_nail` to `thumb_nail`: a pink plate with a pale half-moon, a light free edge, a cuticle line, and a darker fold. Relief: pores, wrinkles over the middle joints, and through the regions a flat plate without pores; from the ring finger to the thumb also a small groove at the cuticle and the folds, and a free edge that lifts a little. |
| `foot.ips` | 352 x 336 | low | Large patches, the sole, and five toenails through the mesh regions `little_toe_nail` to `big_toe_nail`, painted as the nails of the hand. Relief: pores, and through the regions a flat plate without pores; on the second toe and the big toe also the groove and the free edge of the nails of the hand. |
| `mouth.ips` | 175 x 264 | low | Wet pink skin, dark at the back of the mouth, with small patches. Relief: small bumps. |
| `socket.ips` | 142 x 184 | low | Wet pink skin at the edge of the eyelids, dark behind the eye, with small patches. Relief: flat. |
| `lids.ips` | 279 x 201 | medium | The eyelids through the mesh regions `upper_lid` and `lower_lid`: the wet edge of the lids, the line of the lashes, darker and redder upper lids to their fold, the fold, darker and cooler skin under the eye, a darker outer corner and a pink inner corner. The skin around the eye. Relief: pores of the skin, and through the regions an edge of the lids without pores that turns in toward the eye, and the fold of the upper lid as a soft groove. |
| `lips.ips` | 225 x 347 | medium | The lips through the mesh regions `upper_lip` and `lower_lip`: the red with a soft edge on one ring of the mesh, darker where the lips meet and at the corner of the mouth, lighter on the round middle of each lip, fine lines across the lips. The skin around the lips. Relief: pores of the skin, and through the regions lips without pores, a slight ridge along the edge of the red, and the fine lines as grooves. |
| `blush_head.ips`, `blush_body.ips`, `blush_hand.ips` | head, body, hand | medium | Soft redness: cheeks, nose, ears, chin, forehead; shoulder, upper chest, elbow, knee, buttock; the joints of the fingers. |
| `age_head.ips`, `age_hand.ips` | head, hand | medium | Brown age spots and darker skin under the eye. Relief: wrinkles on the forehead, between the brows, at the corner of and under the eye, from the nose to the mouth, from the mouth down, over the upper lip, on the neck; fine crossed lines and wrinkles over the joints of the hand. |
| `freckles_head.ips`, `freckles_body.ips`, `freckles_hand.ips` | head, body, hand | high | Freckles of two sizes in clusters, part of them faded: most on the nose and the cheeks, the arm, the shoulder, the upper back and chest, and the back of the hand. |
| `moles_head.ips`, `moles_body.ips` | head, body | high | Small dark moles, most of them a little raised; rarely a light brown or a red birthmark on the body. Relief: the raised moles. |

The base is low variety on purpose: the tone and the layers give the variety of the skin.

## Material maps

The material `Skin` of `skin.ips` has the greys of the maps: `rough` (roughness), `shine` (specular
reflection), `coat` (clear coat and its roughness), `scatter` (subsurface scattering), `thin` (thickness),
and `shade` (ambient occlusion), each with variants for the parts of the body, and `rough_flush` and
`shine_freckle` for the layers.

| Program | Outputs | Maps |
| --- | --- | --- |
| `tone.ips` | `finish` (roughness), `shine` (specular) | The plain skin, 1 x 1. bevy-human gives these values to each pixel that no region owns. |
| `head.ips` | `finish`, `shine`, `wet` (clear coat), `wet_finish` (clear coat roughness), `occluded` (ambient occlusion), `flesh` (subsurface), `depth` (thickness) | An oily forehead and nose, smoother lips with a wet coat that is wettest in their middle, light through the ear and the nose, and shade in the hollow of the ear, the corner of the mouth, and the fold of the eyelid. The region `nostril` paints a smooth wet inside and shade in the nostril and where the wing of the nose meets the cheek. |
| `torso.ips` | `finish`, `shine`, `occluded` | The plain skin, a drier elbow, and shade in the navel and the armpit. |
| `legs.ips` | `finish`, `shine` | The plain skin and a drier knee. |
| `hand.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded`, `flesh`, `depth` | A drier palm, and light through the fingers. The regions of the nails paint smooth, shiny plates with a clear coat, and shade at their folds. |
| `foot.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded` | A drier sole. The regions of the toenails paint the plates and the folds as the nails of the hand. |
| `mouth.ips`, `socket.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded` | Wet skin with a smooth coat, and less ambient light toward the back. |
| `lids.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded` | A wet coat on the edge of the lids and in the inner corner, smoother skin on the lids, and shade in the fold and in the outer corner. The plain skin around the eye. |
| `lips.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded` | Smooth lips with a wet coat that is the most where the lips meet and on the round middle of each lip, rougher in the fine lines, and shade where the lips meet and at the corner of the mouth. The plain skin around the lips. |
| `age_head.ips`, `age_hand.ips` | `occluded` | Shade in the wrinkles, and in the grooves over the joints of the hand. |
| `moles_head.ips`, `moles_body.ips` | `finish` | Smoother raised moles. |
| `blush_*.ips` | `finish` | The warm skin of the blush is a little smoother. |
| `freckles_*.ips` | `shine` | Each freckle reflects a little less light. |

`blush_*.ips` paint the color and the roughness with the same function `spots`, and `freckles_*.ips` paint the
color and the reflection with the same mask, so each map is where its marks are.
`age_head.ips` calls `wrinkles` for the relief and again for the shade. The function starts its stream from
the seed at each call, so both calls give the same wrinkles. `age_hand.ips` uses the same lines and grooves for
the relief and the shade.

## Streams

A layer that is painted for each side forks the streams of the places of its marks on `side`.
The streams that roll the family of a layer have the same name in each program of the layer, and do not
fork on `side`, so both sides and all regions of one human agree.

| Program | Stream | Roll |
| --- | --- | --- |
| `tone.ips` | `tone` | The place in the range of tones, and the undertone. |
| `head.ips`, `mouth.ips` | `lips` | The shade and the redness of the lip color. |
| `head.ips` | `lip lines` | The places of the lines on the lips. |
| `lips.ips` | `lips`, `lip shape`, `lip gloss`, `upper lip lines`, `lower lip lines` | The lip color as `head.ips` rolls it, how far the red goes and how wet the lips are when the recipe does not set them, and the lines on each lip. |
| `lids.ips` | `lid shade`, `under eye` | How dark the upper lids and the skin under the eyes are when the recipe does not set them. |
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
| `lips.ips` | `lip_fullness`, `lip_gloss` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `lids.ips` | `lid_shade`, `under_eye` | `-1` rolls. bevy-human accepts `0` to `1`. |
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

Compile the programs with `ipc` of the Infinite Props SDK 2.1.1, then run the tests:

```sh
scripts/build-ips.sh path/to/sdk/bin/ipc
cargo test --locked -p human_core -p human_face
```

The script compiles each file with an asset into `crates/human_core/programs/skin`, and writes one hash of all
skin sources.

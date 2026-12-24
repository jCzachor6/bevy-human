# Skin programs

The [Infinite Props](https://infiniteprops.dev) programs paint the skin of a generated human.
One program sets the tone. Eleven programs paint the base. Twenty-one programs add the complexion,
blush, age marks, freckles, moles, a shaved beard, the roots of the hair and dirt. Three programs paint the tiles of
the pores and the fine lines, and one the lines that a face gets when it moves. A program can
also supply the normal map `relief` and [material maps](#material-maps). See
[painted skin](../../../docs/skin.md) for the recipe, regions, seams and light.

Each program paints one region for the right side of the human. bevy-human puts the image into the
skin image as a pixel copy for the right side and as a mirror image for the left side, or runs the program a second
time for the left side (`side` = 1).

The skin image has 2048 by 2048 pixels, and the color of a hero has 4096 by 4096. So the features with fine colors are two
programs: `head.ips` paints the color on a canvas of twice the size, and `head_maps.ips` paints the relief and the
maps. The constant `K` of such a program is the number of pixels of its canvas for one pixel of the region, and all
places in it are in pixels of the region.

## Features and files

| File | Canvas | Variety | Features |
| --- | --- | --- | --- |
| `skin.ips` | (library) | | The material `Skin`: the tones that each program derives from the skin tone. Each is the tone through a filter: more blood, sun, shade, pigment, thin skin, eyelid, palm, nail, areola, lips. So one filter fits very light and very dark skin. The material `Mouth`: the wet skin inside the mouth and the eyelids. |
| `tone.ips` | 1 x 1 | medium | The skin tone: from very light to very dark, the same probability for each part of the range, and a small shift of the undertone to yellow or to pink. The colors of the range are those of photographed faces, which are less yellow than they seem. |
| `tissue.ips` | (library) | | The material `Tissue` converts a local reference thickness to a light path and a diffuse transmission weight. |
| `head.ips` | 1380 x 1460 | low | The color of the head. Blood in the cheeks, the nose, the ears and the chin, uneven and in patches; a yellower forehead and jaw; cooler, thinner skin at the temples and around the eyes; a neck browned by the sun; mottling and small specks everywhere; the nostril through the mesh region `nostril`. |
| `head_maps.ips` | 690 x 730 | low | The relief and the maps of the head: the soft rim of the nostril, where the pores and the fine lines go, the finish, and the light through thin parts. |
| `complexion_head.ips` | 1380 x 1460 | high | Asymmetric pigment patches, capillary branches and diffuse redness. |
| `complexion_head_maps.ips` | 690 x 730 | high | How deep the pores and the fine lines are, the oil film, shallow creases and cavity shade. |
| `torso.ips` | 766 x 1051 | low | Large patches, the areola and the nipple, the navel, the elbow, the armpit. Relief: pores, the nipple, small bumps on the areola, wrinkles at the elbow. |
| `legs.ips` | 766 x 673 | low | Large patches, the knee, the inner ankle, the skin over the pubic bone. Relief: pores, wrinkles over the knee. |
| `hand.ips` | 806 x 778 | low | The color of the hand: a back browned by the sun with blood over the joints, a lighter and pinker palm with darker lines and red finger tips, and five nails through the mesh regions `little_nail` to `thumb_nail`: a pink plate with a pale half-moon, a light free edge, a cuticle line, and a darker fold. |
| `hand_maps.ips` | 403 x 389 | low | Relief: creases over the joints, the lines of the palm, and through the regions a flat plate; from the ring finger to the thumb also a small groove at the cuticle and the folds, and a free edge that lifts a little. Where the fine lines go. |
| `foot.ips` | 352 x 336 | low | Large patches, the sole, and five toenails through the mesh regions `little_toe_nail` to `big_toe_nail`, painted as the nails of the hand. Relief: pores, and through the regions a flat plate without pores; on the second toe and the big toe also the groove and the free edge of the nails of the hand. |
| `mouth.ips` | 175 x 264 | low | Wet pink skin, dark at the back of the mouth, with small patches. Relief: small bumps. |
| `socket.ips` | 142 x 184 | low | Wet pink skin at the edge of the eyelids, dark behind the eye, with small patches. Relief: flat. |
| `lids.ips` | 279 x 201 | medium | The regions `upper_lid` and `lower_lid` share a tear meniscus at ring 1, a warm waterline at ring 2 and lash roots at ring 3. The moist margin and the caruncle use the skin tone and have no pore relief. A soft groove follows the upper fold. |
| `lips.ips` | 225 x 347 | medium | The lips through the mesh regions `upper_lip` and `lower_lip`: the red with a soft edge on one ring of the mesh, darker where the lips meet and at the corner of the mouth, lighter on the round middle of each lip, fine lines across the lips. The skin around the lips. Relief: pores of the skin, and through the regions lips without pores, a slight ridge along the edge of the red, and the fine lines as grooves. |
| `blush_head.ips`, `blush_body.ips`, `blush_hand.ips` | head, body, hand | medium | Soft redness: cheeks, nose, ears, chin, forehead; shoulder, upper chest, elbow, knee, buttock; the joints of the fingers. |
| `age_head.ips` | 1380 x 1460 | medium | Brown age spots, darker skin under the eye, and the red of small vessels on the nose and the cheeks. |
| `age_head_maps.ips` | 690 x 730 | medium | Relief: wrinkles on the forehead, between the brows, at the corner of and under the eye, from the nose to the mouth, from the mouth down, over the upper lip, on the cheek and on the neck, and bags under the eyes. Deeper fine lines and pores. |
| `age_hand.ips` | 403 x 389 | medium | Age spots, fine crossed lines and wrinkles over the joints of the hand. |
| `freckles_head.ips`, `freckles_body.ips`, `freckles_hand.ips` | head (1380 x 1460), body, hand | high | Freckles of two or three sizes in clusters, part of them faded: most on the nose and the cheeks, the arm, the shoulder, the upper back and chest, and the back of the hand. |
| `stubble.ips` | 2160 x 1170, the chart of the beards | medium | A shaved beard through the mesh region `beard`: the shade of the hair in the skin, a dot for each root, and short tips along the growth of a beard, the most on the lip and the chin. Near the full `amount` a warm shade closes the skin, as the ground of a grown beard. It imports the borders of a beard from `../hair/face.ips`. |
| `stubble_maps.ips` | 1080 x 585, the chart of the beards | low | The skin between dense hairs is matt. The same borders, without marks. |
| `scalp.ips` | 1536 x 1536, the scalp chart | medium | The roots of the hair through the mesh region `scalp`: the shade, a dot for each group of hairs, short stubs at the hairline and the part. It imports the hairline and the part from `../hair/layout.ips`. |
| `moles_head.ips`, `moles_body.ips` | head, body | high | Small dark moles, most of them a little raised; rarely a light brown or a red birthmark on the body. Relief: the raised moles. |
| `dirt_head.ips` | 1380 x 1460 | high | Grime as color: a dull film, dense on the neck, the smears of dirty fingers with faint streaks, dark lines in the folds of the face and the neck, and single grains. The film has the same patches on both sides, the smears have places of their own. |
| `dirt_head_maps.ips` | 690 x 730 | high | The film and the smears of `dirt_head.ips` as maps: dull and rough. |
| `dirt_hand.ips` | 806 x 778 | high | The film on the hand, worn places over the joints and on the finger tips, dark creases and lines of the palm from the streams of `hand.ips`, and through the regions of the nails a dark edge under and around each nail. |
| `dirt_hand_maps.ips` | 403 x 389 | high | The film, the worn places and dull nails as maps. |
| `dirt_body.ips` | 766 x 1720 | medium | The film goes on over the neck and the forearm, and lies on the elbow and the knee through the regions of those names. |
| `expression.ips` | 1024 x 1024 | low | The lines of raised brows and of a smile as relief and shade, on a window of the canvas of the head of 320 by 320 pixels: narrow valleys in soft ones, with the skin pushed up between them. All humans share the image. |
| `pores.ips` | 1024 x 1024 | low | The tile of the pores, 40 by 40 mm, without a seam: a round pit in each cell of a wrapped lattice, some large and most small, furrows between them, and grain. |
| `swell.ips` | 1024 x 1024 | low | Slow bumps and hollows of two to four millimetres. bevy-human adds their slopes to both tiles. At the distance of a portrait they break up a highlight that would look like wax. |
| `furrows.ips` | 1024 x 1024 | low | The tile of the fine lines, 40 by 40 mm, without a seam: a net of lines along the diagonals of a wrapped lattice, which divides the skin into soft cushions, and finer lines on them. |

Use the tone and the layers to change the appearance of the skin.

## Material maps

The material `Skin` of `skin.ips` has the greys of the maps: `rough` (roughness), `shine` (specular
reflection), `coat` (clear coat and its roughness), `scatter` (subsurface scattering), `thin` (thickness),
and `shade` (ambient occlusion), each with variants for the parts of the body, and `rough_flush`,
`shine_freckle` and `shine_dirt` for the layers. `matt_beard` and `matt_dirt` are what a layer that lies on the skin
leaves of its smoothness. The colors whose names start with
`grain` place the tiles of the fine relief: red is the depth of the pores and green is the depth of the fine lines.

| Program | Outputs | Maps |
| --- | --- | --- |
| `tone.ips` | `finish` (roughness), `shine` (specular) | The plain skin, 1 x 1. bevy-human gives these values to each pixel that no region owns. |
| `head_maps.ips` | `finish` (roughness), `shine` (specular), `occluded` (ambient occlusion), `flesh` (subsurface), `depth` (thickness), `grain` (emission: fine relief) | Smoother forehead, nose, cheeks and chin. Shade in the ear, lid fold and nostril. Different light paths through the ear rim, cheeks, nose bridge and wings. Pores on the nose and the cheeks, lines on the forehead, around the eyes and on the neck. |
| `complexion_head_maps.ips` | `finish`, `occluded`, `shine`, `grain` | The oil film reduces roughness. The crease masks also control the normal map and reduce light in cavities. The pores are deepest beside the nose. |
| `torso.ips` | `finish`, `shine`, `occluded` | The plain skin, a drier elbow, and shade in the navel and the armpit. |
| `legs.ips` | `finish`, `shine` | The plain skin and a drier knee. |
| `hand_maps.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded`, `flesh`, `depth`, `grain` | A drier palm, and light through the fingers. The regions of the nails paint smooth, shiny plates with a clear coat, and shade at their folds. Lines on the back of the hand. |
| `foot.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded` | A drier sole. The regions of the toenails paint the plates and the folds as the nails of the hand. |
| `mouth.ips`, `socket.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded` | Wet skin with a smooth coat, and less ambient light toward the back. |
| `lids.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded`, `flesh`, `depth` | A shorter light path at the free edge. The tear film has the lowest roughness. The wet coat decreases across the waterline and continues into the inner corner. The fold and the outer corner have soft shade. |
| `lips.ips` | `finish`, `shine`, `wet`, `wet_finish`, `occluded`, `flesh`, `depth` | The light path follows the lip outline. Smooth lips with a wet coat that is the most where the lips meet and on the round middle of each lip, rougher in the fine lines, and shade where the lips meet and at the corner of the mouth. The plain skin around the lips. |
| `age_head_maps.ips`, `age_hand.ips` | `occluded`, and `grain` on the head | Shade in the wrinkles, and in the grooves over the joints of the hand. |
| `pores.ips`, `furrows.ips` | `depth` (ambient occlusion) | The height: white on the skin, dark in the pores and the lines. |
| `moles_head.ips`, `moles_body.ips` | `finish` | Smoother raised moles. |
| `blush_*.ips` | `finish` | The warm skin of the blush is a little smoother. |
| `freckles_*.ips` | `shine` | Each freckle reflects a little less light. |
| `stubble_maps.ips` | `finish` | What is left of the smoothness: in a layer that lies on the skin, this map multiplies one minus the roughness. |
| `dirt_head_maps.ips`, `dirt_hand_maps.ips`, `dirt_body.ips` | `finish`, `shine` | The same for dirt, which also hardly reflects. |
| `expression.ips` | `relief`, `occluded` | The lines, and how deep a point lies in one: white is open skin. |

`blush_*.ips` paint the color and the roughness with the same function `spots`, and `freckles_*.ips` paint the
color and the reflection with the same mask, so each map is where its marks are.
`age_head_maps.ips` draws one set of seeded curves at six widths, from a wide raised border to a narrow groove, so a wrinkle is
a soft valley. A noise field interrupts the narrow groove. The same curves give the shade. `age_hand.ips` uses the same lines and grooves for
the relief and the shade.

## Streams

A layer that is painted for each side forks the streams of the places of its marks on `side`.
The streams that roll the family of a layer have the same name in each program of the layer, and do not
fork on `side`, so both sides and all regions of one human agree.

| Program | Stream | Roll |
| --- | --- | --- |
| `tone.ips` | `tone` | The place in the range of tones, and the undertone. |
| `mouth.ips` | `lips` | The shade and the redness of the lip color. |
| `complexion_head.ips`, `complexion_head_maps.ips` | `complexion` | A stream for each setting. A side fork places the pores, oil patches, vessels, pigment and lines. |
| `head.ips`, `hand.ips` | `broad`, `patches`, `specks`, `pale` | Blood and pigment in patches of different sizes. |
| `lids.ips`, `lips.ips` | `warm`, `dark`, `pores` | Tone variation and shallow relief on the base. |
| `lips.ips` | `lips`, `lip shape`, `lip gloss`, `upper lip lines`, `lower lip lines` | The lip color as `mouth.ips` rolls it, how far the red goes and how wet the lips are when the recipe does not set them, and the lines on each lip. |
| `lids.ips` | `lid shade`, `under eye` | How dark the upper lids and the skin under the eyes are when the recipe does not set them. |
| `torso.ips` | `areola`, `bumps` | The size and the shade of the areola; its bumps. |
| `torso.ips`, `legs.ips` | `warm`, `dark`, `pores` | Noise in the coordinates of the full body canvas: the same in the rows that both programs paint. |
| `blush_*.ips` | `blush`, `blush tint` | The strength (0.04 to 0.7, mostly light) and the color. |
| `age_head_maps.ips` | `wrinkles`, `crease breaks` | The long folds meet at the center line. Short folds and breaks vary on each side. |
| `age_head.ips` | `age` with the side | The spots and the vessels. |
| `stubble.ips` | `border`, `patches` | The bays in the borders of the beard, and its thin places. |
| `stubble.ips` | `tips` | The place, length and way of each hair. |
| `dirt_*.ips` | `dirt`, then `grime` | The patches of the film. On the head and the neck both sides have the same. |
| `dirt_head.ips`, `dirt_head_maps.ips` | `dirt` with the side, then `swipes`, `grain`, `grit` | The smears of the fingers, their streaks, and the grains. |
| `dirt_hand.ips` | `dirt`, then `nails` with the side | How much dirt each nail has. |
| `expression.ips` | `expression` | The course of each line. One seed for all humans. |
| `pores.ips`, `furrows.ips`, `swell.ips` | `places`, `sizes`, `turns`, `first`, `second`, `across`, `grain` | One seed for all humans. |
| `freckles_*.ips` | `freckles`, `freckle tint` | Whether there are freckles (for half of the seeds), how many, and their color. |
| `freckles_*.ips` | `freckle spots`, `small freckles`, `freckle keep`, `freckle clusters`, with the side | The places of the freckles. |
| `moles_*.ips` | `moles` | How many moles (at least one when the recipe does not set `amount`). |
| `moles_*.ips` | `mole spots` with the side | The place, size, and color of each mole. |
| `moles_body.ips` | `birthmark`, `birthmark kind`, `birthmark side`, `birthmark shape` | A birthmark for three seeds in 24: its kind, side, place, size, and shape. |

## Inputs

Each program has the inputs `tone` (a transparent color paints with a default tone),
`side` (0 or 1), `age` (0 to 1, from `body.age`) and `gender` (0 to 1, from `body.gender`; 1 is a man).
bevy-human sets them for each run. `tone.ips` has only `tone` and `gender`.

| Program | Input | Values |
| --- | --- | --- |
| `tone.ips` | `tone` | A transparent color rolls. A different color is the tone. |
| base | `lips` | A transparent color rolls. A different color is the lip color. `socket.ips` does not use it. |
| `head_maps.ips`, `lids.ips`, `lips.ips` | `subsurface`, `thickness` | Use `0` to `1`. The defaults are `0.55` and `0.5`. |
| `complexion_head.ips`, `complexion_head_maps.ips` | `pores`, `oiliness`, `capillaries`, `pigmentation`, `cavity`, `fine_wrinkles` | Use `0` to `1` in [the complexion layer](../../../docs/skin.md#face-detail). The internal value `-1` selects the seeded default. |
| `lips.ips` | `lip_fullness`, `lip_gloss` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `lids.ips` | `lid_shade`, `under_eye` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `blush_*.ips` | `strength` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `blush_*.ips` | `tint` | A transparent color rolls. |
| `age_*.ips` | `strength` | `-1`: the strength follows `age` (nothing before `0.5`, the full strength from `0.9`). bevy-human accepts `0` to `1`. |
| `freckles_*.ips` | `amount` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `freckles_*.ips` | `tint` | A transparent color rolls a brown of the tone. |
| `moles_*.ips` | `amount` | `-1` rolls. bevy-human accepts `0` to `1`. |
| `stubble.ips`, `stubble_maps.ips` | `amount`, `length`, `gray` | `0` to `1`. |
| `stubble.ips`, `stubble_maps.ips` | `lip`, `chin` | `0` to `1` for the moustache and the goatee. `-1`: as `amount`. |
| `stubble.ips` | `tint` | The color of the hair. A transparent color is a dark brown. |
| `dirt_*.ips` | `amount` | `0` to `1`. |
| `dirt_*.ips` | `tint` | The color of the dirt. A transparent color is a brown soot. |

The tables `human_core::skin::INPUTS` and `human_core::skin::LAYERS` specify the names and ranges. A test compares the names and the
kinds with the compiled programs, and the size of the image of each program with its canvas: the canvas of its region, or twice
that size for a program that paints only colors.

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

Compile the programs with `ipc` of the Infinite Props SDK 2.1.2, then run the tests:

```sh
scripts/build-ips.sh path/to/sdk/bin/ipc
cargo test --locked -p human_core -p human_face
```

The script compiles each file with an asset into `crates/human_core/programs/skin`, and writes one hash of all
skin sources.

# Painted skin

The body of a human gets a skin that [Infinite Props](https://infiniteprops.dev) programs paint
when the human is built: a color image, a normal image, and material maps of 2048 by 2048 pixels,
in the texture layout of the MakeHuman II `hm08` body. No package holds this skin. Every human that is
not an NPC gets a color image of 4096 by 4096 pixels (see [sharpness](#sharpness)). Two small tiles
that repeat over the skin add the pores and the fine lines (see [fine relief](#fine-relief)).

The skin has a base and eight layers. The base gives the tone and the features of each part
of the body: lips, eyelids, nose, ears, nails, palms and soles, areolas, the inside of the mouth and
of the eyelids, and lines on the lips and the knuckles. It also gives the skin its zones: more blood in the
cheeks, the nose, the ears and the knuckles, thin skin at the temples and under the eyes, and a browner face,
neck and hand from the sun. The layers add fine facial detail, blush, age marks, freckles, moles, a shaved beard, the roots of the hair, and dirt. Each layer has its own seed, inputs, and switch.
The [makeup](makeup.md) of a recipe lies over all of them.

## Recipe

```json
"skin": {
  "seed": 7,
  "inputs": {
    "tone": "#c58c6a", "lips": "#a8564f",
    "subsurface": 0.55, "thickness": 0.5
  },
  "layers": {
    "complexion": {
      "seed": 12,
      "inputs": {
        "pores": 0.48, "oiliness": 0.42, "cavity": 0.5,
        "capillaries": 0.35, "pigmentation": 0.5, "fine_wrinkles": 0.25
      }
    },
    "freckles": { "seed": 3, "inputs": { "amount": 0.8 } },
    "moles": { "enabled": false },
    "age": { "inputs": { "strength": 0.6 } },
    "stubble": { "inputs": { "amount": 0.7, "length": 0.5 } },
    "dirt": { "inputs": { "amount": 0.4 } }
  }
}
```

Each field is optional. A recipe without a `skin` section gets the painted skin with the seed of the face,
and all layers on.

| Field | Default | Function |
| --- | --- | --- |
| `skin.seed` | `face.seed` | The seed of the skin, and of each layer that has no seed of its own. One seed thus gives a full look: the face parts and the skin. |
| `skin.inputs.tone` | Rolled | The skin tone, as `#rrggbb`. Without it the seed rolls a tone from very light to very dark skin, with the same probability for each part of that range. |
| `skin.inputs.lips` | Rolled | The color of the lips. Without it the lips have a color of the tone, with a small change from the seed. The red of a man is closer to his skin than that of a woman. The inside of the mouth follows the lips. |
| `skin.inputs.lip_fullness` | Rolled | How far the red of the lips goes, from `0` to `1`. With `0.5` it ends where the lip of the body turns. |
| `skin.inputs.lip_gloss` | Rolled | How wet the lips are, from `0` (dry) to `1` (a full wet coat). |
| `skin.inputs.lid_shade` | Rolled | How dark and brown the upper eyelids are up to their fold, from `0` to `1`. |
| `skin.inputs.under_eye` | Rolled | How dark and cool the skin under the eyes is, from `0` to `1`. |
| `skin.inputs.subsurface` | `0.55` | Sets the strength of diffuse transmission on the head, eyelids and lips. Use `0` to stop it. |
| `skin.inputs.thickness` | `0.5` | Scales the local light path from 65% to 135% of its reference length. A longer path transmits less light. |
| `skin.layers.<layer>.enabled` | `true` | `false` removes the layer. |
| `skin.layers.<layer>.seed` | `skin.seed` | The seed of this layer only. |
| `skin.layers.<layer>.inputs` | Empty | Values that replace what the seed selects. |

| Layer | Inputs | Sides | What it paints |
| --- | --- | --- | --- |
| `complexion` | See [Face detail](#face-detail) | Each side | How deep the pores and the fine lines are, the oil film, cavity shade, small blood vessels and pigment. |
| `blush` | `strength` (`0` to `1`), `tint` (color) | The same on both sides | Redder cheeks, nose, ears, chin, shoulders, elbows, knees, buttocks, and knuckles. The seed rolls a light blush for most humans. |
| `age` | `strength` (`0` to `1`) | Each side | Wrinkles as relief (forehead, between the brows, the corners of the eyes, under the eyes, from the nose to the mouth, from the mouth down, over the upper lip, the neck, the knuckles) and brown age spots on the face and the back of the hands. Without `strength`, the strength follows `body.age`: nothing for a `body.age` of `0.5` (a young adult), the full strength from `0.9`. |
| `freckles` | `amount` (`0` to `1`), `tint` (color) | Each side | Freckles on the nose and the cheeks, the forehead, the arms, the shoulders, the upper back and chest, the backs of the hands, and the shins. Without `amount`, about half of the seeds have no freckles. |
| `moles` | `amount` (`0` to `1`) | Each side | Small dark moles on the head and the body, most of them a little raised, and for about one seed in eight a birthmark on one side. The middle of the forehead stays free. |
| `stubble` | `amount`, `lip`, `chin`, `length`, `gray` (`0` to `1`), `tint` (color) | The whole beard | A shaved beard on the chin, the jaw, the upper lip and the throat: the hair in the skin as a soft shade, a dot for each root, and short tips. `amount` sets how dense and how dark it is. `lip` and `chin` give the moustache and the goatee an amount of their own, for example `"amount": 0.3, "lip": 1` for the ground of a moustache in a shaved face. `length` goes from a point (`0`, shaved in the morning) to about 1 mm (`1`, three days). Up to an `amount` of `0.7` dark hair under light skin looks blue-gray. From there to `1` the shade takes the color of the hair, closes the skin and fades out over one to two centimeters: the ground of a grown beard. The denser the beard, the duller the skin in it. A `beard` in the recipe sets the layer, and a man without a beard has a faint one. For a woman it is off unless the recipe names it. |
| `scalp` | `strength`, `gray`, `part`, `bald` (no effect in 1.0), `temples`, `bays` (`0` to `1`), `tint` (color) | The whole scalp | The roots of the hair in its color: a soft shade, a dot for each hair and short stubs at the outline, with the part as a thin line of skin. The [hair](hair.md#roots) sets the seed and the inputs that the recipe does not. Without hair the layer is off, unless the recipe names it: that is a shaved head. |
| `dirt` | `amount` (`0` to `1`), `tint` (color) | Each side | Grime: a dull film on the face, dense on the neck, the forearms and the hands, the smears of dirty fingers, and dark lines in the folds of the face, the neck and the hands and under the nails. On dark skin it is a lighter dust. It takes the shine away. `tint` is the color of the dirt, a brown soot without it. The layer is off unless the recipe names it. |

A layer that is painted for each side has a second run for the left side, with other places
for its marks. The number of the marks and their color are the same on both sides.
A layer that is the same on both sides is painted one time, and the left side shows its mirror image.
The scalp has one run through a [chart](hair.md#chart-1) that covers both sides, so it goes on over the seam at the back of the head.
The stubble has one run through the chart of the beards, `human_core::hair::BeardChart`. It is the lower face and the neck,
unrolled flat, and a grown beard has the same borders.

The skin replaces nothing that a recipe names. A recipe that names `surface.material` gets that package material
on the body and no painted skin. `surface.tint_srgba`, `surface.roughness`, and `surface.metallic` apply to
both. The material of the painted skin has the ID `human.skin/materials/body` and metallic `0`.
Its roughness comes from the roughness map (see [material maps](#material-maps)). `surface.roughness` replaces
the map: the skin then has that roughness everywhere. A painter that gives no roughness map gives roughness `0.55`.
The package ID `human.skin` is reserved, and a recipe cannot select it.

Recipe validation finds these errors before a build starts:

- A layer name that the skin does not have, or an input name that the skin or the layer does not have:
  `HUMAN_UNKNOWN_CONTROL`. `base` is not a layer name: the inputs of the base are `skin.inputs`.
- A number where a color is necessary, or a color where a number is necessary: `HUMAN_RANGE`.
- A number outside its range, or a string that is not `#rrggbb`: `HUMAN_RANGE`.

The `skin` section changes only the images. It is not part of the geometry digest. The build key contains
one content digest of all skin programs, as it contains the content digest of each package: a changed
program thus gives a new build key.

## Men and women

`body.gender` goes from `0` (a woman) to `1` (a man), and the skin follows it when the recipe does not say otherwise:

| What | A woman | A man | Set it with |
| --- | --- | --- | --- |
| Tone, when the seed rolls it | As rolled | A little darker and redder | `skin.inputs.tone` |
| Pores | Fine | Coarse, and low bumps of 4 to 8 mm between them | `complexion`: `pores` |
| Blood and pigment | Even | More of it, in patches | `complexion`: `capillaries`, `pigmentation` |
| Beard | None | The shade of a shaved one, darker for dark hair, unless the recipe has a `beard` | `stubble`: `amount`, or `"enabled": false` |

## Face detail

Existing recipes get the new detail automatically. Use `skin.layers.complexion.inputs` to
set any of these values from `0` to `1`. The seed sets the other values. The default relief,
oil film, pigment, vessels and fine wrinkles also follow `body.age` from `0.5` (a young adult) on, and `body.gender` (see
[men and women](#men-and-women)). The placement of each
type of mark has a separate random stream. A change to the oil film keeps the same pores.

| Input | Effect |
| --- | --- |
| `pores` | Sets the depth of the pores of the head. They are the deepest on the nose and on the inner cheeks. |
| `oiliness` | Reduces roughness in small patches. The film is strongest on the forehead, nose, cheeks and chin. |
| `capillaries` | Sets the color of small branches and the strength of the diffuse red tint around them. |
| `pigmentation` | Adds small warm and light patches to the skin tone. The freckle and mole layers stay independent. |
| `cavity` | Reduces ambient light and specular reflection in the pits and grooves. The marks stay in the normal map at `0`. |
| `fine_wrinkles` | Sets the depth of the fine lines on the forehead and around the eyes, and the shallow creases near the mouth. The `age` layer controls deep folds separately. |

Set `skin.layers.complexion.enabled` to `false` to remove this layer. The base keeps its
light relief, anatomical roughness, lips, eyelids and transmission maps. The `subsurface`
and `thickness` controls apply to the base. Both accept values from `0` to `1`.
The finger maps do not use these controls.

For a close inspection, turn the light across the cheek. Use the same recipe and camera
for both views. The highlight moves over the pores. The pigment stays in place.

```sh
cargo run --release --locked -p human_preview -- --human assets/humans/portrait-maja.human.json --package-root assets/packs --view eyes --yaw 23 --light-yaw -35 --focus 0.024,1.281,0.11 --distance 0.44 --paused
```

## Regions

Each program paints one region of the body for the right side, on a canvas of its own. The canvases
follow the texture islands of the body.

Each program has [mesh regions](https://infiniteprops.dev). Its region `chart` has each triangle
of the body that shows the program, and `draw(chart, ...)` paints the canvas of the region.
A triangle is on the side of the body that has the middle of its polygon. A corner of a triangle has its
place of the right side on the canvas, so Infinite Props puts the canvas on the right side as a pixel copy
and on the left side as its mirror image, and turns each direction of the relief with its triangle. bevy-human gives the program its triangles on a rectangle of the skin image
(`human_core::skin::Layout::paint`), and the image of the program has the size of that rectangle.
A pixel of an island that has its center in no triangle, and the margin around each island, get the paint
of the nearest painted pixel.

A program of each other layer paints the same way, with `blend = surface.source_over` in its `draw(chart, ...)`,
so its image keeps the alpha of its paint. A layer that is painted for each side has one run with the triangles
of the right side and one with those of the left side. bevy-human puts the image of a layer over the base.

| Region | Canvas | Programs of the base | Notes |
| --- | --- | --- | --- |
| Head | 690 by 730 | `head` (color), `head_maps` (relief and material maps) | The face looks to the right: the center line of the face is the right edge, the top of the head is at the top. About 2.3 pixels for each millimeter on the face. |
| Body | 766 by 1720 | `torso` (rows 0 to 1051), `legs` (rows 1047 to 1720) | The neck at the top, the arm at the top left, the back at the left edge, the center line of the front at the right edge, the legs at the bottom. About 1.1 pixels for each millimeter. The base is two runs at the same time: `torso` gets the triangles above row 1049 and `legs` those below it, and a polygon that crosses that row is cut there. The layers paint the full canvas. |
| Hand | 403 by 389 | `hand` (color), `hand_maps` | The palm and the palm side of the fingers at the top left; the back of the hand at the bottom right. |
| Foot | 352 by 336 | `foot` | The outer side at the top left, the top of the foot in the middle, the sole at the right, the toes at the bottom. |
| Mouth | 175 by 264 | `mouth` | The inside of the mouth: the lips at the bottom and at the left edge, the back of the mouth at the top. |
| Socket | 142 by 184 | `socket` | The inside of the eyelids: the edge of the lids at the edge of the oval. |
| Lips | 225 by 347 | `lips` | The lips and the skin around them, four times as large as on the head: the center line at the right edge, the upper lip at the top. See [the lips](#the-lips). |
| Lids | 279 by 201 | `lids` | The eyelids of the right eye and the skin around them, three times as large as on the head: the outer corner of the eye at the left, the brow at the top. See [the eyelids](#the-eyelids). |

A program that paints only colors can have a canvas of twice this size, so it has one pixel for each pixel
of the fine color image. The places in its source stay in pixels of the region.

`human_tool skin-guide` writes a guide image for each mesh region of each program of the base: the
triangles of the right side on the canvas of the region, as the program gets them, with the borders of the
region in orange. It also writes the shape of the body on the canvas of each region (the direction of the
surface as a color, with a line at each 10 mm).

```sh
cargo run --locked -p human_tool -- skin-guide --package assets/packs/human.core/hm08-v1/manifest.human.pack.json --output guide --scale 2
```

`human_core::skin::Layout` finds the texture islands of the body in the texture coordinates of the model
and makes a map of the placement that owns each pixel of the skin image. Each island owns a margin of
8 pixels around it, so a renderer that reads between pixels at the border of an island reads skin.
A model with other texture coordinates gets the default material of the model,
and the build result has a diagnostic at `/skin`.

## The lips

The hm08 rest fit closes the mouth before the generator calculates the mesh normals. It uses
the polygon rings even with a custom material. The red of a lip gets narrow toward the corner of
the mouth and ends in a soft, uneven border. Grooves run across the lips. Between them the lip is a
row of soft cushions, which break up the reflection. The wet coat is strongest on the round middle of
the lower lip. The line where the lips meet is dark and has no reflection. Use `lip_gloss`
at 0 and 1 with `material-maps` to compare the dry and wet surfaces. To inspect the contact
line separately, disable `face.teeth.enabled` and use `--view lips`.

With `body.gender` the red changes from that of a woman to that of a man. It takes 16% of the tone of the skin for a woman and
45% for a man, and his lips are drier, with a softer border.

On the head island the mouth of `hm08` is about 66 pixels wide. That is too few pixels for a close view,
so the lips have an island of their own. The polygons around the mouth opening are a grid: rings of
38 polygons around the opening. When a model with the texture layout of `hm08` is loaded,
`human_core::skin::remap` moves the first 9 rings to a free place at the top right of the skin image
and makes them 4 times as large. The mouth is then about 264 pixels wide. The package file does not change.
The canvas of the lips is a window of the canvas of the head, 4 times as large, with a margin of 4 pixels
(`human_core::skin::atlas`).
The head island keeps its pixels of the lips: a proxy body has its own texture coordinates and shows those.
No program paints them. Each of those pixels gets the mean of the pixels of the island of the lips at the
same place of the body, so a proxy body shows the same lips.

`lips.ips` also has the mesh regions `upper_lip` and `lower_lip`. bevy-human gives the
triangles of each half of the island to the program, each with a place on the canvas of its lip:
across the canvas from the corner of the mouth to the center line, by the length along the lip of the
body at rest, and down the canvas by the ring. The program paints each lip as a flat strip of 256 by 144
pixels, 16 rows for each ring, and Infinite Props puts the strip on the triangles. The red of a lip thus
ends near one ring of the body, where the lip turns (ring 7 of `hm08`), for each shape that the modifiers
`mouth/...` and `sculpt/...` give the mouth. `draw(chart, ...)` of the program paints the skin around the lips on the canvas of the island.

The grooves of the lips are in the color, the roughness, the clear coat, the ambient occlusion, and the relief.
The red has no pores. The raised edge of the red is a part of the mesh: see [`sculpt/lip-border`](face.md#the-structure-of-the-face). Each regional draw paints its relief on the flat strip, and Infinite Props turns each direction with the
triangle that carries it. The layers `complexion`, `blush`, `age`, `freckles`, and `moles` have no program for the lips:
on the island a layer shows what its program of the head paints at the same place, 4 times as large.

A body with `surface.material` has no painted skin, but its lips and eyelids are on their islands too. The
material `human.core/materials/skin-default` has one color and no image, so nothing changes for it. A host
material with an image for the texture layout of `hm08` shows a wrong part of its image on the lips and the
eyelids.

## The eyelids

The lids keep [the line, the opening, and the crease](face.md#the-head-of-the-model) that the body shapes of `hm08` give them. The fit finds the line where
the skin comes out of the ball of the eye. There the lid touches the ball, its hidden root goes on into it, and a thin edge
gets a least height. `body.phenotype` changes the shape: an East Asian lid has no crease and covers a part of the inner corner.

The free edge of each lid turns toward the eye. The waterline uses the skin tone and a small
amount of pink. At the inner corner the lids stand off the ball: this is the place of the lacrimal caruncle.
The shade of the lids on the eye, and the tears that glint along the lower lid, are strips of the
[lashes](face.md#brows-and-lashes). They move with the lids.

The contact surface of the lid is curved. Its normals turn from the sphere toward the waterline.
The lower roughness and the optional clear coat make its reflection move with the camera and the light.
Use the painted skin for these local material properties. A custom `surface.material`
supplies its own maps.

On the head island each eye opening of `hm08` is about 28 pixels wide. The polygons around each eye
opening are a grid too: rings of 28 polygons. `human_core::skin::remap` moves the first 10 rings of each eye
to free places at the top of the skin image and makes them 3 times as large: the right eye at the left,
the left eye left of the lips. The island of the left eye is the mirror image of the island of the right eye.
The canvas of the eyelids is a window of the canvas of the head, 3 times as large, with a margin of 4 pixels.
The head island keeps its pixels of the eyes, and they get the mean of the pixels of the islands of the eyes, as the pixels of the lips do. `head.ips` paints only the soft shade of the lid and of the skin under the eye, which go on past the islands.

`lids.ips` has the mesh regions `upper_lid` and `lower_lid`. Each corner of a triangle has a place on the
canvas of its lid: across the canvas from the outer corner of the eye to the inner corner, by the length
along the lid of the body at rest, and down the canvas by the ring. The program paints each lid as a strip
of 256 by 160 pixels, 16 rows for each ring. Ring 0 goes inside the sphere to keep the surface
closed. Ring 1 carries the tear meniscus. Ring 2 is the waterline. Ring 3 holds the lash roots.
The fold of the upper lid is near ring 7. Both strips use the same tissue color at the two corners.
Features of one lid fade out toward the corners.
`draw(chart, ...)` of the program paints the skin around the eye on the canvas of the island.

The fold and the line of the lashes are in the color, the roughness, and the ambient occlusion. In the
relief the fold of the upper lid is a soft groove, which fades out toward the corners of the eye as the fold
does, and the edge of each lid has no pores and turns in toward the eye. The eye opening is a border of the
island, where the relief of the base goes to flat (see [seams](#seams)), so that turn is slight.
As on the lips, each layer without a program for the eyelids
shows what its program of the head paints at the same place, 3 times as large.

## The nostril and the nails

The nostril, the fingernails, and the toenails are mesh regions too: `head.ips` has `nostril`, `hand.ips` has
`little_nail`, `ring_nail`, `middle_nail`, `index_nail`, and `thumb_nail`, and `foot.ips` has `little_toe_nail`,
`fourth_toe_nail`, `middle_toe_nail`, `second_toe_nail`, and `big_toe_nail`. `hand_maps.ips` has the regions of `hand.ips`. The polygons around each of them are
rings around one vertex. bevy-human gives the program the polygons within 5 rings of that vertex, on each side;
the left side shows the mirror image. The canvas of each region is a disc of 200 by 200 pixels: the vertex is in the
middle, each ring of polygons is 20 pixels from the ring before it, and a corner is in the direction of its vertex
from the middle, turned so that the tip of the nail (for the nostril, the center line of the face) is at the right
edge. A circle of the canvas is thus one ring of the body. The four polygons around the vertex of a nail are the
plate of the nail for the index finger, the middle finger, the ring finger, the thumb, the second toe, and the big toe:
the edge of the plate is ring 1. The other nails have a plate of more polygons, so their programs give the plate an oval
of its own size in rings.

The nostril is dark inside, with shade where the wing of the nose meets the cheek. A nail is a pink plate with a pale
half-moon at its base, a light free edge, a thin cuticle line, and a darker fold of skin around it. Its plate is smooth
and glossy (a low roughness, a clear coat, and full reflection), and ambient occlusion shades the folds around it.
In the relief the skin turns into the nostril over a soft rim without pores, and the plate of each nail is flat,
without pores. The six nails whose plate is the four polygons around the vertex also have a small groove where the
cuticle and the folds at the sides meet the plate, and a free edge that lifts a little. A nail is about 10 pixels wide
in the skin image, so each of these is about one pixel wide.

## Features on a plane

Some features have a canvas that is a plane touching the base body at their middle, so they keep their shape
and their size where the texture layout stretches the skin, and go on over a seam of the layout.
Each is a mesh region. bevy-human gives the program the polygons around the middle that lie on the canvas and
do not face away from the plane, on each side, with each corner at its place on that plane
(`human_core::skin::decal`). The region thus ends where the body turns away, and a polygon that reaches past
the edge of the canvas is not in it: the paint of a feature ends inside its region, and a test checks that
for the body `hm08`.

| Region | Program of the base | Canvas | Side of the canvas on the body | Paint |
| --- | --- | --- | --- | --- |
| `areola` | `torso` | 192 by 192 | 80.4 mm | The areola, the nipple, and as relief the nipple and small bumps at the edge of the areola. |
| `elbow` | `torso` | 192 by 192 | 114 mm | Redder, drier skin on the back of the elbow, and wrinkles across it as relief. The arm is about 60 mm thick there, so the paint is a flat oval along the arm. |
| `navel` | `torso` | 96 by 96 | 40 mm | The shade of the navel. The middle of the canvas is on the centre line of the body, and each side shows the left half of the canvas. |
| `knee` | `legs` | 256 by 256 | 138 mm | Redder, drier skin on the knee, and wrinkles over the knee cap as relief. |

The relief of such a canvas has pores of its own and stands in for the relief of the skin under it, to a soft
edge. `blush_body.ips` has the regions `elbow` and `knee` too, and paints its blush on the same canvases.
`moles_body.ips` keeps the place of the areola on the canvas of the body, to put no mole on it.

A plane fits a feature that is small beside the bend of the body under it. The joints of the fingers, the
soft zones (the cheek, the nose, the ear, the armpit, the palm and the sole) and the long wrinkles of age
stay on the canvas of their region, which goes around the body.

## Seams

A seam is an edge of the body that has a place in the image at each side: the neck between the head and the body,
the wrists, the ankles, the cut along each arm and each leg, the sides of the fingers and the toes, the lips and the
mouth, the eyelids and the sockets. At each seam the colors of the base go to the mean of both sides
in a band of 8 pixels, and the relief of the base goes to flat. A layer over the base fades to nothing in 6 pixels
before the border of its island. The scalp goes on up to the border on both sides, and after it both sides go to
their mean once more. Thus no seam shows as a line, and the programs need no data about the seams.

## Material maps

The programs also paint material maps. A map tells the renderer how the skin reflects light,
and where light goes through the skin.

| Map | Painted skin |
| --- | --- |
| Normal | Shallow creases, deep folds, raised moles, the edge of the lips, and the nails. The pores are in the [fine relief](#fine-relief). |
| Roughness | Oily skin on the forehead and the nose is smoother. The palms, the soles, the elbows, and the knees are drier. The lips, the nails, the raised moles, and the wet skin of the mouth and the eyelids are smooth. A blush makes the warm skin a little smoother. |
| Ambient occlusion | Shade in the nostrils, the hollows of the ears, the corners of the mouth, the folds of the eyelids, the outer corners of the eyes, the navel, the armpits, the folds of the nails, the back of the mouth and of the eyelids, and the wrinkles of the layer `age`. |
| Pores and fine lines | How deep each of the two tiles of the [fine relief](#fine-relief) is at each place. |
| Clear coat and its roughness | A wet film on the lips, wettest in their middle, and on the skin of the mouth and the eyelids. A clear coat on the nails. |
| Subsurface scattering and thickness | The ear rim, nose wings, eyelids and lips let more light through than the cheeks. The forehead and chin have longer paths. The fingers keep a separate profile. |
| Specular reflection | Oily skin reflects more. The nails and the wet skin reflect the most. Only a GLB has this map: the plugin gives all skin the same reflectance. |

`tone.ips` gives the roughness and the specular reflection of plain skin. A pixel that no region owns
gets these values, and the neutral value of each other map. The base paints its maps through its mesh, as it
paints its colors. A layer changes the maps under it. Where the neutral value of a map is 255 (roughness,
specular reflection, ambient occlusion, the roughness of the coat, and thickness), the layer multiplies the map. A layer
that lies on the skin, as dirt and the roots of a beard do, multiplies one minus the roughness instead: it makes the skin duller.
Where the neutral value is 0 (clear coat, subsurface scattering, pores and fine lines), the larger value stays.
A layer goes to its neutral values at the border of its island, as its colors go to transparent.
At each seam the maps of both sides go to their mean, as the colors do.

The plugin packs the maps into two images for its shader:

| Image | Red | Green | Blue | Alpha |
| --- | --- | --- | --- | --- |
| `surface` | Ambient occlusion | Roughness | Pores | Fine lines |
| `tissue` | Wet film | Roughness of the film | Thickness | Share of light through |

A GLB has the maps as textures of its own material model; see [exports](exports.md#glb).

## Fine relief

A pore is smaller than a pixel of the skin image. So the pores and the fine lines are two tiles that
repeat over the skin: `pores.ips` paints round pores with grain between them, and `furrows.ips` paints the net of
fine lines that crosses the skin of the hand and the neck. `swell.ips` adds slow bumps of two to four millimetres to
both: from the distance of a portrait on, a pore is smaller than a pixel, and without the bumps a wide highlight looks like
wax. Each tile covers 40 mm of the body and has no visible border. The shader keeps this size on each part of the body, also where the texture layout stretches the
skin: the plugin measures the layout at each vertex. The shader lays each tile over the skin at two sizes, and
turns the second by a right angle, so no pattern repeats visibly. Far from the camera the relief that is
smaller than a pixel turns into roughness.

The programs of the base and of the layers decide where a tile shows. They write a color into the output of the kind
`emission`: red is the depth of the pores, and green is the depth of the fine lines. The nose and the
inner cheeks have deep pores. The forehead, the skin around the eyes, the neck and the hands have more lines. The lips and
the nails have none. The tiles are painted one time for each process.

## Lines of an expression

Raised brows fold the forehead, and a smile folds the skin beside the eyes. `expression.ips` paints these lines on one
image for all humans, over the forehead and the eyes. The shader lays it over the face as deep as the expression is
strong, and makes the folds of an older face deeper in the same place. The strength comes from the controls in
`HumanFacialPose`:

| Lines | Controls |
| --- | --- |
| The forehead over one brow | `LeftInnerBrowUp`, `LeftOuterBrowUp`, and the same with `Right` |
| Beside one eye, and under its lower lid | `LeftCheekUp`, `LeftLowerLidUp`, and the same with `Right` |

Young skin folds less: with a `body.age` of `0.5` the lines have less than half of the depth that they have from `0.8` on.
A change of the controls moves the lines in the same frame. The plugin writes the four values into the `MeshTag` of the body,
in six bits each, so the material stays the same: do not put a tag of your own on a body with painted skin. `SkinValues::folds` sets the depth
for one human, and `0` turns the lines off. A mesh without a skeleton and an exported file have no such lines.

The last eight bits of the tag say how far the lips are apart. The image has the shade of closed lips along the line
where they meet. In an open mouth it would be a black line above the teeth, so the shader takes it away as the lips part. Closed
lips look as they are painted.

The mesh of the teeth has a tag too. It says how much of the upper teeth the lip covers, and the shader darkens the crowns below
the edge of the lip. The strength of all shade in the mouth is `SkinValues::shelter`.

## Sharpness

The plugin paints the color with 4096 by 4096 pixels for every human that is not an NPC (a root whose
`HumanCharacter` has the kind `HumanCharacterKind::Npc`), so that freckles, small vessels and age spots stay sharp in a
close view. The resource `HumanSkinDetail` changes that:

```rust
app.insert_resource(HumanSkinDetail::None); // or Heroes (the default), or All
```

It applies to the humans that are built after the change. The other images keep 2048 by 2048 pixels.
Baked files and GLB files have a color image of 2048 by 2048 pixels.

## Light

The plugin draws the skin, the teeth and the tongue with `shading::SkinMaterial`: a Bevy `StandardMaterial`
with a shader of its own. It uses the lamps of the view (point, spot, directional and rectangle lamps) with
their shadows, the ambient light, environment maps and irradiance volumes, ambient occlusion, fog, exposure and
tone mapping. It needs no pass of its own.

- **Light spreads in the tissue.** Red light comes out about 2 mm from where it enters, green and blue light
  much nearer. The shader spreads the light of each lamp around the bend of the surface, with one width for each color. So the
  edge between light and shade is soft and warm, and a small part such as the nose is softer than the forehead. The plugin
  writes the bend at each vertex into `UV_1`. Red light also sees less of the relief than blue light.
- **The edge of a shadow** is as wide as the lamp makes it, and red light goes farther into the shade. Give each
  lamp a `radius`: a lamp of the size of a point gives hard shadows. For each lamp the shader takes 11 samples of the shadow map,
  and 16 more where the edge of a shadow is near. To know how far away an object is, a point lamp needs the feature
  `experimental_pbr_pcss` of Bevy. Without it the shader takes the distance of a nose, 2 cm.
- **Two highlights.** The oil on the skin gives a tight highlight over a wide soft one, with a reflectance of
  0.028. The tight one is white. The wide one has some of the color of the skin, so it does not lie on dark skin like
  dust. Where the relief changes inside one pixel, the highlight gets wider and does not flicker.
- **Light through thin parts.** A lamp behind an ear makes it glow. For spot and directional lamps with shadows the shadow
  map gives the way through the tissue. For the other lamps the thickness map does.
- **Folds and shade.** The painted ambient occlusion also keeps lamps at a flat angle out of a fold. In the shade a face
  lights itself: the light of the surroundings takes some of the color of the skin there. With a depth prepass, a ray
  that reflects at a flat angle and meets the body finds no surroundings, so no bright line runs along a lip or the jaw.
- **The wet film** of the lips, the edges of the eyelids, the inside of the mouth, the teeth and the tongue reflects as a
  smooth layer over the tissue.

In a close-up at 1920 x 1080 with three lamps, where a head fills the height of the picture, the skin takes about 1.1 ms on the GPU of an
Apple M5. A standard material takes 0.6 ms. [Performance](performance.md#painted-skin) tells how this was measured.

`SkinValues` has the numbers behind this: `SkinValues::BODY` and `SkinValues::MOUTH`. A host can change them for one
human in its `SkinMaterial` asset.

## Run time

The plugin and the tools paint the skin while they build the human. A run of the programs paints the tone first;
each other program gets that tone as the input `tone`, the side (`0` right, `1` left) as `side`, `body.age` as `age`, and `body.gender` as `gender`.
At most four programs run at the same time. The images do not depend on the number of threads, and the
same recipe gives the same bytes on each platform.

The registry of the plugin keeps the painted skins of the most recent humans, up to 320 MiB
(two skins with the fine color, or four without it). A human that is built again for new clothes or a new pose gets its skin from there.
`HumanPackageRegistry::with_skin_memory` changes that limit; `0` keeps no skin.
`human_tool` paints at each call.

A painted skin has five images of 16 MiB: the color, the normal directions, and three images of material maps.
A fine color has 64 MiB in place of 16 MiB. The plugin packs the three images of maps into two, and adds the mip levels
of each image on the CPU: a third more.
See [performance](performance.md) for the paint time.

The same painter runs the face parts and the skin: without the feature `ips`, give your own runtime to
`human_face::set_painter`. See [face parts](face.md#build-conditions).

## Programs

The sources are in `assets/ips/skin`. `scripts/build-ips.sh` compiles each source with an asset into
`crates/human_core/programs/skin`. The library `skin.ips` supplies the skin tones.
The library `tissue.ips` supplies the path and transmission profile for the three face charts.

| Program | Layer | Canvas |
| --- | --- | --- |
| `tone.ips` | (first) | 1 by 1: the skin tone |
| `head.ips`, `head_maps.ips`, `torso.ips`, `legs.ips`, `hand.ips`, `hand_maps.ips`, `foot.ips`, `mouth.ips`, `socket.ips`, `lips.ips`, `lids.ips` | base | Their region |
| `complexion_head.ips`, `complexion_head_maps.ips` | `complexion` | Head |
| `blush_head.ips`, `blush_body.ips`, `blush_hand.ips` | `blush` | Head, body, hand |
| `age_head.ips`, `age_head_maps.ips`, `age_hand.ips` | `age` | Head, hand |
| `freckles_head.ips`, `freckles_body.ips`, `freckles_hand.ips` | `freckles` | Head, body, hand |
| `moles_head.ips`, `moles_body.ips` | `moles` | Head, body |
| `stubble.ips`, `stubble_maps.ips` | `stubble` | The chart of the beards, on the head, the lips and the body |
| `pores.ips`, `furrows.ips`, `swell.ips` | (tiles) | 1024 by 1024: 40 mm of fine relief |
| `scalp.ips` | `scalp` | The scalp chart, on the head |
| `dirt_head.ips`, `dirt_head_maps.ips`, `dirt_body.ips`, `dirt_hand.ips`, `dirt_hand_maps.ips` | `dirt` | Head, body, hand with the nails |
| `expression.ips` | (one image) | 1024 by 1024: the forehead and the eyes, with both halves of the face |

Rules for a program of the skin:

- It declares the inputs `tone` (color), `side`, `age`, and `gender` (numbers), and the inputs of its layer.
  Each base program also declares `lips` and the inputs from `Region::inputs`. A test compares
  these names with the compiled program.
- It paints the canvas of its region in `draw(chart, width = ..., height = ...)`. The base is opaque. A program
  of another layer adds `blend = surface.source_over` and is transparent where it paints nothing.
- A layer that is painted for each side forks the streams of the places of its marks on `side`.
  The streams that roll the family of the layer (how many, which color) do not fork, and have the same name
  in each program of the layer, so both sides and all regions agree.
- The relief is a normal output: red is `x` to the right, green is `y` up, blue is `z` to the viewer.
  Keep the relief of large canvases unsmoothed: a smoothed normal is several times slower to paint.
- The material maps are outputs of the kinds `roughness`, `specular`, `ao`, `clearcoat`,
  `clearcoat_roughness`, `subsurface`, and `thickness`. bevy-human ignores the other kinds on the skin.
  A grey gives the value. The output of the kind `emission` places the fine relief: red for the pores, green for the lines.
- A program that paints only colors (`Paints::Color` in `human_core::skin::LAYERS`) can have a canvas of twice the size
  of its region. A program that paints only maps (`Paints::Maps`) has the canvas of its region, and its color only marks
  the pixels that it paints.
- Colors come from the tone: `skin.ips` multiplies the tone with a filter for blood, sun, shade or pigment. So
  each mark fits very light and very dark skin. The material `Skin` of `skin.ips` has the greys, for example `rough` for plain skin
  and `rough_lip` for the lips.
- Each base program paints the roughness and the specular reflection on its full canvas. A layer paints
  its maps only at its marks: the rest of each map has the neutral value of its kind.
- The two programs of the body base sample their noise in the coordinates of the full body canvas,
  so the four rows that they share are the same.

After a change, check each seed with the [iprop-asset skill](https://github.com/jCzachor6/iprop-asset-skill),
compile, and run the tests:

```sh
scripts/build-ips.sh path/to/sdk/bin/ipc
cargo test --locked -p human_core -p human_face
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --features ips --test skin -- --ignored
```

The script writes one hash of all skin sources. A test fails when a source changed and the script did not run.

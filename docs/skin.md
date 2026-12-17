# Painted skin

The body of a human gets a skin that [Infinite Props](https://infiniteprops.dev) programs paint
when the human is built: a color image, a normal image, and material maps of 2048 by 2048 pixels,
in the texture layout of the MakeHuman II `hm08` body. No package holds this skin.

The skin is a base and four layers over it. The base gives the tone and the features of each part
of the body: lips, eyelids, nose, ears, nails, palms and soles, areolas, the inside of the mouth and
of the eyelids, pores, and lines on the lips and the knuckles. The layers add blush, age marks,
freckles, and moles. Each layer has its own seed, inputs, and switch.

## Recipe

```json
"skin": {
  "seed": 7,
  "inputs": { "tone": "#c58c6a", "lips": "#a8564f" },
  "layers": {
    "freckles": { "seed": 3, "inputs": { "amount": 0.8 } },
    "moles": { "enabled": false },
    "age": { "inputs": { "strength": 0.6 } }
  }
}
```

Each field is optional. A recipe without a `skin` section gets the painted skin with the seed of the face,
and all layers on.

| Field | Default | Function |
| --- | --- | --- |
| `skin.seed` | `face.seed` | The seed of the skin, and of each layer that has no seed of its own. One seed thus gives a full look: the face parts and the skin. |
| `skin.inputs.tone` | Rolled | The skin tone, as `#rrggbb`. Without it the seed rolls a tone from very light to very dark skin, with the same probability for each part of that range. |
| `skin.inputs.lips` | Rolled | The color of the lips. Without it the lips have a color of the tone, with a small change from the seed. The inside of the mouth follows the lips. |
| `skin.inputs.lip_fullness` | Rolled | How far the red of the lips goes, from `0` to `1`. With `0.5` it ends where the lip of the body turns. |
| `skin.inputs.lip_gloss` | Rolled | How wet the lips are, from `0` (dry) to `1` (a full wet coat). |
| `skin.inputs.lid_shade` | Rolled | How dark and brown the upper eyelids are up to their fold, from `0` to `1`. |
| `skin.inputs.under_eye` | Rolled | How dark and cool the skin under the eyes is, from `0` to `1`. |
| `skin.layers.<layer>.enabled` | `true` | `false` removes the layer. |
| `skin.layers.<layer>.seed` | `skin.seed` | The seed of this layer only. |
| `skin.layers.<layer>.inputs` | Empty | Values that replace what the seed selects. |

| Layer | Inputs | Sides | What it paints |
| --- | --- | --- | --- |
| `blush` | `strength` (`0` to `1`), `tint` (color) | The same on both sides | Redder cheeks, nose, ears, chin, shoulders, elbows, knees, buttocks, and knuckles. The seed rolls a light blush for most humans. |
| `age` | `strength` (`0` to `1`) | Each side | Wrinkles as relief (forehead, between the brows, the corners of the eyes, under the eyes, from the nose to the mouth, from the mouth down, over the upper lip, the neck, the knuckles) and brown age spots on the face and the back of the hands. Without `strength`, the strength follows `body.age`: nothing before about 40 years, the full strength at the highest age. |
| `freckles` | `amount` (`0` to `1`), `tint` (color) | Each side | Freckles on the nose and the cheeks, the forehead, the arms, the shoulders, the upper back and chest, the backs of the hands, and the shins. Without `amount`, about half of the seeds have no freckles. |
| `moles` | `amount` (`0` to `1`) | Each side | Small dark moles on the head and the body, most of them a little raised, and for about one seed in eight a birthmark on one side. |

A layer that is painted for each side has a second run for the left side, with other places
for its marks. The number of the marks and their color are the same on both sides.
A layer that is the same on both sides is painted one time, and the left side shows its mirror image.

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
| Head | 690 by 730 | `head` | The face looks to the right: the center line of the face is the right edge, the top of the head is at the top. About 2.3 pixels for each millimeter on the face. |
| Body | 766 by 1720 | `torso` (rows 0 to 1051), `legs` (rows 1047 to 1720) | The neck at the top, the arm at the top left, the back at the left edge, the center line of the front at the right edge, the legs at the bottom. About 1.1 pixels for each millimeter. The base is two runs at the same time: `torso` gets the triangles above row 1049 and `legs` those below it, and a polygon that crosses that row is cut there. The layers paint the full canvas. |
| Hand | 403 by 389 | `hand` | The palm and the palm side of the fingers at the top left; the back of the hand at the bottom right. |
| Foot | 352 by 336 | `foot` | The outer side at the top left, the top of the foot in the middle, the sole at the right, the toes at the bottom. |
| Mouth | 175 by 264 | `mouth` | The inside of the mouth: the lips at the bottom and at the left edge, the back of the mouth at the top. |
| Socket | 142 by 184 | `socket` | The inside of the eyelids: the edge of the lids at the edge of the oval. |
| Lips | 225 by 347 | `lips` | The lips and the skin around them, four times as large as on the head: the center line at the right edge, the upper lip at the top. See [the lips](#the-lips). |
| Lids | 279 by 201 | `lids` | The eyelids of the right eye and the skin around them, three times as large as on the head: the outer corner of the eye at the left, the brow at the top. See [the eyelids](#the-eyelids). |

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
ends at one ring of the body, where the lip turns (ring 7 of `hm08`), for each shape that the modifiers
`mouth/...` give the mouth. `draw(chart, ...)` of the program paints the skin around the lips on the canvas of the island.

The fine lines of the lips are in the color, the roughness, the ambient occlusion, and the relief, where
they are grooves. The relief of a lip also has a slight ridge along the edge of the red, and no pores on the
red. Each regional draw paints its relief on the flat strip, and Infinite Props turns each direction with the
triangle that carries it. The layers `blush`, `age`, `freckles`, and `moles` have no program for the lips:
on the island a layer shows what its program of the head paints at the same place, 4 times as large.

A body with `surface.material` has no painted skin, but its lips and eyelids are on their islands too. The
material `human.core/materials/skin-default` has one color and no image, so nothing changes for it. A host
material with an image for the texture layout of `hm08` shows a wrong part of its image on the lips and the
eyelids.

## The eyelids

On the head island each eye opening of `hm08` is about 28 pixels wide. The polygons around each eye
opening are a grid too: rings of 28 polygons. `human_core::skin::remap` moves the first 10 rings of each eye
to free places at the top of the skin image and makes them 3 times as large: the right eye at the left,
the left eye left of the lips. The island of the left eye is the mirror image of the island of the right eye.
The canvas of the eyelids is a window of the canvas of the head, 3 times as large, with a margin of 4 pixels.
The head island keeps its pixels of the eyes, and they get the mean of the pixels of the islands of the eyes, as the pixels of the lips do. `head.ips` paints only the soft shade of the lid and of the skin under the eye, which go on past the islands.

`lids.ips` has the mesh regions `upper_lid` and `lower_lid`. Each corner of a triangle has a place on the
canvas of its lid: across the canvas from the outer corner of the eye to the inner corner, by the length
along the lid of the body at rest, and down the canvas by the ring. The program paints each lid as a strip
of 256 by 160 pixels, 16 rows for each ring. Ring 0 is the edge of the lid at the eye, ring 1 the line
where the lashes grow, and the fold of the upper lid is near ring 7. Both lids end at the two corners of
the eye: there both strips paint the same, and what only one lid has fades out toward the corners.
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
`fourth_toe_nail`, `middle_toe_nail`, `second_toe_nail`, and `big_toe_nail`. The polygons around each of them are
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
before the border of its island. Thus no seam shows as a line, and the programs need no data about the seams.

## Material maps

The programs also paint material maps. A map tells the renderer how the skin reflects light,
and where light goes through the skin.

| Map | Painted skin |
| --- | --- |
| Roughness | Oily skin on the forehead and the nose is smoother. The palms, the soles, the elbows, and the knees are drier. The lips, the nails, the raised moles, and the wet skin of the mouth and the eyelids are smooth. A blush makes the warm skin a little smoother. |
| Specular reflection | Oily skin reflects more. The nails and the wet skin reflect the most. A freckle reflects a little less, as in the reflection maps of scanned skin. |
| Ambient occlusion | Shade in the nostrils, the hollows of the ears, the corners of the mouth, the folds of the eyelids, the outer corners of the eyes, the navel, the armpits, the folds of the nails, the back of the mouth and of the eyelids, and the wrinkles of the layer `age`. |
| Clear coat and its roughness | A wet film on the lips, wettest in their middle, and on the skin of the mouth and the eyelids. A clear coat on the nails. |
| Subsurface scattering and thickness | Light through the ears, the nose, and the fingers. |

`tone.ips` gives the roughness and the specular reflection of plain skin. A pixel that no region owns
gets these values, and the neutral value of each other map. The base paints its maps through its mesh, as it
paints its colors. A layer changes the maps under it. Where the neutral value of a map is 255 (roughness,
specular reflection, ambient occlusion, the roughness of the coat, and thickness), the layer multiplies the map.
Where the neutral value is 0 (clear coat and subsurface scattering), the larger value stays.
A layer goes to its neutral values at the border of its island, as its colors go to transparent.
At each seam the maps of both sides go to their mean, as the colors do.

The plugin puts the maps on the material of the body. The roughness and the ambient occlusion need no feature.
The specular reflection, the clear coat, and the light through thin parts need the feature `material-maps`
of `bevy_human` (see [integration](integration.md#1-dependency)). The light through thin parts is diffuse
transmission: a mesh with diffuse transmission gets the Bevy component `TransmittedShadowReceiver`, so the light
that goes through an ear has shadows. A GLB has the maps as textures; see [exports](exports.md#glb).

## Run time

The plugin and the tools paint the skin while they build the human. A run of the programs paints the tone first;
each other program gets that tone as the input `tone`, the side (`0` right, `1` left) as `side`, and `body.age` as `age`.
At most four programs run at the same time. The images do not depend on the number of threads, and the
same recipe gives the same bytes on each platform.

The registry of the plugin keeps the painted skins of the most recent humans, up to 320 MiB
(four skins). A human that is built again for new clothes or a new pose gets its skin from there.
`HumanPackageRegistry::with_skin_memory` changes that limit; `0` keeps no skin.
`human_tool` paints at each call.

A painted skin has five images of 16 MiB: the color, the normal directions, and three images of material maps.
The plugin adds the mip levels of each image on the CPU: a third more.
See [performance](performance.md) for the paint time.

The same painter runs the face parts and the skin: without the feature `ips`, give your own runtime to
`human_face::set_painter`. See [face parts](face.md#build-conditions).

## Programs

The sources are in `assets/ips/skin`. `scripts/build-ips.sh` compiles each source with an asset into
`crates/human_core/programs/skin`. The file `skin.ips` has no asset: it is the library of tones that each
program imports.

| Program | Layer | Canvas |
| --- | --- | --- |
| `tone.ips` | (first) | 1 by 1: the skin tone |
| `head.ips`, `torso.ips`, `legs.ips`, `hand.ips`, `foot.ips`, `mouth.ips`, `socket.ips` | base | Their region |
| `blush_head.ips`, `blush_body.ips`, `blush_hand.ips` | `blush` | Head, body, hand |
| `age_head.ips`, `age_hand.ips` | `age` | Head, hand |
| `freckles_head.ips`, `freckles_body.ips`, `freckles_hand.ips` | `freckles` | Head, body, hand |
| `moles_head.ips`, `moles_body.ips` | `moles` | Head, body |

Rules for a program of the skin:

- It declares the inputs `tone` (color), `side`, and `age` (numbers), and the inputs of its layer;
  the base also declares `lips`. A test compares them with the table `human_core::skin::LAYERS`.
- It paints the canvas of its region in `draw(chart, width = ..., height = ...)`. The base is opaque. A program
  of another layer adds `blend = surface.source_over` and is transparent where it paints nothing.
- A layer that is painted for each side forks the streams of the places of its marks on `side`.
  The streams that roll the family of the layer (how many, which color) do not fork, and have the same name
  in each program of the layer, so both sides and all regions agree.
- The relief is a normal output: red is `x` to the right, green is `y` up, blue is `z` to the viewer.
  Keep the relief of large canvases unsmoothed: a smoothed normal is several times slower to paint.
- The material maps are outputs of the kinds `roughness`, `specular`, `ao`, `clearcoat`,
  `clearcoat_roughness`, `subsurface`, and `thickness`. bevy-human ignores the other kinds on the skin.
  A grey gives the value. The material `Skin` of `skin.ips` has the greys, for example `rough` for plain skin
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

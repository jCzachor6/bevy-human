# Hair and beards

Seven hairstyles and six beards fit any head of the hm08 model. A static portrait needs no rig. With a
rig, the hair follows the head and a beard follows the face, and with `hair.motion` or `beard.motion` the
[solver](#motion) moves long hair on the GPU. The hair material of `bevy_human_hair` shades the strips.

## Styles

| `hair.style` | Curl | Structure that every seed and curl keeps | Example |
| --- | --- | --- | --- |
| `loose_waves` | 0.35 | A part beside the middle that falling hair closes at the crown. The hair stands one to two centimeters above the head and hangs in locks before and behind the shoulders. Thin locks frame the face. | `hair-loose-waves` |
| `textured_crop` | 0.20 | A whorl near the crown. Many thin locks run to the front together; the sides, the sideburns and the nape are short. | `hair-textured-crop` |
| `woven_braid` | 0.25 | A part, a fringe beside the brow, and three strands that cross in turn down to a band and a loose tuft. | `hair-woven-braid` |
| `tied_tail` | 0.30 | Roots that point to a high tie. The tail opens below its band. The hair begins softly at the forehead, and hairs stay loose at the temples, the ears and the nape. | `hair-tied-tail` |
| `tight_coils` | 0.85 | Clusters of coils with their own radius, pitch, phase and length around a dense middle. | `hair-tight-coils` |
| `low_knot` | 0.30 | A part beside the middle. The hair sweeps in loose arcs over the temples and the ears to a low tie at the nape, with a short full tail. Thin locks escape at the temples, the ears and the nape. | `hair-low-knot` |
| `half_tail` | 0.35 | A part beside the middle. The hair of the upper head falls to the temples and goes back above the ears to a tie. The rest hangs loose before and behind the shoulders, and three full, softly waved locks on each side frame the face. | `hair-half-tail` |

The examples are recipes in `assets/humans/`. Each one walks, wears the casual suit and asks
for hair motion. The seed varies the part, the groups, the ends and the stray hairs. The
length, density and curl of the recipe act within the style. A recolor keeps the seed and the
geometry. A change of the hair keeps the body, the face and every other image.

A build has 500 to 1,300 guides and at most 55,000 triangles, whatever its seed, length, density
and curl are. Much long hair has the rows of its strips farther apart to stay in this budget.

### Beards

`beard` has the fields of `hair` and styles of its own. Without it the face is clean shaven. A beard takes the
gray of the hair and its colour, a little lighter and warmer, unless it sets them. Below coiled hair it is coiled.

| `beard.style` | Curl | What grows |
| --- | --- | --- |
| `stubble` | 0.00 | Hairs of 2 mm on the cheeks, the chin, the lip and the throat |
| `short_beard` | 0.10 | A trimmed beard: 10 mm at the chin, 6 mm on the jaw, 2 mm at the borders |
| `full_beard` | 0.20 | Up to 21 mm at the chin, with a moustache over the edge of the lip |
| `long_beard` | 0.30 | A full beard with locks that hang before the chest. With `beard.motion` the solver moves them |
| `moustache` | 0.10 | From the nose to the lip and past the corners of the mouth |
| `goatee` | 0.10 | The moustache, the chin and the line between them |

It is the growth of an adult man: closed, high on the cheek, with a sideburn of two to three centimeters that joins the
hair of the head, and down the throat to the Adam's apple with a rough border. A `density` below 1 makes it thinner,
lower on the cheek and patchy, with bare places beside the tuft under the lip.

The hairs follow one flow: down and slightly back on the cheeks and the chin, and from the middle to both sides over the
lip. Below lie strips with 21 separate hairs each, flat on the skin. Over them grow up to three thousand single hairs,
each with its own tone and gray. The skin below has the layer [`stubble`](skin.md#recipe), which
`human_core::hair::rooted_skin` switches on, so the border fades from a shadow over short hairs to full ones. A man
without a beard has the faint shade of a shaved one, and a woman has none.

A beard is a surface of its own, `HumanPart::Beard`, so a helmet can hide the hair and leave the beard. It has about
20,000 triangles, the longest beard up to 25,400, and shares the fiber images with the hair of the same seed.

## Inspect the hair

Build the preview once. The following view uses the original 1280 × 900 camera record of a
portrait and its reference lighting. Run the commands from the workspace root.

```sh
cargo build --locked -p human_preview
mkdir -p screenshots/hair

target/debug/human_preview --human assets/humans/loose-waves-01.human.json \
  --package-root assets/packs --view face --lighting reference --light-yaw 0 --paused \
  --focus 2.7939677238464355e-09,1.304043173789978,0.020387746393680573 \
  --distance 0.48855891823768616 --yaw 0 --pitch 0 \
  --screenshot screenshots/hair/01.png --once

target/debug/human_preview --human assets/humans/hair-woven-braid.human.json \
  --package-root assets/packs --view face --paused --yaw 180 --light-yaw 180
```

Omit `--screenshot` and `--once` to orbit the head. Press **G** or use `--mode hair`
to hide attachments and show the rest guides. The red line shows the front seam.
The cyan lines show the root positions and normals. Their spacing shows the density.
Labels identify a sample of the guides. The dots on each line show the fitted knots.
Use `--mode hair --hair-guide 1027` to follow one guide.

Use `--part human.hair/parts/scalp --isolate` to inspect the batched strips.
In a game, use `HumanPart::Hair` with `HumanHiddenParts` to hide the same surface. The beard is
`human.hair/parts/beard` and `HumanPart::Beard`.
The generated ID is internal. Do not add a package pin for it.

## Chart 1

![Guide roots and landmarks on the unwrapped scalp](hair-scalp.svg)

The chart uses the original body triangles. The axes of the unmodified head define
an ellipsoid. The center is 0.037 head widths forward of the midpoint of the ear
landmarks. One head width is the distance between those landmarks.

U is the angle about the vertical axis in turns. U starts at the forehead and increases
toward the human's left (+X). U = 0 and U = 1 share the front seam. V is the angle
from the top of the ellipsoid divided by π. All U values meet at V = 0. The fitter
projects these angles onto a disk before it finds the triangle. Thus a triangle can
cross the seam. The skin texture coordinates have no effect on a root.

| Reference landmark | Logical vertices | Approximate chart coordinates (U, V) |
| --- | --- | --- |
| Front center | 983 | (0, 0.335) |
| Left and right temples | 7041, 272 | (0.177, 0.458), (0.823, 0.458) |
| Left and right ear tops | 7675, 979 | (0.259, 0.5), (0.741, 0.5) |
| Crown vertex | 881 | (0, 0.045) |
| Nape | 5266 | (0.5, 0.738) |

Bind each root once on the reference chart. Evaluate its barycentric weights on
the morphed positions and skin weights. The local normal follows the fitted scalp.
The unmasked body or fitted proxy supplies clearance. Hair changes the full bounds.
It leaves body dimensions and the feet origin unchanged.

## The chart of the beard

`human_core::hair::BeardChart` unrolls the lower face of the reference head flat like a mask: chin, jaw, cheeks,
upper lip and neck. The mouth is a hole in it. X runs to the left of the human and Y from the nose over the chin to
the neck, in head widths along the skin. A length on the chart is within a third of the length on the skin, and most are
within a tenth. [face.ips](../assets/ips/hair/face.ips) describes the chart for programs: the borders of a beard on
the cheek and the neck, the lip, the tuft below the mouth, and how dense a full beard is at each place. Programs that
paint the skin can import the same library. `scripts/beard-chart.py` made the table of the chart from the reference
mesh.

A root of a beard is a place on this chart. The unit square of the layout covers X from -1.2 to 1.2 and Y from -0.2 to
1.1. The first knots of a guide are places on the chart too, with a height above the skin there, so a beard lies on every
jaw. The optional list `free` tells for each guide the first knot that leaves the skin and the first one that hangs. A
knot that left the skin goes on in the frame of the place where it left. A hanging knot counts from the lowest point of
the chin: to the left, down, and forward.

The bones of the jaw and the lips move the skin of the face. Each point of a hair takes the influences of the skin
below it, so a beard follows speech and every expression.

## Layout 1

Each style is one program in [assets/ips/hair](../assets/ips/hair) that imports
[layout.ips](../assets/ips/hair/layout.ips). The runtime reads six root outputs of type
`list point`, and two more that a program can leave out. Use the same
[fixture](../crates/bevy_human_hair/tests/layout_v1.rs) for a host that supplies the data.

| List | Rows | Pair |
| --- | --- | --- |
| `roots` | Per guide | U and V in [0, 1] |
| `groups` | Per guide | Unique guide ID and shared lock ID |
| `ranges` | Per guide | First knot index and knot count |
| `shape` | Per guide | Layer and fiber tile |
| `path` | Per knot | Offset across the root and offset down the scalp |
| `profile` | Per knot | Outward lift and half-width |
| `free` (optional) | Per guide of a beard | The first knot that leaves the skin, and the first one that hangs |
| `ties` (optional) | Per guide | Bundle from 1, or 0 for loose hair, and the knot at the tie |
| `bands` (optional) | Per band | Bundle and the knot that a lock of hair winds around |

Offsets and widths are in head widths. At the root, all three offsets are zero.
The first segment sets the growth direction. The across axis follows increasing U.
The down axis is the cross product of the across axis and the outward normal.
Use consecutive ranges from index zero. Each guide has 2 to 64 knots. A layout
has at most 6,144 guides and 8 bundles. Layers 0 to 3 are the root layer, main strips, wisps
and individual strands. A lock ID marks the guides that travel together. A root can lie up to
0.08 radians outside the scalp: it grows from the nearest point of it.

A program draws on one standard head: an ellipsoid with half axes of 0.5, 0.64 and 0.64 head
widths across, up and forward. The fitter moves the whole drawing to the real head with one
smooth field, which it takes from the scalp vertices. Below the head the field stays constant.
Then the body pushes out what lies inside it, and the knots beside a correction share it.
Loose hair bends in an arc: the fitter spreads a sharp corner over the knots beside it. Coils
keep their turns.

Each guide becomes one or more strips. A guide of the main layer is a round lock: a broad strip
below, two narrow ones that lean to its sides, and a few separate hairs on top. The strips have rows
only where the hair bends or changes its width. Where a strip turns over, it gets narrow and goes on, so it
has no gap. Where hair turns back over a tie, the strip repeats a row with its other side to the
outside.

All guides of a bundle have the same tie knot. From the tie on, knot `k` of each guide lies
beside knot `k` of the others. The fitter pushes that part as one piece, so a tail or a braid
keeps its section on every body. `HairBundle` holds the axis from the tie on, its radius
at each knot and one set of bone influences for the bundle. A band belongs to its bundle.

## Roots

The skin under the hair has the layer [`scalp`](skin.md#recipe) in the colour of the hair. It is
almost as dark as the hair, so a gap between two locks does not show, and it gets lighter toward the
outline and on both sides of the part. Its program shares the outline and the part with the hair
programs and gets their seed. `human_core::hair::rooted_skin` fills in what the recipe does not
set, so a new colour of the hair paints the skin again.

Every style has the same outline, from tables in `layout.ips`: around the forehead, back at the temple, down
before the ear, over the ear and down to the nape. Small bays make it uneven, and different on both sides. They
are larger in `tied_tail`, which shows the whole outline, and there the painted roots end behind it. The
body tells how far it goes back at the temples: a little on a woman, more on a man, and most on an old one. A
man has a sideburn, which meets the beard before the ear.

The hair has no line where it begins. [hairline.ips](../assets/ips/hair/hairline.ips) draws the first
two centimeters of long hair: strips whose fibers leave the skin one after another, and single short
hairs before them. Beside a part and in front of tied hair these hairs have all lengths. It combs them
as the style does: away from the part or to the tie. The crop draws its own, with the flow out of its
whorl. At the forehead its hairs run side by side, and their tips lie evenly over the last centimeter,
so the fringe has no teeth. The locks of every style begin one after another behind the outline, and
narrow. The part wavers, and in places the hair crosses it.

## Fiber maps

[fibers.ips](../assets/ips/hair/fibers.ips) draws one 3072 × 512 atlas of twelve tiles: a dense
lock, a lock that splits, a few separate hairs, curls, a single strand, bound hair, thin tufts, the
ribbon of a coil, the hairline, the straight and the coiled hair of a beard, and stray hairs. `layout::tile` names
their numbers. The root is at the top. The program supplies each tile rectangle in pixels. Leave
the gutters outside the UV range. Four atlas seeds serve all heads.

A tile holds small locks: groups of fibers that lie together, meet toward their tip and end at their
own length. The fibers lie at three depths. Dark ones close the tile from below, and few bright ones
run on top. Fibers side by side form bunches with a common tone, depth and tilt of the highlight. A
bunch is about as wide as the strands that the eye sees at the distance of a portrait. The sides of
a strip are ragged, so two strips that lie together show no border.

The program draws the same fibers once for each value, and `FiberMap` names the images: the color with
the coverage, the normal, the occlusion image and the anisotropy. The occlusion image holds the depth of
the fiber in its tile, the gray rank, the value of the small lock and the grain, most of which is
that of the bunch. The renderer packs what the material reads into two images. With block
compression they take 4.2 MB, and every actor with one of the four atlases shares them.
A pigment edit keeps the geometry and the images.

## Material

`HairMaterial` replaces the standard material on the hair surface. It uses every light of the
Bevy view: directional, point, spot and rectangular lights with their shadows and contact
shadows, the environment map of the view, reflection probes, irradiance volumes, the ambient
light and the ambient occlusion, and also the exposure, the fog and the tone mapping. It does
not need the face `material-maps` feature.

- Hair and skin match under any light: a ball of gray hair is as bright as a matt ball of the
  same gray, within a tenth under most lights. The [light test](../crates/bevy_human_hair/tests/light.rs)
  compares them under each kind of light. The lobes of `fiber.wesl` serve lamps and
  surroundings alike: `light.wesl` samples the environment map on the cone of the reflections
  and weighs each sample like a lamp in that direction.
- Each fiber has a narrow white reflection, a broader reflection in the color of the
  hair, and a little transmitted light at thin edges against the light. The rest comes back
  matt, from the side of each lock that faces the light, so a head of hair has a bright and a
  dark side. The surroundings give a hair less white shine than a lamp does, because the hairs
  around it take much of it. Dark hair keeps more: the shine is most of what the eye sees there.
  Roughness, cuticle tilt and shine vary between bunches of fibers, small locks and strips, so a
  highlight breaks up into strands. Where a pixel holds fibers with different directions or
  tilts, the reflection widens instead of flickering.
- The atlas direction passes through the fitted frame of each strip: U across the strip,
  V from the root to the tip. Both faces use the frame of the front face.
- `strand_attributes` recovers the frame, the distance from the root and a group value
  from the surface alone, so a baked human shades like a fresh build. It also fits a
  shell to the roots: a sphere that continues as a vertical cylinder below its center.
  Below the jaw its normals turn to the front and the back, as hair lies there on a torso
  that is wider than deep.
  The vertex color holds the shell normal in the frame of the vertex, so it follows
  skinning, and the light that reaches the vertex through the hair above it. A map of the
  shell with cells of 4 mm holds the height of the outer hair within 6 mm of each cell.
  Half of the light remains 6 mm below that height, and fibers pass a part of the rest on. That
  part takes the color of the hair, so the depths of brown and red hair are warm.
- Strips lie at an angle to the hair around them, often by more than a reflection is
  wide. `strand_attributes` turns the frame of each strip toward the direction of the hair
  within 12 mm, so a highlight crosses the strips. A strip that lies across the hair around
  it keeps its direction and loses most of its shine. Long hair also loses shine toward its
  worn ends. The length of the shell normal holds both values.
- A light with shadows gives a soft shadow near the outer hair and a strong one deep in the
  hair, at the roots and under overlapping locks: the shadow map tells how much hair the light
  crosses. The default bias of a Bevy shadow map is 2 cm, more than the hair is deep, so every
  light also fades with the depth below the outer hair: faster at an angle, and faster in dark
  hair than in light hair. Light from inside the shell fades. The same bias lets light through
  thin hair to the skin below it. Contact shadows draw the locks that a shadow map misses.

Color: the tint of the recipe; without one, the tint of the brows; without that, a
color of the brow palette rolled from the brow seed. The hair never changes the brows or
the lashes. The tint is the mean of the hair. Its roots are darker and its ends lighter, by almost a
third on hair longer than 30 cm and hardly on short hair. The darkest locks are less than half as
bright as the lightest. The small locks inside them differ less, and the fibers least: each keeps
one value of the atlas along its whole length. Pigment takes light by its amount: a dark place has
more of the same pigment and is richer in color, a light one has less and is paler. The material
keeps light hair below 0.8 linear. The GLB bakes the same color into its texture for hair of a
middle length, without the variation between strips.

Gray fibers: a fiber is gray when its rank is below `gray` × 256. The average rank of
several fibers is not the rank of any of them, so the maps hold two values for each fiber,
`r` and `4 r (1 - r)`. Their averages give the mean and the variance of the ranks in a
sample, and from these the share of gray fibers in it. The share of the recipe stays the
same at every distance. Do not compare or hash a filtered rank.

Coverage: every pass cuts the strips at 0.5. With MSAA the color pass uses alpha to
coverage and the depth pass writes only fully covered pixels. The renderer copies each
tile to its own layer of a texture array, so no level samples a neighbouring tile. Edge
colors are dilated inside each tile before the levels are built, and the levels keep the
share of covered texels, so the mask stays stable without MSAA.

- The locks thin out over the last 12 mm toward the edge of the hair, on the forehead and along
  the face. Small locks taper off one after another, and with MSAA the last strands cover
  only some samples of a pixel. Each strand keeps a whole number of samples: a share
  between two samples shows as a row of dots. `strand_attributes` finds the edge on the
  map of the shell. A gap of up to 16 mm between two parts of the hair, such as the part,
  is not an edge. More light reaches the strips near the edge, because less hair lies
  above them. Hair that grows from the edge into the hair, as under a tail, has points of its
  own and thins out less. The tips of the strips stay whole, but a short strip that already
  thinned out along the edge does not come back at its tip.
- The two pairs of texture coordinates hold seven values for each vertex: the place across the strip
  and its width, the place along it, the length, the group and the tile of the strip, and a value that
  rises toward the edge of the hair. `strips::Strand` packs and unpacks them, and the depth and shadow
  passes read them too. The width makes the fibers run straight through a piece of a strip that gets
  narrower.
- In the outer hair, bunches of fibers leave the scalp some way from the root of their strip: up to 9 mm
  at the edge of the hair and up to 5 mm inside, so a part is an uneven line. They
  also end at different distances from the sides of the strip. The hair below stays closed, so the
  scalp does not show through.
- Hair on its way to a tie lies flat on the head. The side strips of its locks have less than a third
  of the tilt and height of loose hair.
- A single strand is 0.24 mm wide on the scalp and 0.18 mm in a beard, less than a pixel from most distances. All of
  them show the same tile, so the group value of its strip gives each one its gray rank and its tone. The color pass
  turns its strip to the viewer, makes it at least 1.1 pixels wide and lowers its coverage
  by the same ratio, in whole samples. Without MSAA it draws the same share of the strands
  instead, each as a whole line. Single strands are in no depth or shadow pass.

Inspect the material with `--hair-view shaded|color|opacity|tangent|roughness|shadow`
or press **V** to cycle the views. The opacity view shows in red where the strips are
cut. Use `--msaa 1` or press **X** to compare single-sample rendering, and
`--lighting rim` for a back light. The capture sidecar records `msaa` and `hair_view`.

## Detail levels

The [actor levels](integration.md#whole-character-detail) include the hair. A level has the same part,
the same color and the same main locks as the full hair, in the same places.

| Level | Strips | Triangles, at most | Longest atlas edge | Motion |
| --- | --- | --- | --- | --- |
| L0 | All strips and single strands | 55,000 | 3072 px | The solver, if the recipe asks for it |
| L1 | No single strands, and rows only where a strip bends | 18,000 | 1536 px | Skinning |
| L2 | Joined strips. A coil becomes a curl on its axis | 5,000 | 768 px | Skinning |
| L3 | Few wide strips without gaps | 900 | 384 px | Skinning |

A beard has the same levels with 20,000, 7,000, 1,800 and 300 triangles. `long_beard` goes over the first: it has 23,000 to
25,400 at L0.

`levels::reduce` joins the strips that lie together, the nearest first, until the level fits its
budget. A joined strip has the outline of its members and lies on their outer side. The order is the
same for every level, so the locks of a level are a part of the locks of the level before it. The
strips of one lock in a tail or a braid join only each other: the braid keeps its three strands
and their crossings. Every strip has a whole tile of the atlas.

A level comes from the full surface of the human and the guides of its `HairBuild`, on a CPU
thread in a few milliseconds. It runs no program and paints nothing: its images are the smaller
levels of the shared atlas. A distant actor never uploads the full hair. The shadow body of L2
has the outline of L3 for the hair.

Actors with the same hair on the same body share the surface of each level. Actors with the same
atlas share its images at each level, whatever their colors are.

## Motion

`HairRig` prepares the rest data of one hair on one dressed body, on a CPU thread. The solver
runs in compute passes before the views draw, and it writes positions, normals and tangents
into the mesh of the actor. So the depth, the shadow and the color pass show the same hair, and
nothing skins it twice. The [host guide](integration.md#moving-hair) tells how `bevy_human` uses it.

- A chain of up to 20 nodes follows the smoothed path of a guide from the place where the hair
  hangs free. Hair that grows upward, lies on the crown or is pulled into a tie stays with the
  skin. The waves and coils of a strip ride on the frame of its chain, so the rest shape
  comes back exactly.
- A braid has one chain along its axis. All its locks turn with that chain, so the crossings
  keep their weave. A tail has a chain for each guide past the tie.
- A step lasts 1/120 s. A frame makes at most eight steps; the head carries the hair through
  the time beyond them. After a frame of more than 0.25 s the hair starts again.
- The loads of the rest shape balance gravity. Hair at rest on the bare body stays within
  0.1 mm of its rest shape. A spring holds the hair near its roots, and each segment bends back
  toward its rest direction. Every step solves all lengths of a chain together.
- The drag of the air grows with the speed. A loose lock falls at about 6 m/s, so a wind of 3 m/s
  moves long hair and does not lift it.
- The hair touches the head with the map that fits the style, and the neck, the shoulders and
  the garments with up to 768 points of their surfaces, in groups of 16 neighbors. A node skips the
  groups that are too far away to touch it. The hair lies on a garment with the
  thickness of its locks. Short hair under a collar stays there. A contact stops the hair,
  rubs on it and never throws it off. The hair pushes nothing.
- Neighbor chains keep a part of their distance and take up a part of each other's speed. Hair
  moves in sheets.

| Style | What moves |
| --- | --- |
| `loose_waves` | The locks below the crown, each on its own |
| `textured_crop` | The tips, a few millimeters |
| `woven_braid` | The braid as one piece, and the fringe |
| `tied_tail`, `low_knot` | The hair past the tie, and the loose hair at the face and the nape |
| `half_tail` | The hair past the tie, and the locks below the crown, each on its own |
| `tight_coils` | The outside of the coils, a few millimeters |
| `long_beard` | The locks below the jaw. They follow the chin and lie on the chest |

The other beards stay on the skin.

The solver of an actor takes 2 to 5 MB. With `gpu4` its own mesh takes 4 to 11 MB more, half of it in
the main memory. Actors with the same hair on the same dressed body share 6 to 15 MB of rest data. Read
the sizes from `HairRig::bytes`. See the [frame times](performance.md#hair-and-beards).

Without `bevy_human`, add `HairMotion` with a rig, a mesh from `HairRig::mesh` and the
`HairFrame` of each frame to an entity. Draw the mesh once `HairMotionStatus` is `Simulated`.
Another solver can give the surfaces that it moves with `HairLiveSurfaces` in the render world.

## Build and use the programs

After you edit an IPS file, use the compiler from Infinite Props SDK 2.2.0.

```sh
scripts/build-ips.sh "$IPROP_SDK/bin/ipc" --hair-only
```

Commit the source files, compiled programs and both SHA-256 manifests together.
Cargo embeds the programs. A normal build needs no SDK.

Use `human_assets::generate::assemble` with the `ips` feature. Without it, use
`assemble_with` and supply a checked `GuideLayout` and `FiberAtlas`. Give the
provider a distinct generator digest when the source changes. `fit` gives the surface of the hair,
which becomes a part of the human, and its `HairBuild`: the guides with their curves, the bundles,
and for each row of the surface the point of the curve that it follows. The build is small beside the
surface. The motion, the detail levels and the inspection read both.
The preview, GLB and bake use one batched mesh. The GPU path derives four
normalized weights per vertex. A baked rest mesh omits the live guide inspector.

## Known limits

- Long hair that fills the picture costs about 2 ms of GPU time at rest and 1 to 1.8 ms more in motion on an Apple M5, see the
  [times](performance.md#hair-and-beards). Farther away the detail levels take over.
- A beard shimmers a little when the camera creeps past it with four samples per pixel or fewer.
- The textured crop has a few stiff hairs at its whorl.

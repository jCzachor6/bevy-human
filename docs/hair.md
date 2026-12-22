# Scalp hair

Use `loose_waves` with the hm08 model. A static portrait needs no rig. With a rig, the
hair follows the head. The hair material of `bevy_human_hair` shades the strips.
There is no independent hair motion yet.

## Inspect the two portraits

Build the preview once. The following views use the original 1280 × 900 camera records
and reference lighting. Run the commands from the workspace root.

```sh
cargo build --locked -p human_preview
mkdir -p screenshots/h4-loose-waves

target/debug/human_preview --human assets/humans/loose-waves-01.human.json \
  --package-root assets/packs --view face --lighting reference --light-yaw 0 --paused \
  --focus 2.7939677238464355e-09,1.304043173789978,0.020387746393680573 \
  --distance 0.48855891823768616 --yaw 0 --pitch 0 \
  --screenshot screenshots/h4-loose-waves/01.png --once

target/debug/human_preview --human assets/humans/loose-waves-09.human.json \
  --package-root assets/packs --view face --lighting reference --light-yaw 0 --paused \
  --focus 9.313225746154785e-10,1.236876130104065,0.01522645354270935 \
  --distance 0.5003018975257874 --yaw 0 --pitch 0 \
  --screenshot screenshots/h4-loose-waves/09.png --once
```

Omit `--screenshot` and `--once` to orbit the head. Press **G** or use `--mode hair`
to hide attachments and show the rest guides. The red line shows the front seam.
The cyan lines show the root positions and normals. Their spacing shows the density.
Labels identify a sample of the guides. The dots on each line show the fitted knots.
Use `--mode hair --hair-guide 1027` to follow one guide.

Use `--part human.hair/parts/scalp --isolate` to inspect the batched strips.
In a game, use `HumanPart::Hair` with `HumanHiddenParts` to hide the same surface.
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

## Layout 1

[loose_waves.ips](../assets/ips/hair/loose_waves.ips) imports
[layout.ips](../assets/ips/hair/layout.ips). The runtime reads six root outputs of type
`list point`. Use the same [fixture](../crates/bevy_human_hair/tests/layout_v1.rs)
for a host that supplies the data.

| List | Rows | Pair |
| --- | --- | --- |
| `roots` | Per guide | U and V in [0, 1] |
| `groups` | Per guide | Unique guide ID and shared lock ID |
| `ranges` | Per guide | First knot index and knot count |
| `shape` | Per guide | Layer and fiber tile |
| `path` | Per knot | Offset across the root and offset down the scalp |
| `profile` | Per knot | Outward lift and half-width |

Offsets and widths are in head widths. At the root, all three offsets are zero.
The first segment sets the growth direction. The across axis follows increasing U.
The down axis is the cross product of the across axis and the outward normal.
Use consecutive ranges from index zero. Each guide has 2 to 64 knots. A layout
has at most 512 guides. Layers 0 to 3 are the root layer, main strips, wisps and
individual strands. The default density gives 476 guides of 19 knots each.

## Fiber maps

[fibers.ips](../assets/ips/hair/fibers.ips) draws one 1280 × 512 atlas. The five tiles
contain dense locks, split wisps, flyaways, tight coils and a single strand. The
root is at the top. The program supplies each tile rectangle in pixels. Leave
the gutters outside the UV range. Four atlas seeds serve all heads.

Use sRGB for the neutral color and coverage image. Use linear data for the
normal, roughness, ambient occlusion and anisotropy maps. The scalar output
`rank` uses the specular output slot. The reader packs it into the green channel
of the occlusion image. Red retains occlusion. The material uses the rank to
select gray fibers before it applies the tint. A pigment edit keeps the geometry.

## Material

`HairMaterial` replaces the standard material on the hair surface. It uses the
directional, point and spot lights, the ambient light, the shadow maps, exposure, fog and
tone mapping of the Bevy view. It does not read environment maps, irradiance volumes or
rectangular lights. It does not need the face `material-maps` feature.

- Each fiber has a narrow white reflection, a broader reflection in the color of the
  hair, and a little transmitted light at thin edges against the light. Roughness,
  cuticle tilt and shine vary between groups of strips, small locks and fibers. Where a
  pixel holds fibers with different directions or tilts, the reflection widens instead
  of flickering.
- The atlas direction passes through the fitted frame of each strip: U across the strip,
  V from the root to the tip. Both faces use the frame of the front face.
- `strand_attributes` recovers the frame, the distance from the root and a group value
  from the surface alone, so a baked human shades like a fresh build. It also fits a
  shell to the roots: a sphere that continues as a vertical cylinder below its center.
  The vertex color holds the shell normal in the frame of the vertex, so it follows
  skinning, and the light that reaches the vertex through the hair above it. A map of the
  shell with cells of 4 mm holds the height of the outer hair within 6 mm of each cell.
  Half of the light remains 6 mm below that height.
- Strips lie at an angle to the hair around them, often by more than a reflection is
  wide. `strand_attributes` turns the frame of each strip toward the direction of the hair
  within 12 mm, so a highlight crosses the strips. A strip that lies across the hair around
  it keeps its direction and loses most of its shine. The length of the shell normal holds
  this value.
- A directional light with shadows gives a soft shadow near the outer hair and a strong
  one deep in the hair, at the roots and under overlapping locks. The default bias of a
  Bevy shadow map is 2 cm, more than the hair is deep, so every light also fades with the
  depth below the outer hair: faster at an angle, and faster in dark hair than in light
  hair. Light from inside the shell fades. The same bias lets light through thin hair to
  the skin below it.

Color: the tint of the recipe; without one, the tint of the brows; without that, a
color of the brow palette rolled from the brow seed. The hair never changes the brows or
the lashes. Each fiber keeps one value of the atlas along its whole length. The material
adds a gentle gradient from the root to the tip, spreads the variation of dark hair so it
keeps visible fibers, and keeps light hair below 0.8 linear. The GLB bakes the same color
into its texture, without the variation between strips.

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

- The hair thins out over the last centimeter toward its edge, on the forehead and along
  the face. Small locks taper off one after another, and with MSAA the last strands cover
  only some samples of a pixel. Each strand keeps a whole number of samples: a share
  between two samples shows as a row of dots. `strand_attributes` finds the edge on the
  map of the shell. A gap of up to 16 mm between two parts of the hair, such as the part,
  is not an edge. More light reaches the strips near the edge, because less hair lies
  above them.
- The second texture coordinates hold four values for each vertex: the group of the strip
  with the distance from its root, and the tile with a value that rises toward the edge
  of the hair. `strips::Strand` packs and unpacks them, and the depth and shadow passes read them
  too.
- In the outer hair, fibers leave the scalp up to 5 mm from the root of their strip and
  the outer fibers of a lock end at different distances from its side. The hair below is
  closed, so the scalp does not show through.
- A single strand is 0.25 mm wide, less than a pixel from most distances. The color pass
  turns its strip to the viewer, makes it at least 1.1 pixels wide and lowers its coverage
  by the same ratio, in whole samples. Without MSAA it draws the same share of the strands
  instead, each as a whole line. Single strands are in no depth or shadow pass.

Inspect the material with `--hair-view shaded|color|opacity|tangent|roughness|shadow`
or press **V** to cycle the views. The opacity view shows in red where the strips are
cut. Use `--msaa 1` or press **X** to compare single-sample rendering, and
`--lighting rim` for a back light. The capture sidecar records `msaa` and `hair_view`.

## Build and use the programs

After you edit an IPS file, use the compiler from Infinite Props SDK 2.1.2.

```sh
scripts/build-ips.sh "$IPROP_SDK/bin/ipc" --hair-only
```

Commit the source files, compiled programs and both SHA-256 manifests together.
Cargo embeds the programs. A normal build needs no SDK.

Use `human_assets::generate::assemble` with the `ips` feature. Without it, use
`assemble_with` and supply a checked `GuideLayout` and `FiberAtlas`. Give the
provider a distinct generator digest when the source changes. The fitted
`HairBuild` retains guide IDs, lock IDs, arc distances, offsets and full influences.
The preview, GLB and bake use one batched mesh. The GPU path derives four
normalized weights per vertex. A baked rest mesh omits the live guide inspector.

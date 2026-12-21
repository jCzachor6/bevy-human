# Scalp hair

Use `loose_waves` with the hm08 model. A static portrait needs no rig. With a rig, the
hair follows the head. The current material uses a two-sided alpha mask. It has no
independent hair motion.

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

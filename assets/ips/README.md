# Face programs

The five [Infinite Props](https://infiniteprops.dev) programs that paint the eyes, the eyelashes,
the eyebrows, the teeth, and the tongue of a generated human. Realistic style. Variety: medium for
the eyes, the eyelashes, and the eyebrows; low for the teeth and the tongue. Besides its image,
each program paints the material maps of its part: see [material maps](#material-maps).

The eyes, teeth, and tongue use an image of the right side of the human as seen from the front.
The left side uses the mirror image. The [brow atlas](#brow-atlas) and the [lash atlas](#lash-atlas)
each supply both sides.
See [face parts](../../docs/face.md).

The programs that paint the skin of the body are in the folder [skin](skin/README.md).
The sewing patterns, the fabrics and the trims of the clothes are in the folder `clothes`;
see [sewn garments](../../docs/wardrobe.md).

## Features and files

| File | Canvas | Features |
| --- | --- | --- |
| `pupil.ips` | 256 x 256 | The sclera with a warm rim and faint veins, the limbus, the iris fibres with a lighter ring at the pupil, the pupil. |
| `lashes.ips` | 1024 x 512 | Two root strips, contact shadows, small fans of tapered hairs and single hairs. |
| `eyebrows.ips` | 1024 x 512 | A soft base, clusters of tapered hairs, and individual hairs at the edges. |
| `teeth.ips` | 256 x 128 | Eight crowns for each arch (two incisors, a canine, two premolars, three molars), a warmer neck on each crown, and gum with a margin that rises on each crown. The upper arch is in the top half. The pixels between the crowns are transparent. |
| `tongue.ips` | 128 x 256 | The top of the tongue from the tip (top of the image) to the root: a darker root and side, the center groove, papillae, and a pale coat on the middle of the back. |

## Brow atlas

`eyebrows.ips` requires a host mesh. `BrowShape::region_mesh` in
[`eyebrows.rs`](../../crates/human_core/src/face/eyebrows.rs) supplies the triangles of the three regions.
The positions of the triangles in the atlas agree with the texture coordinates of the rendered mesh.

| Region | Canvas in pixels | Atlas rows | Use |
| --- | --- | --- | --- |
| `roots` | 2048 x 384 | 0 to 191 | The whole base. The right edge is at the nose. |
| `clusters` | 1024 x 256 | 192 to 447 | Up to 64 tiles of 128 x 32 pixels, with five hairs in each tile. |
| `fine_hairs` | 1024 x 64 | 448 to 511 | 16 tiles of 128 x 32 pixels, with one hair in each tile. |

Each tile runs from root on the right to tip on the left. The mesh curves around the forehead.
The hairs point up near the nose and turn toward the temple along the arch.

## Lash atlas

`lashes.ips` paints the tiles directly. The host supplies the same length and fullness
that [the mesh generator](../../crates/human_core/src/face/lashes.rs) uses. The upper roots
start on row 76. The upper and lower contact shadows fade out at rows 107 and 109.
The lower roots start on row 117.
Rows 192 to 511 use the tile layout of the brow atlas. Tiles 0 to 47 hold upper fans.
Tiles 48 to 63 hold lower fans. Tiles 64 to 73 hold single upper hairs. Tiles 74 to 79
hold single lower hairs. Each tile has a transparent margin around its strokes.

## Material maps

| Program | Outputs | Maps |
| --- | --- | --- |
| `pupil.ips` | `finish` (roughness), `wet` (clear coat), `wet_finish` (clear coat roughness), `occluded` (ambient occlusion) | A smooth cornea over the iris with a thin wet coat, a white that is a little rougher, and less ambient light on the white far from the iris, under the lids. |
| `lashes.ips` | `flow` (anisotropy) | The direction of each hair, so the highlights stretch along the hairs. |
| `eyebrows.ips` | `relief` (normal), `finish`, `occluded`, `flow` | The coverage of the hairs sets the relief, roughness, and ambient occlusion. Highlights follow the strokes on the base and the length of each strip. |
| `teeth.ips` | `finish`, `wet`, `flesh` (subsurface), `depth` (thickness), `occluded` | Wet, smooth enamel and wetter gums under a coat of saliva; light through the thin edges of the crowns and through the gums; less ambient light at the necks of the crowns and on the gum away from them. |
| `tongue.ips` | `finish`, `wet`, `occluded` | Rough papillae under a wet coat, a smoother side and groove, a less wet pale coat; less ambient light in the groove and toward the root. |

A grey gives the value of a map. `lashes.ips`, `eyebrows.ips`, and `teeth.ips` paint their maps with a second
pass over the streams of their hairs and crowns, with the same rolls in the same order, so each value is on
its hair or crown. Change the rolls of both passes together.

## Streams

A seed rolls each property in a stream of its own. An input that is set does not move the other rolls.

| Program | Stream | Roll |
| --- | --- | --- |
| `pupil.ips` | `iris` | The color family: dark brown 46%, brown 18%, blue 12%, grey 10%, green 8%, amber 6%. Then the mix of its two tones. |
| `pupil.ips` | `pupil` | The pupil radius, 0.30 to 0.46 of the iris radius. |
| `pupil.ips` | `veins`, `fibres` | The veins of the sclera and the fibres of the iris. |
| `lashes.ips` | `hair` | The color: black 60%, dark brown 30%, brown 10%. |
| `lashes.ips` | `lashes` | Sweep of the root hairs. A standalone run also selects length and fullness when the inputs are zero. |
| `lashes.ips` | `upper`, `lower`, `lash tiles` | Positions, width, taper, shade, and direction of the hairs. |
| `eyebrows.ips` | `hair` | The color: black 45%, dark brown 35%, light brown 14%, grey 6%. |
| `eyebrows.ips` | `roots`, `clusters`, `fine hairs` | The length, width, position, and shade of each stroke in its region. |
| `teeth.ips` | `shade` | The tooth color (ivory to white) and the gum color. |
| `teeth.ips` | `teeth` | The shade of each crown and the width of the gap at its sides. |
| `tongue.ips` | `shade` | The color, the strength of the coat, and the depth of the groove. |
| `tongue.ips` | `papillae` | The papillae. |

`lashes.ips` and `eyebrows.ips` use the same stream name `hair`. Thus one seed gives lashes and brows of
related tones. The iris has a stream name of its own, so the eye color does not depend on the hair color.

## Inputs

| Program | Input | Values |
| --- | --- | --- |
| `pupil.ips` | `iris` | A transparent color rolls. A different color is the iris color. |
| `pupil.ips` | `pupil` | `0` rolls. bevy-human accepts `0.15` to `0.8`, the pupil radius as a fraction of the iris radius. |
| `lashes.ips` | `tint` | A transparent color rolls. A different color is the lash color. |
| `lashes.ips` | `length` | The host supplies `0.5` to `1.2`. The seed selects `0.77` to `1.16` if omitted. |
| `lashes.ips` | `fullness` | The host supplies `0.5` to `1.5`. The seed selects `0.74` to `1.26` if omitted. |
| `eyebrows.ips` | `tint` | A transparent color rolls. A different color is the hair color. |
| `eyebrows.ips` | `thickness` | The host supplies `0.5` to `1.5`. The seed selects `0.7` to `1.3` if omitted. |
| `eyebrows.ips` | `arch` | The host supplies `0.3` to `1.5`. The seed selects `0.5` to `1.2` if omitted. |
| `teeth.ips` | `tint` | A transparent color rolls. A different color is the tooth color. |
| `tongue.ips` | `tint` | A transparent color rolls. A different color is the tongue color. |

A recipe sets an input in `face.<part>.inputs`. For the brows, `human_core` resolves the arch and thickness
before the program runs. The other inputs use the defaults of the program if omitted.
The table `FaceKind::inputs` in `crates/human_core/src/face.rs` has the same names and ranges. A test compares
the names and kinds with the compiled programs.

## Values that the meshes use

Do not change these values in a program only. The meshes in `crates/human_core/src/face.rs` use them.

- The iris is at the center of the eye image and has a radius of 40 pixels.
- Keep the root rows and the tile order of the [lash atlas](#lash-atlas).
- Keep the three regions and the tile sizes of the [brow atlas](#brow-atlas).
- For the other images the right edge is at the nose or at the center line of the mouth.
- Each tooth has a column of 32 pixels. The central incisor is at the right edge.
- Each upper crown ends at the row `y = 60`. Each lower crown starts at the row `y = 68`.
  The middle of each crown is opaque in the rows 58, 59, 68, and 69: the biting edges of the mesh are there.
- The mesh shows the last 7 rows of each crown a second time, on the biting face of the tooth.
- The tip of the tongue is at the top of its image. The left part of the image is on the side of
  the tongue, where the mesh stretches the image.

## Check and compile

Use the [iprop-asset skill](https://github.com/jCzachor6/iprop-asset-skill) for the programs
that do not need a mesh.

```sh
node <skill>/scripts/check-asset.mjs assets/ips/lashes.ips --style realistic --uniform length=1.2 --uniform fullness=1.5
node <skill>/scripts/check-asset.mjs assets/ips/teeth.ips --style realistic
```

The check renders the seeds 1 to 200. `seeds.txt` lists the seeds of the review sheet.
`pupil.ips` paints the full canvas with one outline. Its `edge`, `silhouette`, and `level` warnings are thus correct and not a fault.
`teeth.ips` and `tongue.ips` paint to the edges of the canvas, and `tongue.ips` has one outline. Their `edge` warnings and the
`silhouette` warning of `tongue.ips` are thus correct too.

Compile the programs with `ipc` of the Infinite Props SDK 2.1.2, then run the tests:

```sh
scripts/build-ips.sh path/to/sdk/bin/ipc
cargo test --locked -p human_core -p human_face
```

The script writes the programs and the hash of each source into `crates/human_core/programs`.
To check only the brow atlas and its material maps with the host mesh, run this test command.

```sh
cargo test --locked -p human_face --test programs brow_
```

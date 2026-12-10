# Face programs

The five [Infinite Props](https://infiniteprops.dev) programs that paint the eyes, the eyelashes,
the eyebrows, the teeth, and the tongue of a generated human. Realistic style. Variety: medium for
the eyes, the eyelashes, and the eyebrows; low for the teeth and the tongue. They have no outputs:
bevy-human reads only the image.

Each image shows its part on the right side of the human, as you see it from the front.
The right edge of the image is thus at the nose, or at the center line of the mouth. bevy-human
shows the image on the right side of the face and its mirror image on the left side.
See [face parts](../../docs/face.md).

The programs that paint the skin of the body are in the folder [skin](skin/README.md).

## Features and files

| File | Canvas | Features |
| --- | --- | --- |
| `pupil.ips` | 256 x 256 | The sclera with a warm rim and faint veins, the limbus, the iris fibres with a lighter ring at the pupil, the pupil. |
| `lashes.ips` | 256 x 128 | The upper lashes (long, curled), the lower lashes (short, sparse), and a lash line at each root row. |
| `eyebrows.ips` | 256 x 96 | A band of short hairs that rises to an arch and becomes thin at the tail. |
| `teeth.ips` | 256 x 128 | Eight crowns for each arch (two incisors, a canine, two premolars, three molars), a warmer neck on each crown, and gum with a margin that rises on each crown. The upper arch is in the top half. The pixels between the crowns are transparent. |
| `tongue.ips` | 128 x 256 | The top of the tongue from the tip (top of the image) to the root: a darker root and side, the center groove, papillae, and a pale coat on the middle of the back. |

A seed rolls each property in a stream of its own. An input that is set does not move the other rolls.

| Program | Stream | Roll |
| --- | --- | --- |
| `pupil.ips` | `iris` | The color family: dark brown 46%, brown 18%, blue 12%, grey 10%, green 8%, amber 6%. Then the mix of its two tones. |
| `pupil.ips` | `pupil` | The pupil radius, 0.30 to 0.46 of the iris radius. |
| `pupil.ips` | `veins`, `fibres` | The veins of the sclera and the fibres of the iris. |
| `lashes.ips` | `hair` | The color: black 60%, dark brown 30%, brown 10%. |
| `lashes.ips` | `lashes` | The length scale (0.8 to 1.2), the number scale (0.8 to 1.25), and the curl. |
| `lashes.ips` | `upper`, `lower` | Each lash. |
| `eyebrows.ips` | `hair` | The color: black 45%, dark brown 35%, light brown 14%, grey 6%. |
| `eyebrows.ips` | `brow` | The thickness scale (0.7 to 1.3), the arch (0.5 to 1.2), and the position of the peak. |
| `eyebrows.ips` | `hairs` | Each hair. |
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
| `lashes.ips` | `length` | `0` rolls. bevy-human accepts `0.5` to `1.2`. |
| `lashes.ips` | `fullness` | `0` rolls. bevy-human accepts `0.5` to `1.5`. |
| `eyebrows.ips` | `tint` | A transparent color rolls. A different color is the hair color. |
| `eyebrows.ips` | `thickness` | `0` rolls. bevy-human accepts `0.5` to `1.5`. |
| `eyebrows.ips` | `arch` | `0` rolls. bevy-human accepts `0.3` to `1.5`. |
| `teeth.ips` | `tint` | A transparent color rolls. A different color is the tooth color. |
| `tongue.ips` | `tint` | A transparent color rolls. A different color is the tongue color. |

A recipe sets an input in `face.<part>.inputs`. An input that the recipe does not set keeps its default and rolls.
The table `FaceKind::inputs` in `crates/human_core/src/face.rs` has the same names and ranges. A test compares
the names and kinds with the compiled programs.

## Values that the meshes use

Do not change these values in a program only. The meshes in `crates/human_core/src/face.rs` use them.

- The iris is at the center of the eye image and has a radius of 40 pixels.
- The upper lashes grow up from the row `y = 62`. The lower lashes grow down from the row `y = 66`.
- The brow image has a clear border of 8 pixels.
- The right edge of each image is at the nose, or at the center line of the mouth.
- Each tooth has a column of 32 pixels. The central incisor is at the right edge.
- Each upper crown ends at the row `y = 60`. Each lower crown starts at the row `y = 68`.
  The middle of each crown is opaque in the rows 58, 59, 68, and 69: the biting edges of the mesh are there.
- The mesh shows the last 7 rows of each crown a second time, on the biting face of the tooth.
- The tip of the tongue is at the top of its image. The left part of the image is on the side of
  the tongue, where the mesh stretches the image.

## Check and compile

Check each program with the [iprop-asset skill](https://github.com/jCzachor6/iprop-asset-skill):

```sh
node <skill>/scripts/check-asset.mjs assets/ips/eyebrows.ips --style realistic
node <skill>/scripts/check-asset.mjs assets/ips/lashes.ips --style realistic --uniform length=1.2 --uniform fullness=1.5
node <skill>/scripts/check-asset.mjs assets/ips/teeth.ips --style realistic
```

The check renders the seeds 1 to 200. `seeds.txt` lists the seeds of the review sheet.
`pupil.ips` paints the full canvas with one outline. Its `edge`, `silhouette`, and `level` warnings are thus correct and not a fault.
`teeth.ips` and `tongue.ips` paint to the edges of the canvas, and `tongue.ips` has one outline. Their `edge` warnings and the
`silhouette` warning of `tongue.ips` are thus correct too.

| Program | Largest fuel of the seeds 1 to 200 | With the inputs that cost most |
| --- | ---: | --- |
| `pupil.ips` | 3 527 607 (14% of the budget) | 3 554 714 with `pupil=0.8` |
| `lashes.ips` | 315 248 | 328 284 with `length=1.2` and `fullness=1.5` |
| `eyebrows.ips` | 518 097 | 573 326 with `thickness=1.5` |
| `teeth.ips` | 267 740 | 267 744 with `tint` |
| `tongue.ips` | 3 035 197 (12% of the budget) | 3 035 201 with `tint` |

Compile the programs with `ipc` of the Infinite Props SDK 1.1.0, then run the tests:

```sh
scripts/build-ips.sh path/to/sdk/bin/ipc
cargo test --locked -p human_core -p human_face
```

The script writes the programs and the hash of each source into `crates/human_core/programs`.

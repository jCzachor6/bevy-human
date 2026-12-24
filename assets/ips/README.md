# Face programs

The five [Infinite Props](https://infiniteprops.dev) programs that paint the eyes, the eyelashes,
the eyebrows, the teeth, and the tongue of a generated human. Realistic style. Variety: medium for
the eyes, the eyelashes, and the eyebrows; low for the teeth and the tongue. The programs of the teeth
and the tongue also paint the [material maps](#material-maps) of their parts. Those of the brows and the
lashes also [list the hairs](#hairs).

The eyes, teeth, and tongue use an image of the right side of the human as seen from the front.
The left side uses the mirror image. The images of the brows and the lashes supply both sides.
See [face parts](../../docs/face.md).

The programs that paint the skin of the body are in the folder [skin](skin/README.md).
The sewing patterns, the fabrics and the trims of the clothes are in the folder `clothes`;
see [sewn garments](../../docs/wardrobe.md).

## Features and files

| File | Canvas | Features |
| --- | --- | --- |
| `pupil.ips` | 1024 x 1024 | The sclera with patches of color and vessels, the soft limbal ring, the iris: fibers, crypts, collarette, furrows, freckles, and the brown ruff of the pupil. |
| `lashes.ips` | 1024 x 512 | The shade of both lids on the eye, the line of the roots, the tears, eight colors of hair. |
| `eyebrows.ips` | 1024 x 512 | The bed of a brow: its hairs and their shade. Eight colors of hair. |
| `teeth.ips` | 512 x 256 | A cell for each of seven teeth of both arches: a warmer neck, a cool, clear edge, faint stripes, and less light toward the molars. The first 64 columns are the gum. It also lists the shapes: the crowns, how they stand, their rings, their edges, and the gums. |
| `tongue.ips` | 128 x 256 | The top of the tongue from the tip (top of the image) to the root: a darker root and side, the center groove, papillae, and a pale coat on the middle of the back. |

## Hairs

`eyebrows.ips` and `lashes.ips` list each hair in two output lists: its root and its shape. The comments in the
programs give the units. `scripts/build-ips.sh` runs both programs with the seeds 0 to 3 and writes the lists to
`crates/human_core/programs/*.hairs`: one line for each hair. The mesh generator reads these files, so it needs no runtime.

| List | Numbers |
| --- | --- |
| `eyebrows.ips`: `line` | The line of the brow on the reference head at 17 steps: distance from the middle of the face, height above the eye, half of the height of the brow, rise of the arch. |
| `eyebrows.ips`: `roots` | Place along and across the brow, direction, length. |
| `eyebrows.ips`: `shapes` | Turn from root to tip, height of the tip above the skin, width, tone. |
| `lashes.ips`: `upper_roots`, `lower_roots` | Place along the lid, length, lean to the temple, turn from root to tip. |
| `lashes.ips`: `upper_shapes`, `lower_shapes` | First direction, distance of the root from the edge of the lid, width, tone. |

The places of the roots follow the golden ratio. Any first part of a list thus covers the whole brow or lid evenly:
the inputs `fullness` and `lower` and the level L1 use a part of the list.

## Material maps

| Program | Outputs | Maps |
| --- | --- | --- |
| `teeth.ips` | `finish`, `wet`, `flesh` (subsurface), `depth` (thickness), `occluded` | Wet, smooth enamel and wetter gums under a coat of saliva; light through the thin edges of the crowns and through the gums; less ambient light at the necks of the crowns and on the gum away from them. |
| `tongue.ips` | `finish`, `wet`, `occluded` | Rough papillae under a wet coat, a smoother side and groove, a less wet pale coat; less ambient light in the groove and toward the root. |

A grey gives the value of a map. `teeth.ips` paints its maps over the cells of its crowns, darker toward the molars as the color.

## Streams

A seed rolls each property in a stream of its own. An input that is set does not move the other rolls.

| Program | Stream | Roll |
| --- | --- | --- |
| `pupil.ips` | `iris` | The color family: brown, hazel, green, gray, blue, amber. Then the mix of its two tones. |
| `pupil.ips` | `pupil` | The pupil radius. |
| `pupil.ips` | `size` | The radius of the iris, by up to 1.7%. |
| `pupil.ips` | `fat`, `thin`, and the streams of the fibers and vessels | The patches of the sclera, the vessels, the fibers, crypts, and furrows. |
| `lashes.ips` | `upper`, `lower` | The hairs of each lid. |
| `lashes.ips` | `tufts`, `lower tufts` | The place of each tuft, and the length, the turn and the pull that its lashes share. |
| `lashes.ips` | `roots` | The single roots at the upper edge of the line of the roots. |
| `eyebrows.ips` | `hairs` | The hairs. |
| `eyebrows.ips` | `clumps` | Waves in the direction of the hairs. |
| `eyebrows.ips` | `peak` | The place of the top of the arch. |
| `teeth.ips` | `shade` | The tooth color (ivory to white) and the gum color. |
| `teeth.ips` | `teeth` | The shade of each crown. |
| `teeth.ips` | `shapes` | The size of all teeth, and how each one stands. |
| `teeth.ips` | `stripes`, `stipple` | The stripes of the enamel and the dots of the gum. |
| `tongue.ips` | `shade` | The color, the strength of the coat, and the depth of the groove. |
| `tongue.ips` | `papillae` | The papillae. |

## Inputs

| Program | Input | Values |
| --- | --- | --- |
| `pupil.ips` | `iris` | A transparent color rolls. A different color is the iris color. |
| `pupil.ips` | `inner` | The zone around the pupil. A transparent color follows from the iris. |
| `pupil.ips` | `limbus`, `redness` | A negative number rolls. bevy-human accepts `0` to `1`: the strength of the dark ring around the iris, and the blood in the white. |
| `pupil.ips` | `pupil` | `0` rolls. bevy-human accepts `0.15` to `0.8`, the pupil radius as a fraction of the iris radius. |
| `lashes.ips` | `tint` | The lash color. bevy-human derives it from the hair when the recipe has none. |
| `eyebrows.ips` | `tint` | The hair color. bevy-human gives the color of the hair when the recipe has none. |
| `eyebrows.ips` | `gray` | `0` to `1`, the share of gray hairs. It changes colors only and no list. |
| `teeth.ips` | `tint` | A transparent color rolls. A different color is the tooth color. |
| `tongue.ips` | `tint` | A transparent color rolls. A different color is the tongue color. |

A recipe sets an input in `face.<part>.inputs`. The inputs that change the mesh, such as the arch of the brows, do not
reach the programs. The table `FaceKind::painted_inputs` in `crates/human_core/src/face.rs` has the names of the others.
A test compares the names and kinds with the compiled programs.

## Values that the meshes use

Do not change these values in a program only. The meshes in `crates/human_core/src/face.rs` use them.

- The iris is at the center of the eye image and has a radius of 256 pixels. The stream `size` changes it by up to 1.7%.
- Keep the rows of the images of the brows and the lashes: the strips in the top half, eight rows of 32 pixels with hair colors
  from dark to light in the bottom half. The hairs are even over the rows.
- Keep the units and the order of the numbers in the lists of hairs.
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
node <skill>/scripts/check-asset.mjs assets/ips/lashes.ips --style realistic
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

The script writes the programs, the hash of each source, and the lists of hairs into `crates/human_core/programs`.

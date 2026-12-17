# Face parts

The `face` section of a recipe builds the eyes, the eyelashes, the eyebrows, the teeth, and the tongue of a human.
No package supplies these parts. `human_core` builds their meshes on the fitted body.
Five [Infinite Props](https://infiniteprops.dev) programs paint their images when the human is built.
The skin of the body has programs of its own: see [painted skin](skin.md).

The body stays the MakeHuman II `hm08` body of `human.core`. The face parts use it only for anchors.

## One image for the two sides

For eyes, lashes, teeth, and tongue, the program draws the right side of the human (negative `X`).
The right edge of the image is at the center line of the face. The left side shows the mirror image.
The brows share one texture atlas. The arch and the color agree on both sides.
The position and direction of individual hairs can differ slightly between the two sides.

Each side is built on the anchors of that side. A face that is not symmetric keeps its shape on each side.

## Recipe

```json
"face": {
  "seed": 7,
  "eyes": { "inputs": { "iris": "#5a3a1e", "pupil": 0.4 } },
  "lashes": { "enabled": true },
  "eyebrows": { "seed": 12, "inputs": { "tint": "#2a1c14" } }
}
```

Each field is optional. A recipe without a `face` section gets the five parts with seed `0`.

| Field | Default | Function |
| --- | --- | --- |
| `face.seed` | `0` | The seed of each part that has no seed of its own. An integer from `0` to `4294967295`. |
| `face.<part>.enabled` | `true` | `false` removes the part. Its mesh is not built and its image is not painted. |
| `face.<part>.seed` | `null` | The seed of this part only. |
| `face.<part>.inputs` | Empty | Values that replace what the seed selects. |

`<part>` is `eyes`, `lashes`, `eyebrows`, `teeth`, or `tongue`.

A seed selects the full look of a part: the color family and the tones of the iris, the size of the pupil,
the color, the length, and the number of the lashes, the color and the shape of the brow.
The same seed gives the same image on each platform.
An input sets one property and does not change the others. Without the input, the seed selects that property.

One seed gives lashes and brows of related tones: dark lashes with dark brows, and lighter lashes with light brows.
The eye color does not depend on them. To change only one part, give that part a seed of its own.

| Part | Input | Value | Function |
| --- | --- | --- | --- |
| `eyes` | `iris` | Color | Color of the iris. |
| `eyes` | `pupil` | `0.15` to `0.8` | Radius of the pupil as a fraction of the iris radius. |
| `lashes` | `tint` | Color | Color of the lashes. |
| `lashes` | `length` | `0.5` to `1.2` | Scale of the lash length. |
| `lashes` | `fullness` | `0.5` to `1.5` | Scale of the number of lashes. |
| `eyebrows` | `tint` | Color | Color of the brow hairs. |
| `eyebrows` | `thickness` | `0.5` to `1.5` | Scale of the width of the brow and of the number of hairs. |
| `eyebrows` | `arch` | `0.3` to `1.5` | Height of the arch. |
| `teeth` | `tint` | Color | Color of the teeth. The gums keep their color. |
| `tongue` | `tint` | Color | Color of the tongue. |

A color is the string `#rrggbb`. Recipe validation finds these errors before a build starts:

- An input name that the part does not have: `HUMAN_UNKNOWN_CONTROL`.
- A number where a color is necessary, or a color where a number is necessary: `HUMAN_RANGE`.
- A number outside its range, or a string that is not `#rrggbb`: `HUMAN_RANGE`.

For enabled eyebrows, the effective seed, `arch`, and `thickness` change the mesh and the image.
The effective seed is `face.eyebrows.seed` if set. Otherwise it is `face.seed`.
The geometry digest includes this seed, the two resolved numbers, and the `enabled` flag of each part.
The brow `tint` and the paint settings of the other parts change only the images.
Existing recipes use the same fields and ranges.
The build key also contains the content digest of the compiled program of each enabled part,
as it contains the content digest of each package. A changed program thus gives a new build key.

The slots `eyes`, `eyebrows`, and `eyelashes` of the releases `0.1.x`, and the slots `teeth` and `tongue` of the releases
`0.2.x`, do not exist. A recipe that uses one of them is not valid, and the error names the `face` section. Convert such a recipe with `human_tool convert-recipe`;
see [build outputs and conversion](exports.md#recipe-conversion-between-releases).

## Geometry

| Part | Anchors on the base model | Mesh |
| --- | --- | --- |
| Eyes | The groups `helper-r-eye` and `helper-l-eye` | One sphere for each eye, with the center and the mean radius of its helper group: 12 rings of 20 segments, 222 vertices. The gaze axis is `+Z`, and the center of the image is on that axis. |
| Lashes | The groups `helper-r-eyelashes-1`, `helper-r-eyelashes-2`, and the two `l` groups | The two helper strips of each eye, as grids of 5 by 12 and 5 by 13 vertices. The row nearer to the eye is the root row. The upper strip uses the top half of the image and the lower strip the bottom half. |
| Eyebrows | The skin triangles above each eye | A soft base, 48 to 64 raised clusters of hairs, and 16 fine hairs on each side. Each cluster and each fine hair has a curved strip that gets narrower toward the tip. |
| Teeth | The groups `helper-upper-teeth` and `helper-lower-teeth` | Each arch is a grid of 7 rows by 17 columns: the outer wall from the gum to the biting edge, the biting face, and the inner face, each with its own normals. The edge of the lower front teeth is higher than the helper strip by 17% of the height of the wall, and further in by 7% of it, so that the lower teeth show in an open mouth. `u` is 1 at the center and 0 at the last molar; the upper arch uses the top half of the image. |
| Tongue | The group `helper-tongue` | The helper volume: 226 vertices, 224 quads. The image is projected from above on the rest positions; the center line of the tongue is the right edge of the image. |

The generator builds the parts from the fitted positions, after the body controls and the detail modifiers.
For each brow vertex the generator finds a triangle on the rest head. It uses the same three
barycentric weights for the fitted position, skin normal, and joint influences. It then lifts
the vertex along the normal. The base is 0.36 to 1 mm above the skin. The inner end has more
clearance for the fold of the skin when the brow rises. Hairs rise up to 1.5 mm above the skin.

With a rig, each vertex of a face part takes the skin weights of its anchor. The eyes follow the eye joints,
the lashes follow the lids, the brows follow the skin, the upper teeth follow the head, the lower teeth follow the jaw,
and the tongue follows the tongue joints. Poses, expressions, and clips thus move the parts.

The parts are surfaces of the human, after the fitted attachments, in this order:

| Part ID | Material ID | Material | Material maps |
| --- | --- | --- | --- |
| `human.face/parts/eyes` | `human.face/materials/eyes` | Opaque | Roughness, ambient occlusion, clear coat and its roughness |
| `human.face/parts/lashes` | `human.face/materials/lashes` | Alpha blending, two-sided, roughness `0.7` | The direction of the highlights |
| `human.face/parts/eyebrows` | `human.face/materials/eyebrows` | Alpha blending, two-sided, mipmaps | Normal, roughness, ambient occlusion, direction of the highlights |
| `human.face/parts/teeth` | `human.face/materials/teeth` | Alpha cut-out at `0.5`, two-sided | Roughness, ambient occlusion, clear coat, subsurface scattering, thickness |
| `human.face/parts/tongue` | `human.face/materials/tongue` | Opaque | Roughness, ambient occlusion, clear coat |

A roughness map replaces the roughness of the material. A painter that gives no roughness map gives roughness
`0.22` to the eyes, `0.7` to the brows, `0.3` to the teeth, and `0.5` to the tongue. The direction of the highlights makes the highlights
of the hairs long, along each hair. The plugin shows the maps as it shows the maps of the
[painted skin](skin.md#material-maps): the clear coat, the subsurface scattering, the thickness,
and the direction of the highlights need the feature `material-maps`.

No package holds these IDs. The package ID `human.face` is reserved, and a recipe cannot select it.
`human_assets::export::resolve_material` paints the image of a face material from the `face` section.
The plugin, the baked file, and the GLB writer use that function.

A model without the helper groups of a part does not get that part. The build result then has a diagnostic
at `/face` (eyes, lashes, eyebrows) or at `/face/teeth` or `/face/tongue`.

## Inspection

```sh
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --view face --watch
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --view face --part human.face/parts/eyes --isolate
cargo run --locked -p human_preview -- --human assets/humans/rigged.human.json --package-root assets/packs --view eyes --part human.face/parts/eyebrows --isolate
cargo run --locked -p human_tool -- generate assets/humans/dressed.human.json --package-root assets/packs
```

The `face` view aims at the head of each body shape. With `--watch`, a change of the `face` section in the JSON file
shows after a moment. The `eyes` view shows both brows. Use `--view eye` for a closer view of the right brow.
`--part` with `--isolate` shows one face part alone. `Tab` selects the next part.

## Programs

| Source | Image | Compiled program |
| --- | --- | --- |
| `assets/ips/pupil.ips` | 256 by 256: sclera, iris, pupil | `crates/human_core/programs/pupil.iprop` |
| `assets/ips/lashes.ips` | 256 by 128: upper and lower lashes | `crates/human_core/programs/lashes.iprop` |
| `assets/ips/eyebrows.ips` | 1024 by 512, three mesh regions | `crates/human_core/programs/eyebrows.iprop` |
| `assets/ips/teeth.ips` | 256 by 128: the right half of both arches, with the gums | `crates/human_core/programs/teeth.iprop` |
| `assets/ips/tongue.ips` | 128 by 256: the right half of the tongue, seen from above | `crates/human_core/programs/tongue.iprop` |

The crate `human_core` contains the compiled programs, and the crate `human_face` runs them. A build of this workspace does not compile `.ips` files.
The file `assets/ips/README.md` describes what each seed rolls and the seeds of the review sheet.
To change a program:

1. Change the `.ips` file. The [iprop-asset skill](https://github.com/jCzachor6/iprop-asset-skill) shows how to check each seed.
2. Compile the programs with the compiler `ipc` of the Infinite Props SDK 2.1.2:

   ```sh
   scripts/build-ips.sh path/to/sdk/bin/ipc
   ```

3. Run the tests:

   ```sh
   cargo test --locked -p human_face -p human_core
   ```

The script writes the hash of each source next to its program. A test fails when a source changed
and the script did not run. A second test compares the inputs of the programs with the table
`FaceKind::inputs` in `human_core::face`. Change that table together with the inputs of a program.

The meshes use these values of the images. Do not change them in a program only:

- The iris is at the center of the eye image and has a radius of 40 pixels.
- The upper lashes grow up from the row `y = 62`. The lower lashes grow down from the row `y = 66`.
- The brow atlas has the regions `roots` (rows 0 to 191), `clusters` (192 to 447), and `fine_hairs` (448 to 511).
  Each raised strip has a tile of 128 by 32 pixels. See the [atlas layout](../assets/ips/README.md#brow-atlas).
- Each crown of the teeth ends at the row `y = 60`; the rows 60 to 67 are clear, and the lower crowns start at the row 68.
  The mesh puts the biting edge at `v = 59 / 128`.
- For the other four parts the right edge of the image is at the center line of the face.

## Build conditions

The feature `ips` of `bevy_human` is a default feature. It adds the crate
[`infinite_props`](https://crates.io/crates/infinite_props), which contains the Infinite Props runtime.
Cargo compiles that runtime from C++20 source, so the build needs a C++ compiler: GCC, Clang, or MSVC.
The runtime has the MPL-2.0 license. The code of this repository stays MIT.
The runtime does not support `wasm32` or mobile targets.

A binary can contain only one copy of the native library `iprop`. If your game links that library
through a different crate, disable the feature `ips` and give your runtime to bevy-human:

```rust,ignore
use bevy_human::human_face::{PaintInput, PaintJob, Painted, Painter, set_painter};

struct GamePainter;

impl Painter for GamePainter {
    fn run(&self, job: &PaintJob<'_>) -> Result<Painted, String> {
        // Load `job.program` (keep it by `job.digest`), and generate one image with
        // `job.seed` and the inputs in `job.inputs` (`PaintInput::Color` or
        // `PaintInput::Number`). Pass `job.mesh` to the brow and skin programs.
        // Use `job.size` if set. The brow program uses its own image size.
        // Return the RGBA pixels, the normal pixels of a program that has a normal
        // output, and its material maps (`MapKind`).
        todo!()
    }
}

set_painter(Box::new(GamePainter));
```

A painter runs any compiled program: the face parts and the [painted skin](skin.md) use the same interface.
The programs are compiled by `ipc` 2.1.2, so a painter needs an Infinite Props runtime 2.1.2 (the layers of the skin state how a regional draw blends into the image).
Several threads call `run` at the same time. Call `set_painter` one time, before the first human is built.
A second call has no effect and returns `false`.
Without the feature and without a painter, a build with an enabled face part or with the painted skin fails,
and the error tells you that the build has no painter.

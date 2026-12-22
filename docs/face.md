# Face parts

The `face` section of a recipe builds the eyes, the eyelashes, the eyebrows, the teeth, and the tongue of a human.
No package supplies these parts. `human_core` builds their meshes on the fitted body.
Five [Infinite Props](https://infiniteprops.dev) programs paint their images when the human is built.
The skin of the body has programs of its own: see [painted skin](skin.md).

The generator fits the lips and eyelids of the MakeHuman II `hm08` body before it builds the face parts.
The source model and the recipe stay unchanged.

## One image for the two sides

For eyes, teeth, and tongue, the program draws the right side of the human (negative `X`).
The right edge of the image is at the center line of the face. The left side shows the mirror image.
The two brows share one texture atlas. The two sets of lashes share a second atlas with the same tile layout.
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

For enabled brows, the seed, `arch`, and `thickness` change the mesh and the image.
For enabled lashes, the seed, `length`, and `fullness` change the mesh and the image.
Each part uses its own seed if set. Otherwise it uses `face.seed`.
The geometry digest includes the effective seed and the two shape values of each enabled hair part.
It also includes the `enabled` flag of each part. A change to `tint` changes only the image.
Existing recipes use the same fields and ranges.
The build key also contains the content digest of the compiled program of each enabled part,
as it contains the content digest of each package. A changed program thus gives a new build key.

The slots `eyes`, `eyebrows`, and `eyelashes` of the releases `0.1.x`, and the slots `teeth` and `tongue` of the releases
`0.2.x`, do not exist. A recipe that uses one of them is not valid, and the error names the `face` section. Convert such a recipe with `human_tool convert-recipe`;
see [build outputs and conversion](exports.md#recipe-conversion-between-releases).

## Geometry

| Part | Anchors on the base model | Mesh |
| --- | --- | --- |
| Eyes | The groups `helper-r-eye` and `helper-l-eye` | Each sphere uses the center and the mean radius of its helper group. It has 17 circles of 40 vertices and two poles. The gaze axis is `+Z`. The image center is on that axis. |
| Lashes | The groups `helper-r-eyelashes-1`, `helper-r-eyelashes-2`, and the two `l` groups | Each eye has two root grids of 5 by 12 and 5 by 13 vertices. Curved strips carry 23 to 46 upper fans, 8 to 16 lower fans, and 16 single hairs. |
| Eyebrows | The skin triangles above each eye | A soft base, 48 to 64 raised clusters of hairs, and 16 fine hairs on each side. Each cluster and each fine hair has a curved strip that gets narrower toward the tip. |
| Teeth | The groups `helper-upper-teeth` and `helper-lower-teeth` | Each arch is a grid of 7 rows by 17 columns: the outer wall from the gum to the biting edge, the biting face, and the inner face, each with its own normals. The edge of the lower front teeth is higher than the helper strip by 17% of the height of the wall, and further in by 7% of it, so that the lower teeth show in an open mouth. `u` is 1 at the center and 0 at the last molar; the upper arch uses the top half of the image. |
| Tongue | The group `helper-tongue` | The helper volume: 226 vertices, 224 quads. The image is projected from above on the rest positions; the center line of the tongue is the right edge of the image. |

The generator builds the parts from the fitted positions, after the body controls and the detail modifiers.
It uses the same rings as the skin atlas. The lips meet at the second ring. The generator pairs the
edges at equal horizontal positions and decreases the correction toward the cheeks. It leaves space
for an explicit jaw drop or a control that opens either lip. Both dental arches move by the same
distance to keep the bite. The two sides of the lip seam keep separate vertices and weights.
The [eyelid margins](skin.md#the-eyelids) follow each fitted sphere. They use the existing rings
of the skin mesh. The generator skips the correction when the model lacks these rings.
A prebuilt model already has the fitted positions.

The iris radius is 40 pixels on a 256-pixel image. It covers an angle of 0.42 radians from the gaze
axis. The extra curvature is in the corneal normals. The eye stays spherical. A reflection follows
the light. Contact shade follows both lids when the eye turns. It is lighter at the lower lid.
The default renderer uses the local roughness and ambient occlusion.
Enable `material-maps` for the wet coat and the highlights along the hairs.
Bevy 0.20 draws these highlights white on brows and lashes when the camera has a normal
prepass and MSAA is off. Screen-space ambient occlusion needs both. Build without
`material-maps` for such a camera. The hair on the head has its own material and looks
the same with a prepass.

The generator places lash roots by distance along the fitted lid. Each hair leaves the skin
in a forward direction and curves toward its tip. The lower hairs are shorter and more widely
spaced. The generator keeps the inner corner clear. At L1, alternate fans remain with two
segments each. At L2, only the two textured root grids remain. L3 uses the crowd atlas.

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
| `human.face/parts/lashes` | `human.face/materials/lashes` | Alpha blending, two-sided, mipmaps, roughness `0.7` | The direction of the highlights |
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

## Eye contact and blinking

Add [`HumanFaceMotion`](../crates/bevy_human/src/face_motion.rs) to a rigged actor to enable
blinking. Set `target` to a world position in meters. The eyes turn toward one point in front of
the head. The plugin limits the turn and keeps the point at least eight eye spacings away.
Clear the target or put it behind the actor to return smoothly to the authored gaze.

The plugin needs both fitted eyes and the horizontal, vertical and lid controls of the UAL rig.
For an empty pose it loads the units from the pinned packages on first use. It samples temporary
values before it applies the face pose. The values in `HumanFacialPose` stay unchanged. A manual
lid control on one eye suppresses automatic blinking on that eye. A smile and jaw motion can continue.

The UAL binding measures the opening of each eye about its lid joint. It sets the upper lid
travel for that eye and gives each section of the margin the same joint weights from the
wet edge to the lash roots. Each raised hair uses its root weights along its full length.
As the lids close, the effect of gaze on the lids decreases. The eye can still turn.
If you construct a `FaceLayer` directly, call `fit_eyelids` once with the rig, base model
and fitted logical positions before you sample the layer.

- Set `seed` for repeatable intervals. With no seed the plugin uses the actor's entity index.
- Set `blink` to `false` to stop blinking. Set `paused` to freeze the sample. A native clip pause
  also freezes it. A clip seek selects the blink at that time. A game actor uses its game clock.
- Remove the component to restore the authored face. While `HumanHostPose` is present the host
  keeps control. Hidden actors and levels L2 and L3 do not sample automatic eye motion.
- This is a runtime effect. A recipe, a baked rest mesh and a GLB do not record the moving target.

## Inspection

The [Maja](../assets/humans/portrait-maja.human.json) and [Adam](../assets/humans/portrait-adam.human.json)
recipes include a rig, a small smile, and matching brow colors. Try these poses from
the repository root with the release build of `human_preview`.

```sh
target/release/human_preview --human assets/humans/portrait-maja.human.json --package-root assets/packs --view face --yaw 9 --pitch 1 --gaze-target 0.18,1.38,1.45 --blink-seed 23
target/release/human_preview --human assets/humans/portrait-adam.human.json --package-root assets/packs --view face --yaw -9 --pitch 1 --gaze-target -0.18,1.56,1.45 --blink-seed 78
```

Use the following commands to inspect individual parts or to reload a recipe after an edit.

```sh
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --view face --watch
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --view face --part human.face/parts/eyes --isolate
cargo run --locked -p human_preview -- --human assets/humans/rigged.human.json --package-root assets/packs --view eyes --part human.face/parts/eyebrows --isolate
cargo run --locked -p human_tool -- generate assets/humans/dressed.human.json --package-root assets/packs
```

The `face` view aims at the head of each body shape. With `--watch`, a change of the `face` section in the JSON file
shows after a moment. The `eyes` view shows both eyes and brows.
Use `--view eye` to inspect the right lid margin and the lashes.
`--part` with `--isolate` shows one face part alone. `Tab` selects the next part.

## Programs

| Source | Image | Compiled program |
| --- | --- | --- |
| `assets/ips/pupil.ips` | 256 by 256: sclera, iris, pupil | `crates/human_core/programs/pupil.iprop` |
| `assets/ips/lashes.ips` | 1024 by 512, upper and lower roots and raised hairs | `crates/human_core/programs/lashes.iprop` |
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
- The upper lashes grow up from row 76. The lower lashes grow down from row 117.
  The contact shadows fade out at rows 107 and 109. Row 108 stays clear.
- The brow atlas has the regions `roots` (rows 0 to 191), `clusters` (192 to 447), and `fine_hairs` (448 to 511).
  Each raised brow or lash strip has a tile of 128 by 32 pixels. See the [atlas layout](../assets/ips/README.md#brow-atlas).
- Each crown of the teeth ends at the row `y = 60`; the rows 60 to 67 are clear, and the lower crowns start at the row 68.
  The mesh puts the biting edge at `v = 59 / 128`.
- For the eyes, teeth and tongue the right edge of the image is at the center line of the face.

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

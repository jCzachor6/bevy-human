# Face parts

The `face` section of a recipe builds the eyes, the eyelashes, the eyebrows, the teeth, and the tongue of a human.
No package supplies these parts. `human_core` builds their meshes on the fitted body.
Five [Infinite Props](https://infiniteprops.dev) programs paint their images when the human is built.
The skin of the body has programs of its own: see [painted skin](skin.md). So does the [makeup](makeup.md).

Without modifiers the face is [the one of the model](#the-head-of-the-model), the MakeHuman II `hm08` body. The generator only seats
the lips and the eyelids before it builds the face parts. The source model and the recipe stay unchanged.
[Modifiers of the generator](#the-structure-of-the-face) shape the bones, the muscles, and the lips of the face.

## One image for the two sides

For eyes, teeth, and tongue, the program draws the right side of the human (negative `X`).
The right edge of the image is at the center line of the face. The left side shows the mirror image.
The images of the brows and of the lashes hold colors of hair. Both sides use them, and the position
and the direction of each hair is in the mesh. The two sides have different hairs.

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

A seed selects the look of a part: the color family and the fibers of the iris, the size of the pupil,
the hairs of the brows and the lashes, the size and the place of each tooth and the shade of all.
The same seed gives the same result on each platform.
An input sets one property and does not change the others.

Brows and lashes belong to the hair and to the body of the human. Where the recipe has no input,
`human_core::face::resolved` derives it:

- The brows have the color of the [hair](hair.md). Beside light hair they are darker than the hair.
  The lashes are darker than the brows, and those of a woman are nearly black beside any hair.
  A human without hair gets a color from the seed.
- Gray hair gives gray brow hairs.
- The brows of a man are bushy, straighter, and lower than those of a woman. With age their hairs grow longer. The lashes of a woman are long
  and dense, so they read as a dark line from a distance. The lashes of a man are shorter and fewer, and his lower
  lashes are hardly visible. Values between `0` and `1` of `body.gender` mix both.

| Part | Input | Value | Function |
| --- | --- | --- | --- |
| `eyes` | `iris` | Color | Color of the outer part of the iris. |
| `eyes` | `inner` | Color | Color of the zone around the pupil. Without it, the zone follows from `iris`. |
| `eyes` | `pupil` | `0.15` to `0.8` | Radius of the pupil as a fraction of the iris radius. |
| `eyes` | `limbus` | `0` to `1` | Strength of the dark ring at the edge of the iris. Young eyes have a strong ring. |
| `eyes` | `redness` | `0` to `1` | Blood in the white of the eye: vessels and a pink tone in the corners. |
| `lashes` | `tint` | Color | Color of the lashes. |
| `lashes` | `length` | `0.5` to `1.4` | Scale of the lash length. |
| `lashes` | `fullness` | `0.5` to `1.5` | How dense and how thick the lashes are. With the length, it also sets the width of the dark line of their roots. |
| `lashes` | `lower` | `0` to `1.5` | How much of the lower lashes there is: their number, length, and width. |
| `eyebrows` | `tint` | Color | Color of the brow hairs. |
| `eyebrows` | `gray` | `0` to `1` | Fraction of gray hairs. |
| `eyebrows` | `bushy` | `0` to `1` | The kind of brow. `0` is groomed: even edges and a fine tail. `1` is bushy: longer, wilder hairs that stand off the skin, no clean edge, a blunt tail, and single hairs around it. Without it, a man has bushy brows and a woman groomed ones. |
| `eyebrows` | `thickness` | `0.25` to `1.5` | Scale of the height of the brow. `1` is the usual brow of the body: slim for a woman, and nearly twice as high for a man. |
| `eyebrows` | `arch` | `0` to `2` | Scale of the height of the arch. `0` is a straight brow, and `1` the usual one of the body. |
| `eyebrows` | `height` | `-1` to `1` | How far the brow sits above its usual place. `1` is 3 mm. |
| `eyebrows` | `fullness` | `0.2` to `1.5` | Scale of the usual number of hairs. |
| `eyebrows` | `length` | `0.5` to `1.6` | Scale of the usual length of the hairs. The bushy brows of an old man have longer ones. |
| `teeth` | `tint` | Color | Color of the teeth. The gums keep their color. |
| `teeth` | `wear` | `0` to `1` | The age of the teeth: darker enamel, shorter crowns and flat edges. Without it, it follows from `body.age`. |
| `tongue` | `tint` | Color | Color of the tongue. |

A color is the string `#rrggbb`. Recipe validation finds these errors before a build starts:

- An input name that the part does not have: `HUMAN_UNKNOWN_CONTROL`.
- A number where a color is necessary, or a color where a number is necessary: `HUMAN_RANGE`.
- A number outside its range, or a string that is not `#rrggbb`: `HUMAN_RANGE`.

For enabled brows and lashes, the seed and the inputs change the mesh. `tint` and `gray` change only the image, so a
new hair color keeps the geometry.
Each part uses its own seed if set. Otherwise it uses `face.seed`.
The geometry digest includes the effective seed and the resolved shape of each enabled hair part.
It also includes the `enabled` flag of each part.
The build key also contains the content digest of the compiled program of each enabled part,
as it contains the content digest of each package. A changed program thus gives a new build key.

The slots `eyes`, `eyebrows`, and `eyelashes` of the releases `0.1.x`, and the slots `teeth` and `tongue` of the releases
`0.2.x`, do not exist. A recipe that uses one of them is not valid, and the error names the `face` section. Convert such a recipe with `human_tool convert-recipe`;
see [build outputs and conversion](exports.md#recipe-conversion-between-releases).

## Geometry

| Part | Anchors on the base model | Mesh |
| --- | --- | --- |
| Eyes | The groups `helper-r-eye` and `helper-l-eye` | A sphere on its fitted helper group, with a diameter of about 32 mm for an adult, and a cornea that stands out by 5% of the radius. It has 19 circles of 48 vertices and two poles. The gaze axis is `+Z`. The image center is on that axis. |
| Lashes | The fitted eyelids of `hm08` | About 220 upper and 85 lower lashes for each eye of a woman, 110 and 20 for a man, and four strips: the shade of each lid on the eye, the line of the roots, and the tears. |
| Eyebrows | The skin triangles above each eye | About 280 hairs on each side of a woman and 540 on that of a man, over a strip on the skin that holds the shade between them. |
| Teeth | The groups `helper-upper-teeth` and `helper-lower-teeth` | 28 closed crowns, each with 10 rings of 16 vertices, and the gums of both arches. See [the teeth](#the-teeth). |
| Tongue | The group `helper-tongue` | The helper volume: 226 vertices, 224 quads. The image is projected from above on the rest positions; the center line of the tongue is the right edge of the image. |

The generator builds the parts from the fitted positions, after the body controls and the detail modifiers.
It uses the same rings as the skin atlas. The lips meet at the second ring. The generator pairs the
edges at equal horizontal positions and decreases the correction toward the cheeks. It leaves space
for an explicit jaw drop or a control that opens either lip. Both dental arches move by the same
distance to keep the bite. The two sides of the lip seam keep separate vertices and weights.
The [eyelid margins](skin.md#the-eyelids) follow each fitted sphere. They use the existing rings
of the skin mesh. The generator skips the correction when the model lacks these rings.
A prebuilt model already has the fitted positions.

### The head of the model

Without modifiers, a head has exactly the shape that the body targets of `hm08` give it. The generator moves only what must touch:

| Part | Change |
| --- | --- |
| Lids | The hidden root of each lid enters the ball of the eye. The free edge is at least 0.4 mm thick at the water line and 0.9 mm at the lashes. The line, the opening, and the crease of the lids stay. |
| Lips | Lips with a gap close it: each one goes half of the way, and the skin follows less and less. |
| Teeth and tongue | The arch goes close behind the skin of the lips, with its edge just below the line of the mouth. The tip of the tongue rests behind the lower teeth. |

A test compares 15 neutral heads with the plain targets. Outside the lids and the lips every point of the skin has the same place.

### The eyes

The iris takes the inner quarter of the image: a radius of 256 pixels on 1024. It has 11.8 mm on every head, as in life.
The eyeballs of `hm08` have from 27 to 32 mm, so the angle from the gaze axis to its edge follows from the radius of the ball. The
image ends at 1.7 radians. The cornea over the iris is a bulge of the mesh. The eye material
bends the view at the cornea, so the iris lies behind it: it stays round from the side, and its fibers move against
the reflections. A light that shines into the cornea brightens the opposite side of the iris. A wet film with its own
normal carries the sharp reflections. It covers the iris and, thinner, the white.
The normals of the mesh are those of the sphere. A viewer without the eye material thus shows a round, glossy eye.

### The teeth

The program `teeth.ips` lists the teeth of an adult in millimeters: the width, the height, and the depth of each crown, how it leans, and ten rings for each
kind of tooth, from the root to the middle of the biting face. The front teeth are broad and flat, and they touch each other near the lips, so
the lines between them are shallow. The corners of their edges get rounder toward the side, which leaves small gaps in the shape of a V. The edges
of the upper arch lie on a curve that rises to the back. `build-ips.sh` keeps the lists of four variants in `human_core`. The seed
of the part selects one, and the other half of the mouth has the next one.

The generator sets the crowns side by side on the line of the fitted helper arch and lofts them. The size of the teeth follows the length of that arch. The lower teeth stand
behind the upper ones, and the jaws of a calm face hang a little apart behind the closed lips. A gum with a thick margin lies around the necks and reaches between the crowns.

The upper teeth follow the head and the lower ones the jaw. The occlusion map darkens the teeth from the canines to the molars: lips and cheeks keep the light out, and no lamp of a
scene shows that. The material of the [skin](skin.md#lines-of-an-expression) adds the soft shade of the upper lip, which moves with the expression.

### Brows and lashes

The programs of the brows and the lashes do not only paint. They also list hairs: for each hair the place of its root,
its direction, length, bend, width, and tone. The script `build-ips.sh` keeps the lists of four variants in `human_core`,
so the generator needs no runtime to build the mesh. The seed of the part selects the variant. The other side of
the face has the next one.

A brow hair starts at its place along the brow line and follows the skin. The generator finds the triangle of the rest
head at each of the five knots of the hair and uses the same three barycentric weights for the fitted position,
the normal, and the joint influences. The hair rises up to 1.5 mm, and in a bushy brow up to 2.5 mm. Beside the nose the hairs stand up. Along the
brow, the lower hairs rise and the upper hairs lie down, so both meet above the middle. The first hairs beside the nose and the last
ones of the tail are few and fine, so a brow has no drawn end. The program lists two kinds of brows, groomed and bushy, each with a
line of its own. A value of `bushy` between `0` and `1` takes a share of the hairs of each and a line between both.

A lash grows from the edge of its fitted lid, in a few rows half a millimeter deep. It goes to the front first, then most
of its turn follows in the last half. Lashes near the nose lean to the nose, and those near the temple to the temple.
About 25 uneven tufts share a direction and meet at their tips. The outer third has the most and the longest lashes.
Each lash uses the joint influences of its root along its full length, so it goes with the lid.

The roots stand on a dark line, a strip on the skin along the edge of the upper lid. It covers the free margin and up to
1.5 mm of the lid, the widest over the outer half. From the distance of a portrait this line is what one sees of the
lashes. A smooth, lit lid mirrors its surroundings over dark paint; the strip has no reflection, so it stays dark. The
[refined body](rig-and-skinning.md) lies above the polygons between two rings of the lid. The hairs and the strips of the lids
therefore stand on the same smooth surface as the body draws, and not on the polygons.

Each hair is a ribbon of quads with the real width of a hair, 0.04 to 0.10 mm at the root. The strand material of the plugin
turns it to the viewer. It gives a hair that is narrower than a pixel one pixel, and makes it transparent by the same
factor. A brow thus looks the same with and without MSAA, near and far. At L1, every second hair remains.
From L2 on, only the strips remain: the image of the brow on the skin, and the shade and the root line of the lids.

The shade strips lie over the cornea and move with their lids. A closing lid thus darkens the eye below it, and the eye
turns below its shade.

With a rig, each vertex of a face part takes the skin weights of its anchor. The eyes follow the eye joints,
the lashes follow the lids, the brows follow the skin, the upper teeth follow the head, the lower teeth follow the jaw,
and the tongue follows the tongue joints. Poses, expressions, and clips thus move the parts.

The parts are surfaces of the human, after the fitted attachments, in this order:

| Part ID | Material ID | Material | Material maps |
| --- | --- | --- | --- |
| `human.face/parts/eyes` | `human.face/materials/eyes` | Opaque, roughness `0.12` | None |
| `human.face/parts/lashes` | `human.face/materials/lashes` | Alpha blending, two-sided, roughness `0.7` | None |
| `human.face/parts/eyebrows` | `human.face/materials/eyebrows` | Alpha blending, two-sided, roughness `0.7` | None |
| `human.face/parts/teeth` | `human.face/materials/teeth` | Opaque | Roughness, ambient occlusion, clear coat, subsurface scattering, thickness |
| `human.face/parts/tongue` | `human.face/materials/tongue` | Opaque | Roughness, ambient occlusion, clear coat |

A roughness map replaces the roughness of the material. A painter that gives no roughness map gives roughness
`0.22` to the eyes, `0.3` to the teeth and `0.5` to the tongue. The teeth and the tongue have the material
of the [skin](skin.md#light), which shows all their maps. The clear coat of the eyes needs the feature
`material-maps`.

At the levels L0 and L1 the plugin gives the eyes an `EyeMaterial`, and the brows and lashes a `StrandMaterial`.
Both are a `StandardMaterial` with an extension. `bevy_human::human_material` reads the standard material, and
`edit_human_material` changes it. Brows and lashes cast no shadow.

No package holds these IDs. The package ID `human.face` is reserved, and a recipe cannot select it.
`human_assets::export::resolve_material` paints the image of a face material from the `face` section.
The plugin, the baked file, and the GLB writer use that function.

A model without the helper groups of a part does not get that part. The build result then has a diagnostic
at `/face` (eyes, lashes, eyebrows) or at `/face/teeth` or `/face/tongue`.

## The structure of the face

The macro shapes and the modifiers of MakeHuman give a head its proportions. They leave its structure soft:
the bones, the muscles, and the edges of the lips. `human_core` therefore has modifiers of its own, with the
prefix `sculpt/`. Each is a set of smooth fields along curves on the rest head. The generator computes the fields once when
it loads the targets of `hm08`. After that a sculpted modifier behaves like every other modifier: it is in the catalog, it has
a range of `-1` to `1`, and an unknown name or a value outside the range is an error.

```json
"modifiers": { "sculpt/cheekbone": 0.6, "sculpt/jaw-line": 0.5, "sculpt/lid-hood": -0.3 }
```

The default of each one is `0`: a recipe that names none of them has the plain head of the model.

| Modifier | `1` | `-1` |
| --- | --- | --- |
| `sculpt/temple` | Full temples | Hollow temples behind the brow bone |
| `sculpt/brow-ridge` | A strong bone over the eyes | A flat forehead |
| `sculpt/brow-lift` | High brows | Low, stern brows |
| `sculpt/socket-depth` | Deep eyes | Shallow sockets |
| `sculpt/lid-hood` | Skin hangs over the crease of the upper lid | An open upper lid |
| `sculpt/tear-trough` | A groove from the inner corner of the eye to the cheek | A full lower lid |
| `sculpt/nose-bridge` | A high, narrow bridge | A low, broad bridge |
| `sculpt/nose-tip` | A tip with clear planes | A round, soft tip |
| `sculpt/nose-wing` | Wings with a clear crease | Wings that blend into the cheek |
| `sculpt/cheekbone` | High cheekbones | Flat cheekbones |
| `sculpt/cheek-front` | A round, full cheek below the eye | A flat cheek |
| `sculpt/cheek-hollow` | A hollow below the cheekbone | Full cheeks |
| `sculpt/nasolabial-fold` | A fold from the nose past the mouth | A smooth cheek |
| `sculpt/philtrum` | A groove with ridges under the nose | A flat upper lip |
| `sculpt/lip-border` | A raised edge of the red | A soft edge |
| `sculpt/cupids-bow` | Two peaks and a dip | A plain arc |
| `sculpt/upper-lip` | A full upper lip | A thin upper lip |
| `sculpt/lower-lip` | A full lower lip | A thin lower lip |
| `sculpt/mouth-width` | A wide mouth | A narrow mouth |
| `sculpt/mouth-rise` | Raised corners of the mouth | Dropped corners |
| `sculpt/mouth-corner` | Corners that sink in | Flat corners |
| `sculpt/chin-fold` | A fold between the lower lip and the chin | A straight chin |
| `sculpt/chin` | A strong, square chin | A small, round chin |
| `sculpt/jaw-angle` | Wide angles of the jaw | Narrow angles |
| `sculpt/jaw-line` | A clear edge of the jaw | A soft edge |
| `sculpt/neck-muscles` | Visible muscles from the ear to the breastbone | A smooth neck |
| `sculpt/adams-apple` | A visible larynx | A flat throat |
| `sculpt/collar-bones` | Visible collar bones | Covered collar bones |

The modifiers of `sculpt/` work with each other and with those of MakeHuman. A test builds four heads with six mixes at the
ends of the range and looks for folded skin.

## Eye contact and blinking

Add [`HumanFaceMotion`](../crates/bevy_human/src/face_motion.rs) to a rigged actor to enable
blinking. Set `target` to a world position in meters. The eyes turn toward one point in front of
the head. The plugin limits the turn and keeps the point at least eight eye spacings away.
Clear the target or put it behind the actor to return smoothly to the authored gaze.

The plugin needs both fitted eyes and the horizontal, vertical and lid controls of the UAL rig.
For an empty pose it loads the units from the pinned packages on first use. It samples temporary
values before it applies the face pose. The values in `HumanFacialPose` stay unchanged. A manual
lids of an expression blink too: they close from where the expression has them, and open to it again. An eye that winks stays shut.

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
| `assets/ips/pupil.ips` | 1024 by 1024: sclera, iris, pupil | `crates/human_core/programs/pupil.iprop` |
| `assets/ips/lashes.ips` | 1024 by 512: the strips of the lids and eight colors of hair. It also lists the lashes. | `crates/human_core/programs/lashes.iprop` |
| `assets/ips/eyebrows.ips` | 1024 by 512: the bed of a brow and eight colors of hair. It also lists the line and the hairs of the brow. | `crates/human_core/programs/eyebrows.iprop` |
| `assets/ips/teeth.ips` | 512 by 256: a cell for each tooth of the half of both arches, and the gum. It also lists the crowns with their rings. | `crates/human_core/programs/teeth.iprop` |
| `assets/ips/tongue.ips` | 128 by 256: the right half of the tongue, seen from above | `crates/human_core/programs/tongue.iprop` |

The crate `human_core` contains the compiled programs, and the crate `human_face` runs them. A build of this workspace does not compile `.ips` files.
The file `assets/ips/README.md` describes what each seed rolls and the seeds of the review sheet.
To change a program:

1. Change the `.ips` file. The [iprop-asset skill](https://github.com/jCzachor6/iprop-asset-skill) shows how to check each seed.
2. Compile the programs with the compiler `ipc` of the Infinite Props SDK 2.2.0:

   ```sh
   scripts/build-ips.sh path/to/sdk/bin/ipc
   ```

3. Run the tests:

   ```sh
   cargo test --locked -p human_face -p human_core
   ```

The script writes the hash of each source next to its program, and the lists of hairs into `lashes.hairs` and
`eyebrows.hairs`. It needs `ipgen` of the SDK for the lists. A test fails when a source changed
and the script did not run. Two more tests compare the inputs of the programs with the table
`FaceKind::painted_inputs` in `human_core::face`, and the lists with a run of the programs. Change that table together with
the inputs of a program.

The meshes use these values of the images. Do not change them in a program only:

- The iris is at the center of the eye image and has a radius of 256 pixels. The seed changes it by up to 1.7%.
- The bottom half of the images of the brows and the lashes holds eight rows of hair color from dark to light, 32 pixels
  each, from the root at the left to the tip at the right. The hairs are even over the rows. The program of the brows
  paints one row after the other gray with `gray`.
- The top half of the lash image holds the strips: the shade of the upper lid (rows 0 to 127) and of the lower lid
  (128 to 191), the line of the roots (192 to 223), and the tears (224 to 255).
- The top half of the brow image is the bed. It shows the brow from `x = -0.05` to `1.07` and from `y = 1.45` to `-1.45`,
  with 88 pixels for half of the height of the brow.
- Each tooth has a cell of 64 by 128 pixels, with its neck at the top. The first incisor has the cell at the right edge, the upper arch is in
  the top half of the image, and the first 64 columns are the gum.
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
        // `PaintInput::Number`). Pass `job.mesh` to the skin programs.
        // Use `job.size` if set.
        // Return the RGBA pixels, the normal pixels of a program that has a normal
        // output, and its material maps (`MapKind`).
        todo!()
    }
}

set_painter(Box::new(GamePainter));
```

A painter runs any compiled program: the face parts and the [painted skin](skin.md) use the same interface.
The programs are compiled by `ipc` 2.2.0, so a painter needs an Infinite Props runtime 2.2.0 (the layers of the skin state how a regional draw blends into the image).
Several threads call `run` at the same time. Call `set_painter` one time, before the first human is built.
A second call has no effect and returns `false`.
Without the feature and without a painter, a build with an enabled face part or with the painted skin fails,
and the error tells you that the build has no painter.

## Known limits

- The wide smile that shows the teeth does not look natural yet. The small smile with closed lips, which is half of the expression, does.
- The body mesh has a small rim beside each corner of the mouth. A low lamp from the other side lights its inner wall, which leaves a small bright dot.
- Strong values of `eyes/*-epicanthus-in|out` lift the skin at the inner corner of the eye off the ball, as in the raw shape. A gap shows there, also below a shut lid.
- `sculpt/...` moves the skin within 3 mm of a corner of the mouth in one piece. It can move the corner, but not change its shape.
- An exported file has the hairs of the brows and the lashes with their real width. A viewer without the strand material shows them thinner from afar, and with aliasing.

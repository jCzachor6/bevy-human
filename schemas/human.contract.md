# Human recipe semantic contract

This file supplements `human.schema.json`. Both files form the release contract.
The contract is complete for the planned first release. Some capabilities are unavailable in S1.
Use explicit capability checks. A valid recipe must not be treated as a completed character build.

## Release boundary

Human recipes have no `schema_version` or replacement version field.
The installed product release selects the supported contract: its major, and for a `0.x` release also its minor.
Every field addition, removal, rename, type, enum, range, required-field, default,
or interpretation change requires a greater major in the next release.
While the major is `0`, a greater minor is sufficient. Optional additions also require this increase.
A patch release never changes the contract.

Keep workspace product versions aligned. Release `0.1.0` is the first baseline.
Before a release, compare the generated schema and this semantic contract with the previous release tag.
A first release establishes the baseline. `human_tool check-schema-release` enforces the rule.
Recipes cannot identify their source release. A conversion between releases must receive
the source release explicitly and write a separate output with a change report.
`human_tool convert-recipe` converts a recipe of the releases `0.1.x` to `0.6.x`.
Package revisions and binary format versions are separate identities.

## Input and identities

- Require `format: "bevy-human"`, a nonempty `packages` list, and a qualified `model` ID.
- Reject unknown fields outside `metadata` and duplicate object keys at every depth.
- IDs are case sensitive. Asset IDs contain a package and one or more `/`-separated segments.
  Segments use ASCII letters, digits, `.`, `_`, and `-`. Reject empty, `.` and `..` segments,
  absolute paths, backslashes, URLs, and traversal. IDs are at most 256 bytes.
- Package IDs use one segment. Each selected package has an exact immutable revision label
  of 1 to 128 ASCII letters, digits, `.`, `_`, or `-`, excluding `.` and `..`.
  A package ID can occur once. No loading operation downloads packages or scans source folders.
- The display `id` defaults to `human` and is at most 128 Unicode characters.
- The generation `profile` defaults to `human-default`. The model must declare support for it.
  This is a generation rule set, not a schema version.
- Catalog references must exist in a selected package and match all required dependency revisions.
  Model content digests establish base compatibility. Similar names and vertex counts are insufficient.

## Defaults and ranges

All recipe numbers must be finite. Do not silently clamp invalid values.

| Field | Default | Range or rule |
| --- | --- | --- |
| `body.gender`, `age`, `muscle`, `weight`, `height`, `proportions`, `breast_size`, `breast_firmness` | `0.5` each | `[0,1]`, normalized shape controls, not physical measurements |
| `body.phenotype` | Equal thirds for `african`, `asian`, `caucasian` | Each `[0,1]`, sum within `1e-6` of one; normalize only this rounding difference |
| `modifiers` | Empty | Catalog detail IDs and ranges. Paired controls normally `[-1,1]`, single controls normally `[0,1]`. Reject macros in this map. Missing details use catalog defaults. A model with the ID `human.core/models/hm08` also has the controls `sculpt/...` of the generator: see [the structure of the face](../docs/face.md#the-structure-of-the-face). Their default is `0`. |
| `surface.material` | `null`: the painted skin, or the model default for a model without the skin layout | Selected material ID |
| `surface.tint_srgba` | `[1,1,1,1]` | Four `[0,1]` components; RGB is sRGB, alpha is linear |
| `surface.roughness`, `metallic` | `null`, no override | `[0,1]` when present; replace scalar factors |
| `face.seed` | `0` | Integer from `0` to `4294967295` |
| `face.eyes`, `face.lashes`, `face.eyebrows`, `face.teeth`, `face.tongue` | `enabled` is `true`, `seed` is `null`, `inputs` is empty | See "Face parts" |
| `skin.seed` | `null`, use `face.seed` | Integer from `0` to `4294967295` |
| `skin.inputs` | Empty | See "Painted skin" |
| `skin.layers` | Empty: each layer is on with the seed of the skin | Map from a layer name to `enabled` (default `true`), `seed` (default `null`), and `inputs` (default empty) |
| `hair` | Absent: a bare scalp | See "Scalp hair" |
| `beard` | Absent: clean shaven | See "Beards" |
| `makeup` | Absent: no makeup | See "Makeup" |
| `attachments` | Empty | Explicit ordered choices |
| `attachments[].inputs` | Absent: the look of the garment | See "Dyes, wear and dirt" |
| `geometry.origin` | `feet` | `feet` or `source` |
| `geometry.proxy` | `null` | Compatible selected proxy asset |
| `geometry.subdivision` | `1` | `0`, `1` or `2`: how often the drawn surface of the body is refined at full detail |
| `rig` | `null` | No skeleton unless selected |
| `rig.skinning` | `cpu_full` | `cpu_full` or `gpu4` |
| `pose.body_units`, `face_units` | Empty | Imported unit IDs and catalog ranges |
| `pose.expression` | `null` | Asset and optional `weight`, default `1`, in `[0,1]` |
| `pose.animation` | `null` | Asset and playback values below |
| `animation.time_seconds` | `0` | Finite and non-negative |
| `animation.speed` | `1` | Finite and non-negative |
| `animation.loop` | `true` | Boolean |
| `animation.root_motion` | `in_place` | `in_place`, `preserve`, or `extract` |
| `metadata` | Empty object | Bounded application data; excluded from geometry identity |

Partial `body`, `phenotype`, `surface`, `face`, face part, `skin`, skin layer, `hair`, `makeup`, part of the makeup, `geometry`, and `pose` objects fill omitted fields from these defaults. A `hair` object requires `style`.
For example, an explicitly changed phenotype channel must still produce a valid total with the remaining channels.
There is no implicit symmetry, randomization, LOD, subdivision, or fallback to a similar asset.
The face parts and painted skin use seeds and the symmetry rules below. The seeds of the brows and the lashes select their hairs, which are mesh geometry.

## Native generation rules

Generation uses meters, right-handed axes, `+Y` up, and a human that faces `+Z`.
The initial `hm08` adapter converts source units by `0.1` once, during asset import.
`feet` origin translates the lowest visible rest-body point to `Y = 0`.
Helpers, attachments, footwear, animation, and host world transforms do not define that origin.

Use additive sparse detail deformation and continuous piecewise-linear macro interpolation.
The age knots are `0`, `0.1875`, `0.5`, and `1`: about 1, 10, 25, and 90 years. Between two knots the body is a blend of both, so an
adult has an age of `0.5` or more. A value of `0.4` is no adult of 20 years: a third of its shape is a child's. The body
is 11 to 12 cm shorter and has a larger head for its size.
Keep positive contributions without MakeHuman pruning thresholds.
Logical vertex identity is separate from UV and render vertex identity.
Use area-weighted smooth normals and the declared convex-quad fan rule.

Fitted attachments use affine body references plus a scaled offset.
Affine weights can be negative and must sum to one within the imported tolerance.
Bone weights use a separate finite, non-negative normalization policy.
`cpu_full` retains all native influences. `gpu4` keeps the four strongest,
breaks ties by bone index, normalizes, and reports discarded weight.

## Attachments and materials

The only slot is `clothes`. It permits multiple enabled assets. Reject duplicate enabled asset IDs.
The slots `eyes`, `eyebrows`, and `eyelashes` of the releases `0.1.x`, and the slots `teeth` and `tongue` of the
releases `0.2.x`, are removed. The `face` section builds these parts.
Version `0.7.0` removes the `hair` slot. Reject it, also in a disabled attachment.
The `hair` object selects scalp hair (see "Scalp hair"). No conversion keeps an older hair selection.
Each asset must support its slot and model digest. An omitted material uses the asset default.
`enabled` defaults to `true`. Disabled entries retain author choices and produce no geometry or masks.
Their selected references must still be valid catalog entries.
A proxy belongs in `geometry.proxy` and cannot also be an enabled attachment.

`geometry.subdivision` changes the drawn surface only. Controls, fits, masks, weights, and landmarks use the logical mesh of the model.
Each step makes four polygons of one. With `0` the polygons of the model are drawn as they are.
A proxy replaces the refined body. The package of a garment says how often the garment is refined.

Process active layers by imported `z_depth`. Input attachment order breaks equal-depth ties.
Hide a body triangle only when all three logical vertices are masked.
Hide a polygon of a refined surface only when all of its logical corners are masked.
For an attachment, only contributing affine reference slots affect masking.
Tint multiplies material color and texture after the correct color-space conversion.
Report approximate legacy material conversion rather than claim identical source shading.

## Face parts

The `face` section builds the eyes, the eyelashes, the eyebrows, the teeth, and the tongue. No package supplies them.
The generator builds each mesh on anchors of the fitted body and paints one image for each part.
A model without the anchors of a part does not get that part, and the result has a diagnostic at `/face`
(eyes, lashes, eyebrows), `/face/teeth`, or `/face/tongue`.

Each part (`eyes`, `lashes`, `eyebrows`, `teeth`, `tongue`) has `enabled`, `seed`, and `inputs`.
A disabled part produces no geometry and no image. Its inputs are still checked.
A part uses its own `seed`. If that seed is `null`, the part uses `face.seed`.
The same seed and inputs give the same image on each supported platform.

For eyes, teeth, and tongue, an image shows the right side of the human as seen from the front.
The right side is the side of negative `X`. The right edge of the image is thus at the center line of the face.
The right side of the face shows the image. The left side shows its mirror image.
Each side is built on the anchors of that side, so a face that is not symmetric keeps its shape.

The eyebrows and the lashes are hairs of mesh geometry. The effective seed of the part selects one of four variants, and the
other side has the next variant. Both sides have the same shape. The inputs of these parts change the mesh. `tint` and `gray` change
only the image, and `bushy` changes both. One image serves both sides and every seed.

An input of the eyebrows or the lashes that the recipe omits follows from the other fields:

- `eyebrows.tint` is `hair.tint`, darker by up to 36% beside light hair. `lashes.tint` is darker again. Without a hair tint, both follow
  the color that the generator gives to the hair.
- `eyebrows.gray` is `0.7 * hair.gray^1.5`.
- `eyebrows.bushy` rises smoothly from 0 to 1 between the values 0.15 and 0.85 of `body.gender`. The usual shape of the brows follows it.
- The other shapes run between the values of a woman and of a man with `body.gender`. The seed varies those of the brows.

The shape inputs of the eyebrows in a recipe count from these usual brows: `thickness`, `arch`, `fullness`, and `length` scale them, and `height` adds to theirs. The result stays in the range of the input.

A seed selects each property of an image. An input replaces one property and does not change the others.
A color is the string `#rrggbb` with hexadecimal digits in upper or lower case.
Reject an unknown input name with `HUMAN_UNKNOWN_CONTROL`.
Reject a value of the incorrect kind and a number outside its range with `HUMAN_RANGE`.

| Part | Input | Value |
| --- | --- | --- |
| `eyes` | `iris` | Color of the outer part of the iris |
| `eyes` | `inner` | Color of the zone around the pupil |
| `eyes` | `pupil` | `[0.15,0.8]`, pupil radius as a fraction of the iris radius |
| `eyes` | `limbus` | `[0,1]`, strength of the dark ring at the edge of the iris |
| `eyes` | `redness` | `[0,1]`, blood in the white of the eye |
| `lashes` | `tint` | Color of the lashes |
| `lashes` | `length` | `[0.5,1.4]`, scale of the lash length |
| `lashes` | `fullness` | `[0.5,1.5]`, scale of the number of lashes |
| `lashes` | `lower` | `[0,1.5]`, scale of the lower lashes |
| `eyebrows` | `tint` | Color of the brow hairs |
| `eyebrows` | `gray` | `[0,1]`, fraction of gray hairs |
| `eyebrows` | `bushy` | `[0,1]`: a groomed brow, or a bushy one |
| `eyebrows` | `thickness` | `[0.25,1.5]`, scale of the height of the brow |
| `eyebrows` | `arch` | `[0,2]`, scale of the height of the arch |
| `eyebrows` | `height` | `[-1,1]`, place of the brow above the eye, in steps of 3 mm |
| `eyebrows` | `fullness` | `[0.2,1.5]`, scale of the number of hairs |
| `eyebrows` | `length` | `[0.5,1.6]`, scale of the length of the hairs |
| `teeth` | `tint` | Color of the teeth |
| `teeth` | `wear` | `[0,1]`, the age of the teeth. By default it follows from `body.age` |
| `tongue` | `tint` | Color of the tongue |

### Dyes, wear and dirt

The object `inputs` of an attachment changes the look of the garment and not its shape. All its fields are optional, and
an absent field keeps the value of the material of the garment:

- `primary`, `secondary` and `trim` are colours as `#rrggbb`: the dyes of the first, the second and the third fabric.
  The images of the garment tell where each fabric is. A garment can have fewer fabrics; a dye without a fabric has no effect.
- `wear` from `0` to `1` rubs the edges and the raised places. `dirt` from `0` to `1` soils the hems and the folds.

The images of a garment are the same for all actors that wear it. The object is not a part of the geometry identity.
A garment without garment images, such as one from `fit-clothes`, ignores the object.

The face surfaces follow the attachments in draw order: eyes, lashes, eyebrows, teeth, tongue.
Their part IDs are `human.face/parts/<part>` and their material IDs are `human.face/materials/<part>`.
The package ID `human.face` is reserved. Reject it in `packages`.
The skin weights of a face part come from its anchors, so poses, expressions, and clips move it with the face.

## Painted skin

Without `surface.material`, the body gets the painted skin: the material `human.skin/materials/body`
with a color image, a normal image, and material maps of 2048 by 2048 pixels in the texture layout of the base model `hm08`.
A model with another texture layout gets its default material, and the result has a diagnostic at `/skin`.
The package ID `human.skin` is reserved. Reject it in `packages`.

The skin is a base and the layers `complexion`, `blush`, `age`, `freckles`, `moles`, `stubble`, `scalp`, and `dirt`, painted in this order.
The base uses `skin.seed`, or `face.seed` when `skin.seed` is `null`. A layer uses its own `seed`;
if that seed is `null`, the layer uses the seed of the skin. A layer that `skin.layers` does not name is on,
except `dirt`, which is off, and `scalp` and `stubble`, which follow the hair and the beard.
A man (`body.gender` above `0.55`) without a beard has a faint `stubble`, the shade of a shaved beard.
A disabled layer is not painted. Its inputs are still checked. Reject an unknown layer name, `base` included,
with `HUMAN_UNKNOWN_CONTROL`. Inputs follow the rules of the face parts.

| Owner | Input | Value |
| --- | --- | --- |
| `skin` | `tone` | Color of the skin |
| `skin` | `lips` | Color of the lips |
| `skin` | `lip_fullness` | `[0,1]`: how far the red of the lips goes |
| `skin` | `lip_gloss` | `[0,1]`: how wet the lips are |
| `skin` | `lid_shade` | `[0,1]`: how dark the upper eyelids are |
| `skin` | `under_eye` | `[0,1]`: how dark the skin under the eyes is |
| `complexion` | `pores`, `oiliness`, `capillaries`, `pigmentation`, `cavity`, `fine_wrinkles` | `[0,1]` each |
| `blush` | `strength` | `[0,1]` |
| `blush` | `tint` | Color of the blush |
| `age` | `strength` | `[0,1]`; without it, the strength follows `body.age` |
| `freckles` | `amount` | `[0,1]` |
| `freckles` | `tint` | Color of the freckles |
| `moles` | `amount` | `[0,1]` |
| `stubble` | `amount` | `[0,1]`: how dense and how dark the shaved beard is; `1` is the ground of a grown beard |
| `stubble` | `lip`, `chin` | `[0,1]` each: the amount for the moustache and for the goatee; without it, `amount` |
| `stubble` | `length` | `[0,1]`: from hair that ends at the skin to tips of about 1 mm |
| `stubble` | `tint`, `gray` | Color of the hair, and the fraction of gray hair |
| `scalp` | `strength` | `[0,1]`: how dark the roots of the hair make the skin; `0` hides them |
| `scalp` | `tint`, `gray` | Color of the hair, and the fraction of gray hair |
| `scalp` | `part` | `[0,1]`: `0` for no part, `1` for a clear one |
| `scalp` | `bald` | `[0,1]`: `0` for a full head, `1` for hair only at the sides and the back. Reserved: the program of release `1.0.0` accepts it and paints the same scalp |
| `dirt` | `amount` | `[0,1]`: from clean skin to thick grime |
| `dirt` | `tint` | Color of the dirt |
| `scalp` | `temples` | `[0,1]`: how far the outline of the hair goes back at the temples |
| `scalp` | `bays` | `[0,1]`: how far the outline of the hair moves in and out; `1` for hair that is combed back |

The layer `scalp` shows the roots of the hair. With a `hair` object, its seed and each input that the recipe
does not set follow the hair. Without a `hair` object the layer is off, unless `skin.layers` names it: that is
a shaved head.

The base and `blush` show on the left side the mirror image of the right side. `age`, `freckles`, `moles`, and `dirt`
are painted for each side: the number and the color of their marks are the same on both sides, their places are not.
At each seam of the body the colors of the base go to the mean of both sides.
The same skin values give the same images on each supported platform, with any number of threads.
`surface.tint_srgba`, `surface.roughness`, and `surface.metallic` apply to the painted skin.
`surface.roughness` replaces its roughness map.

## Makeup

The optional `makeup` object paints makeup over the painted skin. Without it the face wears none.
It has the parts `eyeshadow`, `eyeliner` and `lipstick`, painted in this order after all layers of the skin.
A part that the object does not name is not worn. A part has `enabled` (default `true`), `seed` (default `null`)
and `inputs` (default empty), as a layer of the skin has. A part without a seed uses `makeup.seed`, and if that
is `null`, the seed of the skin. An input that the recipe does not set is rolled for a natural look.
Inputs follow the rules of the face parts. Their errors have the pointer `/makeup/<part>/inputs/<input>`.

| Part | Input | Value |
| --- | --- | --- |
| `eyeshadow` | `tint` | Color in the crease and at the outer corner |
| `eyeshadow` | `lid` | Color on the lid up to its fold |
| `eyeshadow` | `strength` | `[0,1]`: how dense the powder is |
| `eyeshadow` | `height` | `[0,1]`: how far up it goes, from 7 mm to 14 mm above the lashes |
| `eyeshadow` | `outer` | `[0,1]`: how far it goes past the outer corner, from 1.5 mm to 10 mm |
| `eyeshadow` | `lower` | `[0,1]`: how much of it is below the eye |
| `eyeshadow` | `shimmer` | `[0,1]`: from dry powder to satin |
| `eyeliner` | `tint` | Color of the line |
| `eyeliner` | `strength` | `[0,1]`: how dense the line is |
| `eyeliner` | `width` | `[0,1]`: from a line of 0.8 mm to one of 4 mm |
| `eyeliner` | `wing` | `[0,1]`: how long the wing at the outer corner is |
| `eyeliner` | `lower` | `[0,1]`: how strong the line below the eye is, and how far it goes toward the nose |
| `eyeliner` | `smudge` | `[0,1]`: from a sharp line to a smoky one |
| `lipstick` | `tint` | Color of the lips |
| `lipstick` | `strength` | `[0,1]`: how dense the color is |
| `lipstick` | `gloss` | `[0,1]`: from matt to wet |
| `lipstick` | `fullness` | `[0,1]`: how far the color goes, as `lip_fullness` of the skin, which it follows when the recipe sets only that |

The makeup covers the skin: its color, roughness, occlusion and clear coat replace those of the skin as far as it
covers it. Both sides of the face have the same makeup. Eyeshadow and eyeliner lie on the fitted lids of the body,
so the images of a skin that wears them belong to that body.

## Scalp hair

Version `0.7.0` adds the optional `hair` object. Without it the scalp is bare. The generator of this project
draws the hair from its own programs and fits it to the body. No package supplies it.
The package ID `human.hair` is reserved. Reject it in `packages`.

| Field | Default | Range or rule |
| --- | --- | --- |
| `hair.style` | Required | `loose_waves`, `textured_crop`, `woven_braid`, `tied_tail`, `tight_coils`, `low_knot`, or `half_tail` |
| `hair.seed` | `null`, use `face.seed` | Integer from `0` to `4294967295` |
| `hair.length` | `1` | `[0.7,1.3]`, scale of the length of the locks |
| `hair.density` | `1` | `[0.6,1.4]`, scale of the number of locks and strands |
| `hair.curl` | `null`, use the curl of the style | `[0,1]` |
| `hair.tint` | `null`, a colour that the generator picks | Colour `#rrggbb` |
| `hair.gray` | `0` | `[0,1]`, the fraction of gray strands |
| `hair.motion` | `false` | Boolean. Moving hair requires a `rig`; a static portrait does not. |

The curl of a style is `0.35` for `loose_waves` and `half_tail`, `0.20` for `textured_crop`, `0.25` for `woven_braid`,
`0.30` for `tied_tail` and `low_knot`, and `0.85` for `tight_coils`.
Reject an unknown field of `hair` with `HUMAN_UNKNOWN_FIELD`, and a missing `style`, an unknown style, or a value
of the incorrect kind with `HUMAN_STRUCTURE`. Reject a number outside its range and a tint that is not `#rrggbb`
with `HUMAN_RANGE`, and `motion` without a rig with `HUMAN_RIG_REQUIRED`. Each pointer is the field under `/hair`.
The object has no field of the hair of earlier releases: no asset, no material, and no solver settings.

The style, the effective seed, the length, the density, and the effective curl give the shape of the hair.
The gender and the age of the body tell how far the outline of the hair goes back at the temples.
The tint, gray, and motion do not change the rest geometry.
The hair grows on a scalp chart of the body topology of `hm08`. Reject a model with another body topology
with `HUMAN_INCOMPATIBLE_ASSET` at `/hair`. A build of hair needs the identity of its generator, which the
asset layer supplies. A build without it rejects the recipe with `HUMAN_UNSUPPORTED_FEATURE` at `/hair`.
The embedded generator builds all seven styles. A build without the programs gives a bare scalp, and the result has a diagnostic at `/hair`.

## Beards

The optional `beard` object selects facial hair. Without it the face is clean shaven. The generator of the hair draws it.

| Field | Default | Range or rule |
| --- | --- | --- |
| `beard.style` | Required | `stubble`, `short_beard`, `full_beard`, `long_beard`, `moustache`, or `goatee` |
| `beard.seed` | `null`, use `face.seed` | Integer from `0` to `4294967295` |
| `beard.length` | `1` | `[0.7,1.3]`, scale of the length of the hairs |
| `beard.density` | `1` | `[0.6,1.4]`, scale of the number of hairs |
| `beard.curl` | `null`, use the curl of the style | `[0,1]`. Above `0.5` the hairs are coiled |
| `beard.tint` | `null`, the colour of the hair, a little lighter and warmer | Colour `#rrggbb` |
| `beard.gray` | `null`, that of the hair | `[0,1]`, the fraction of gray hairs |
| `beard.motion` | `false` | Boolean. It requires a `rig`. Only `long_beard` moves. |

The curl of a style is `0` for `stubble`, `0.10` for `short_beard`, `moustache` and `goatee`, `0.20` for `full_beard`
and `0.30` for `long_beard`. Below the hair `tight_coils` it is `0.80` for each style.
Without a `hair` object the colour starts from the one that the generator picks for the hair, and no hair is gray.
The rules and the errors of `hair` apply, with pointers under `/beard`. The style, the effective seed, the length, the
density, and the effective curl give the shape. The tint, gray, and motion do not change the rest geometry.

## Rig, pose, and animation

A nonempty pose requires a selected compatible rig.
Body unit maps and an animation are mutually exclusive in the first release.
Face unit entries replace corresponding expression entries and layer over the body animation.
Keep ordered expression composition. Convert pose data to the target rig's rest-relative bases.
Validate all target joints and backend limits before accepting `gpu4`.

The required generated rig is UAL1. Preserve its 65 canonical joint names,
case, parent paths, and initial skin order. Append supplementary bones after them.
Both supplied 120-clip GLBs are required: ordinary and `_RM` use separate asset namespaces.
Adapt source TRS tracks to fitted human proportions. Source-static offsets must not reset bone lengths.
A source offset from the source rest pose, constant or not, moves a joint by its scaled difference only.
`time_seconds` and `speed` have no upper limit. Playback must stay responsive and finite for each accepted value.
A start time after the clip end wraps when `loop` is true and stops at the clip end when `loop` is false.
It does not add root motion.

`in_place` removes horizontal root motion relative to the playback baseline and retains vertical motion.
`preserve` keeps root motion inside the skeleton.
`extract` emits a human-local motion delta and removes that trajectory from the bone animation.
Seeking, clip changes, policy changes, and rebuilds reset the explicit motion baseline.
No policy changes the host-owned world `Transform` automatically.
Native pose units, expressions, fitted UAL playback, and cache identities are implemented in S7.

## Runtime physics

Version `0.5.0` adds the optional `physics` object. Recipes from `0.3.x` and `0.4.x` need no conversion.
All fields in this object are optional. Reject unknown keys in each object.

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `physics.cloth.enabled` | Boolean | `false` | Move the garments that have free cloth: skirts, coats, cloaks and straps. |
| `physics.jelly.strength` | Number, 0 to 2 inclusive | `1.0` | Let the soft parts of the body follow its movement a little late. `1` is natural, and `0` is none. |

Version `0.7.0` removes `physics.hair`. Reject it as an unknown field, also when it is disabled or empty.
Moving hair is `hair.motion` (see "Scalp hair").
Version `1.0.0` replaces `physics.breasts`, the soft body of the chest, with `physics.jelly`. Reject the old field as an unknown field too.
If the cloth switch is on, require a `rig`.
The package of a garment says which cloth is free. A garment without free cloth follows the skin.
The soft parts are the belly, the chest, the seat, the thighs, the upper arms, the cheeks and the flesh under the chin.
How far each one goes comes from the body: farther with more `weight`, `age`, `sculpt/belly` and the fat modifiers of the limbs, less with more `muscle`.
A lean body shows nearly nothing at any strength. Below `body.age` `0.5` and without a rig of all its joints there are no soft parts, and the strength has no effect.
The host can override the requests. A missing capability leaves the applicable skinned mesh in use.
Physics does not change the rest geometry, package selection, or exported mesh.

## Validation and canonical encoding

Text loading checks syntax, duplicate keys, structure, and numeric/structural invariants.
Catalog validation checks package pins, model/control references, material references,
base/slot compatibility, rigs, pose units, and capability limits without I/O.
Errors include a stable `HUMAN_*` code, an escaped JSON pointer, and relevant asset context.
Reject non-default unavailable capabilities explicitly.
Even the minimal recipe cannot build geometry in S1; the generation boundary returns an unsupported-feature error.

Default limits are 1 MiB per JSON document, depth 32, 16,384 value nodes,
32 packages, 4,096 entries per control map, 128 attachments, 256 metadata properties,
and 16 KiB of compact metadata JSON. Callers can apply smaller read limits.
Inline input uses the same range and bounds checks as file input.
Expanded defaults must also fit the selected read limits.

Canonical output expands native defaults, sorts UTF-8 object keys, and keeps array order.
It omits an absent `hair`, `beard` or `makeup` object, so a recipe without one keeps its encoding.
Use compact `serde_json` finite-number encoding from the locked dependency set and normalize negative zero to `0`.
This is the project's own canonical encoding, not an RFC 8785 claim.
Geometry digests exclude `id`, `metadata`, surface factors, attachment materials, initial playback,
paint settings, and the `skin`, `makeup` and `physics` sections. Each face part contributes its `enabled` flag.
Enabled eyebrows and lashes also contribute their effective seed and their resolved inputs except `tint` and `gray`.
The digest excludes the other face seeds and inputs. The hair contributes its style, effective seed,
length, density, and effective curl, and excludes `tint`, `gray`, and `motion`.
Resolved build keys also fill catalog detail defaults, discard disabled attachments,
sort the selected package lock, and include package/model content digests, the content digests
of the programs of the enabled face parts, one content digest of all programs of the skin and the makeup when the model has the skin layout,
the identity of the hair generator when the recipe has hair, and generator version.
Active attachment order is significant. Material and playback identities use separate caches.
Do not promise identical floating-point geometry across architectures.

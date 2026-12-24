# Build outputs and conversion

`human_tool` writes two build outputs from a recipe and converts a recipe of an earlier release.
All three commands are headless. They need no window, GPU, Python, or Blender.

| Command | Result |
| --- | --- |
| `bake` | One native file with the complete build result. |
| `export-glb` | One GLB with a static mesh, or a skinned mesh with adapted clips. |
| `convert-recipe` | A recipe of an earlier release in the current schema. |

No command changes the human JSON schema. Output settings are command arguments.
An output file is always new. A command stops before it starts work if the output path exists.
A failed write leaves no partial file at the output path.
A notice of a package must be UTF-8 text.

## Shared build result

Both outputs use `human_core::export::ExportHuman`. The runtime bake also stores fitted geometry.

- The body mesh is first. The attachments follow in draw order. The face parts come last: eyes, lashes, eyebrows,
  teeth, tongue.
- A proxy body replaces the body mesh. Its skin weights come through its fitting references.
- The compact export keeps only vertices that a visible triangle uses. The runtime bake keeps
  the original vertex maps and hidden triangles for subsequent builds.
- With a rig, each vertex has its complete normalized influences.
- The identity has the canonical recipe, the build key, the model digest, the source lock,
  the rig signature, the animation adapter version, and the notice texts of the selected packages.

The source lock has the ID, revision, and content digest of each package that the recipe pins.

## Native baked file

```sh
cargo run --locked -p human_tool -- bake assets/humans/dressed-walk.human.json \
  --package-root assets/packs --output dressed-walk.human.baked
```

The file uses the `HUMANPK` container of the [package format](package-format.md).
`human_tool bake` writes runtime artifact version `2`. This version is separate from the release,
the recipe schema, the package format and a package revision. Runtime files retain the original
vertex order for detail levels and simulation.

| Section | Format | Content |
| --- | --- | --- |
| `META` | UTF-8 JSON | Artifact name and version, identity, mesh table, rig names and parents, bounds. |
| `POSI` | vec3 | Positions of all meshes, in mesh-table order. |
| `NORM` | vec3 | Normals. |
| `TEXC` | vec2 | Texture coordinates with the image origin at the top left. |
| `TRIS` | u32 | Triangle indices. Each index is relative to its own mesh. |
| `WOFF` | u32 | Start of the influences of each render vertex, then each logical body vertex, and one final end value. |
| `WIDX` | u32 | Joint index of each influence. |
| `WGHT` | f32 | Weight of each influence. |
| `IBND` | mat4 | Inverse bind matrix of each joint, column-major. |
| `JLOC` | f32 | Ten values for each joint: translation, rotation `xyzw`, scale. The rest transforms of all joints come first, then the initial pose transforms. |
| `GAME` | UTF-8 JSON | Variant key, material keys, clip dependency, vertex maps, hidden triangles, rig landmarks, source joint map and diagnostics. |
| `LOGI` | vec3 | Fitted logical body positions, including helpers. |
| `HASH` | 32 bytes | SHA-256 digest of all preceding bytes. |

`WOFF`, `WIDX`, `WGHT`, `IBND`, and `JLOC` are present only when the recipe has a rig.
A file does not contain textures. The mesh table names each material by its asset ID.
The brow mesh includes the base, hair clusters, and fine hairs. All three use the same atlas.
The loader checks the atlas dimensions and version, image key, brow UVs and triangle order.
If the mesh uses an earlier atlas, the registry rebuilds the actor from its pinned sources.
A face part has the material ID `human.face/materials/<part>`, and the painted skin has the material ID
`human.skin/materials/body`. No package holds these IDs. `human_assets::export::resolve_material` paints their images
from the `face` and `skin` sections of the canonical recipe in the identity. Painting the skin takes about a second
of CPU time and needs a painter (the feature `ips`, or `human_face::set_painter`); see [painted skin](skin.md).

`decode_baked` applies the package limits and checks each index, weight, parent, and transform.
The weights of a vertex must sum to 1 within `1e-4`. A joint must come after its parent.
`decode_baked` reads versions 1 and 4 as compact exports. `encode_baked` still writes version 1
for portable meshes. Version 1 has no runtime sections or logical body weights. Version 4 has the
refined surfaces with the triangles of their logical meshes for the lower detail levels, and the
guides behind the scalp hair: their roots, curves and influences, the bundle of a tail or a braid, the guide
of each strip, and the digests of the generator, the fitted hair and the fiber atlas. So a baked human moves
its hair and changes its detail level like a live one. The file holds no state of the solver. The loader checks
every count, index and influence, and the texture coordinates. It rejects a file of an earlier runtime version, and hair from
another generator; the registry then rebuilds the actor from its recipe.
Use `encode_prebuilt` for runtime builds. Use `prebuilt_dependencies` to inspect the material,
atlas and clip keys. A clip dependency gives the asset ID, package digest and animation adapter
version. The loader adapts the clip from the pinned package at load time.

Use the [game registry](integration.md#prebuilt-characters) to load a runtime bake.
The following command prints `Prebuilt` for a valid file. If the file is absent, damaged or stale
and the pinned inputs are available, it prints `Rebuilt` and the reason.

```sh
cargo run --locked -p bevy_human --features example-gltf --example load_export -- --prebuilt dressed-walk.human.baked \
  assets/humans/dressed-walk.human.json assets/packs
```

The static and rigged GLB paths use the compact export and require no runtime bake.

## GLB

```sh
cargo run --locked -p human_tool -- export-glb assets/humans/dressed-walk.human.json \
  --package-root assets/packs --output dressed-walk.glb
```

| Argument | Effect |
| --- | --- |
| none | A recipe with a rig gives a skinned mesh and the clip of the recipe, if it has one. A recipe without a rig gives a static mesh. |
| `--static` | Apply the initial pose to the vertices with the complete weights. Write no skin and no clip. |
| `--clip <asset-id>` | Include this clip in place of the recipe clip. Repeat the argument for more clips. |
| `--all-clips` | Include all 240 clip/variant cases. |
| `--root-motion <policy>` | Use `in_place`, `preserve`, or `extract` for all clips. |

### Contents

- Units are meters. Axes are right-handed with `+Y` up. The human faces `+Z`.
- Each mesh is one node `mesh.<name>` with one triangle primitive: `POSITION`, `NORMAL`, `TEXCOORD_0`, and `u32` indices.
  The scalp hair has `TANGENT` too.
- A surface without a visible triangle is not written. The command reports its name.
- The skin has all fitted joints in rig order. The first 65 are the UAL1 joints with their source names.
  The inverse bind matrices are those of the fitted rig.
- Joint nodes have the initial pose of the recipe as their transforms.
- Materials use the metallic-roughness model. The base color factor is linear.
  `alpha_cutoff` gives `MASK`, `alpha_blend` gives `BLEND`.
- Textures are embedded PNG files. A normal map that the package marks with `flip_normal_y`
  is written with an inverted green channel, because glTF has no flag for it.
- The images of the face parts are embedded with the names `face/eyes.png`, `face/lashes.png`, `face/eyebrows.png`,
  `face/teeth.png`, and `face/tongue.png`. The mesh of each part has the two sides of the face.
  The brows share the same atlas on both sides. The other face parts mirror the image on the left.
- The eyebrow and the lash materials use `BLEND` and show both sides. Their hairs are geometry, and their images have only
  colors.
- The painted skin is embedded as `skin/color.png` and `skin/normal.png`, 2048 by 2048 pixels each,
  and its material maps. The five PNG files for `portrait-maja` take about 5.5 MB.
  The size depends on the seed and the active [skin layers](skin.md#face-detail).
- The material maps of the face parts and of the skin are embedded with the names `face/<part>-<map>.png`
  and `skin/<map>.png`. `surface` has the ambient occlusion in red, the roughness in green, and the specular
  reflection in alpha. `coat` has the clear coat in red, its roughness in green, and the subsurface scattering
  in alpha. `thickness` has the thickness in green.
  The materials read them through the occlusion and metallic-roughness textures, and through
  `KHR_materials_specular`, `KHR_materials_clearcoat`, `KHR_materials_diffuse_transmission`, and `KHR_materials_volume`,
  which the file lists in `extensionsUsed`.
  The Bevy glTF loader does not read `KHR_materials_diffuse_transmission`.
- The scalp hair is one skinned surface at L0 with all its strips. Its material uses `MASK`, shows both sides, and
  has the images `hair/fibers.png`, `hair/normal.png` and `hair/surface.png`, 3072 by 512 pixels each. The color image
  holds the tint and the gray fibers of the recipe. A beard is a second surface with a color image of its own.
- `asset.extras.bevy_human` has the identity, the coordinate statement, the skinning profile,
  and the notice texts.

### Limits

- Skinning is always the `gpu4` profile: the four largest weights of each vertex, normalized again.
  This applies also when the recipe selects `cpu_full`. The command and `extras` report the largest
  and the total discarded weight. Use the baked file when you need the complete weights.
- Tangents are written for the scalp hair only. A viewer calculates them for the other normal maps.
- The [hair material](hair.md#material) of the game has no equivalent in glTF. A viewer shows a plain rough surface with the
  relief of the fibers in place of their two reflections, no shadow or light inside the hair, no variation between the strips,
  and hard edges without the widened single strands. It shows its own smaller levels of the images, or none.
- The file has no `KHR_materials_anisotropy`. A Bevy 0.20 app without the feature `pbr_anisotropy_texture`, which is not a default
  one, draws a material with it in white or black.
- The hair follows the rig. The solver of [moving hair](hair.md#motion) and the detail levels are not in the file.
- The body material has the recipe `surface` values. They are not stored as separate data.

### Clips

Clips are adapted to the fitted rig. They are not copies of the source clips, and `extras` states this.
Only the 65 canonical joints have channels. Interpolation is linear.
A translation or scale channel of a joint is written when a clip of the file moves it away from the
initial node value. It is then written in each clip of the file, so a change of clip leaves no old value.

A clip from the `in_place` variant keeps its source name. A clip from the `root_motion` variant gets
the suffix `_RM`, because both variants use the same 120 names.

The root-motion policy is applied to the root track one time, when the file is written:

| Policy | Root track |
| --- | --- |
| `in_place` | The horizontal position stays at the first key. Height and rotation stay in the track. |
| `preserve` | The track is the adapted source motion. |
| `extract` | The track is constant at the first key. |

The `extras` of each animation have the policy and the root displacement of one complete clip
(`cycle_translation`, `cycle_rotation`). A host that uses `extract` applies that displacement itself.
A host must not apply a root policy again to a clip from a GLB.

Without `--root-motion`, the recipe clip uses the recipe policy. Other clips use `in_place`,
or `preserve` when they come from the `root_motion` variant.

## Terms of exported files

The tool adds no terms to a baked file or a GLB. The terms of an exported file come from its inputs.

- A file that is built only from CC0 1.0 packages is CC0 1.0. You can share, change, and sell it without conditions.
- `human.core`, `human.wardrobe`, and `ual.core`, as the README imports them, declare CC0 1.0 in their notices.
- A package with other terms, for example an asset with an attribution condition, gives those terms to each file that is built with it.
- The images of the face parts and the painted skin are output of the tool. The tool adds no terms to them.
- Each exported file contains the source lock and the full notice texts of the selected packages. Keep them in the file.

The statement about a package comes from the notice files of its source. The tool records these files. It does not examine the rights of their authors.

## Reload check

`load_export` is a separate Bevy application. It loads a GLB with Bevy's glTF loader and plays
each clip with Bevy's animation player. It compares joint and skinned vertex positions with a
live build of the same recipe. With `--baked`, it also compares a decoded baked file.

```sh
cargo run --locked -p bevy_human --features example-gltf --example load_export -- dressed-walk.glb \
  assets/humans/dressed-walk.human.json assets/packs --baked dressed-walk.human.baked
```

The limit is `1e-4` m. The exit code is 1 when a comparison fails.
If the GLB was written with `--root-motion`, give the same argument to `load_export`.

## Upgrade to 1.0

Release `1.0.0` changes when a human is ready. In an app with a renderer a human
[appears at once](integration.md#a-human-appears-at-once) in a simple form and gets its details while the game runs:

| | Meaning | When |
| --- | --- | --- |
| `HumanBuildState::Ready`, `HumanReady` | Usable: the skeleton, the clip, the sockets and the clothes are there. | With the first form, once for a generation. |
| `HumanStage::Complete`, `HumanComplete` | Final: all images, the hair, the moving cloth. | Once for a generation. Together with `HumanReady` where there is no simple form. |

Code that ends a loading screen, takes a picture, compares meshes or changes an image or a material waited for `Ready` until now.
Let it wait for `HumanComplete`, or insert `HumanProgressive(false)` to get the old order. A server and a test without a renderer
have no simple form, so nothing changes for them.

Release `1.0.0` removes these parts:

- tinyNeDO: the feature `tinynedo` of `bevy_human` and `human_preview` with its shaders and weights, the
  plugins `HumanClothPlugin` and `HumanSoftBodyPlugin`, and the types `HumanCloth`, `HumanClothStatus`,
  `HumanSoftBody`, `HumanSoftBodyStatus`, `HumanSimulationSettings` and `HumanSimulationSupport`.
  The feature `cloth-motion` [moves the garments](integration.md#moving-garments) now. `HumanPlugin` installs
  it, `HumanClothMotion` on the root starts it, and `HumanClothMotionStatus` gives its state.
  The tunic of the old wardrobe has no free cloth, so it follows the skin.
- The options `--cloth-tinynedo` and `--jelly-tinynedo` of the preview. Set `physics.cloth.enabled` in the
  recipe.
- `physics.breasts` in a recipe. It fails at its field, also when it is disabled, and `convert-recipe` removes it.
  [`physics.jelly`](integration.md#soft-parts-of-the-body) takes its place: it moves all soft parts of the body, and it is on by default.
- The recipes `jelly-mannequin` and `jelly-tunic`.
- 20 face units of MakeHuman, which turned the lips about points deep in the skull. The package `human.core` has
  18 others, which move the [joints of the expressions](rig-and-skinning.md#joints-of-the-expressions). A recipe that
  names an old unit fails with `HUMAN_UNKNOWN_CONTROL` at its field. A game that writes an old name into the values of
  a `HumanFacialPose` gets no error, and the unit does nothing. So look for the old names and change them:

  | Old unit | In its place |
  | --- | --- |
  | `MouthLeftPullVertical`, `MouthRightPullVertical` | `LeftSmileCorner`, `RightSmileCorner` |
  | `MouthLeftPullSide`, `MouthRightPullSide` | `LeftLipStretch`, `RightLipStretch` |
  | `MouthLeftPlatysma`, `MouthRightPlatysma` | `LeftSmileCorner`, `RightSmileCorner` below 0 |
  | `MouthMove` | `MouthSide` |
  | `UpperLipUp` | `LeftUpperLipUp` and `RightUpperLipUp` |
  | `UpperLipStretched` | `LeftLipStretch` and `RightLipStretch` with `LeftUpperLipUp` and `RightUpperLipUp` |
  | `UpperLipDepth` | `LipsForward`, for both lips |
  | `lowerLipVertical` | `LowerLipDown` with the opposite sign |
  | `lowerLipDepth` | `LowerLipOut` |
  | `LipsKiss` | `LipsForward` with `LeftLipStretch` and `RightLipStretch` below 0 |
  | `JawDropStretched` | `JawDrop` with `LeftLipStretch` and `RightLipStretch` |
  | `ChinDown` | `JawDrop` at 0.3 of the value |
  | `ChinForward`, `ChinRotate` | `JawForward`, `JawSide` |
  | `CheeksPump` | `CheeksPuff` |
  | `CheeksSuck` | `CheeksPuff` with the opposite sign |
  | `NasolabialDeepener` | `NoseWrinkler` at a small value |

  `LipsPress`, `ChinUp`, `NostrilFlare`, `LeftSmileWide` and `RightSmileWide` had no old unit. The other 23 units keep
  their names. The values are not equal, so look at the face again: [the table of the units](poses-and-animation.md#face-units)
  tells what each one does.

## Upgrade to 0.7

Release `0.7` was never published by itself. Its changes are part of `1.0.0`, so a project on `0.6` follows this section and the one above.

The `0.7.x` line replaces the old scalp hair with the optional `hair` object of a recipe and the crate
`bevy_human_hair`, which has its own [styles](hair.md). The bake and GLB include one masked scalp surface with the
same rest geometry as the preview.

- The recipe has no `hair` attachment slot and no `physics.hair`. Both fail at their field,
  also when the attachment or the simulation is disabled. The new `hair` object has no field of the old
  hair; see the [semantic contract](../schemas/human.contract.md#scalp-hair).
- The packages have no `human.hair` package and no hair in the wardrobe. The package ID `human.hair` is
  reserved: a pin fails at its `id` with `HUMAN_INVALID_ID`. The wardrobe revision
  is `generated-hm08-v3`. It has the same five garments, the same proxy and the same textures as
  `generated-hm08-v2`, without the short hair and the afro.
- `bevy_human` has no `HumanHairPlugin`, `HumanHair`, `HumanHairStatus` or `HumanHairWind`,
  and `HumanSimulationSupport` has no `hair` field. The preview has no `--hair-tinynedo` or `--hair-wind`.
- `human_assets::export` has no `HairMaterial`. `AttachmentSlot` has only `Clothes`, and
  `human_core::lod::SurfaceKind` has no `Hair`.

Remove the hair attachment, `physics.hair` and the `human.hair` pin from a 0.6 recipe. Then convert it:

```sh
cargo run --locked -p human_tool -- convert-recipe old.human.json --from 0.6.0 --output new.human.json
```

The conversion moves the wardrobe pin to `generated-hm08-v3`. It does not remove hair for you:
a recipe that still has any of the hair fields, a `human.hair` pin or a hair asset of the wardrobe
stops the conversion with an error at that field, and the command writes no file.

## Upgrade to 0.6

Keep current 0.6 recipes as they are. The game components, detail levels and cache versions add
no recipe fields and change no recipe defaults. A root with only `HumanRequest` keeps native clip
playback and authored detail. Opt in to the [game layer](integration.md#game-characters-optional)
per actor. To use it at the authored detail, add `HumanLod::Fixed(HumanLodLevel::L0)`.

### Files and appearance

1. Keep the original file and its source release. For a 0.1 to 0.5 recipe, run
   [convert-recipe](#recipe-conversion-between-releases) once. For example, use
   `human_tool convert-recipe guard.human.json --from 0.5.0 --output guard-06.human.json`.
   Inspect the change report. The converter changes package references only in pin and asset
   fields. A label or game metadata can contain the old package name.
2. Install the matching [package archive](asset-packages.md#release-archive).
   For private packages, the reader accepts wire formats 1 and 2. Use
   [repack](asset-packages.md#rewrite-in-the-current-format) to write format 2 under a new
   revision. Update dependent locks and recipe pins together. A rewrite preserves the
   package content model. It cannot fit an old garment to a different body topology.
3. Review the appearance once at L0. The 0.6 wardrobe, skin layout and procedural brows differ
   from 0.5. Keep the original seeds and explicit inputs. The brow seed now affects geometry.
   Set `face.eyebrows.inputs.arch` and `thickness` to control the shape. Use `tint` for colour.
   Rebuild the meshes and textures together if a skin or brow UV layout changed.
   Keep the earlier generator and packages or a self-contained GLB for an exact earlier look.
4. GLB and portable baked exports use the authored L0 surfaces regardless of camera distance.
   The compact export drops unused vertices. It keeps both origin choices, metres, +Y up and
   +Z forward. Keep using `decode_baked` for version 1 or 2 and `encode_baked` for version 1.
   To load a character in the runtime registry, run [bake](#native-baked-file) again to get
   version 2. A version 1 file has no runtime dependency table.
5. For a game save, serialize [HumanSnapshot](integration.md#save-late-join-and-rollback)
   version 1. This file is separate from recipes and baked files. Restore with the same package
   digests. If you have an older game-specific save, load its actor and items, assign stable
   game IDs and capture a snapshot after the actor is ready.

A recipe has no version field. Check the [release boundary](../schemas/human.contract.md#release-boundary)
before you change a field, default or interpretation. Compare the schema and contract with the previous
tag using `human_tool check-schema-release`. For 0.x, a contract change needs a higher minor version.

### Rust hosts

| Code that needs an update | Change |
| --- | --- |
| A literal or pattern for `HumanActive` or `HumanInspection` | Read the installed components after `HumanReady`. Include `rig_change` on `HumanActive` and the recipe pins in `HumanInspection.packages`. Use `..` in patterns that do not need them. Rebind items by role after a rig change. |
| A literal for `HumanRootMotion` or `human_core::animation::PlaybackSample` | Use `HumanRootMotion::default()` for a new accumulator. The new `step` starts at identity. For a sample, supply `Some(step)` only for extraction. Keep applying `delta` or `root_motion` to a fixed origin, or apply each [step](integration.md#move-a-character-with-extract) once. |
| An exhaustive match on `HumanPlaybackSet` | Handle `Corrections`, `Ik`, `Sockets` and `Skinning`. Run pose edits before sockets and CPU skinning after transform propagation. |
| Code that edits a shared mesh or image | Keep host geometry separate. Use [edit_human_image](integration.md#change-one-appearance) for a private texture. Use `HumanMeshRequired` for a CPU surface that the game reads off camera. |
| Code that assumes 65 joints on any rig | Use the skeleton's `canonical_joints` count and `HumanJointRoles::get`. The UAL1 constants and helpers remain available in `human_core::rig`. |
| A custom painter | Use an Infinite Props 2.2.0 runtime: a 1.x runtime rejects the 0.6 programs. Replace `PaintJob.work_limit` with host limits. Read `mesh` and `size` on the job. Return `Painted.maps` with the program outputs. Use `MaterialMaps` on `FaceImage` and `SkinImage` and `PaintedMaps` on `ResolvedMaterial`. |
| Skin layout tools | Handle `Region::Lips` and `Region::Lids`. Iterate over `PLACEMENTS` and `island_boxes()` without fixed array lengths. Use `Placement::canvas_point` and `image_point` for coordinate conversion. Use `Layout::paint` and `Layout::reduced` for the mesh regions. |
| Package builders | Supply `GeometryMetadata.removed_source_vertices` with the removed inclusive ranges, or an empty vector. Supply `ImportedTargets.grid` with the source grid, or `None` for floating-point deltas. Use the checked packages in place of the old MakeHuman importers. |
| Example commands | Enable `example-window` for `view_human`, `starter` and `crowd`. Enable `example-gltf` for `load_export`. Keep the defaults off for [server](integration.md#run-outside-the-repository). |

### Derived caches

Discard unversioned derived caches when you upgrade. Keep the source recipes and packages.
Use `ResolvedHuman::product_keys()` for fitted products and `face::image_key` or `skin::image_key`
for procedural images. The recipe digest alone cannot identify a cached product.

- `human_core::build::GEOMETRY_CACHE_VERSION` versions the fitted body and the dependent rig,
  surfaces and variant. `human_core::lod::REDUCTION_VERSION` covers the reduction rules and UV tiles.
- `human_core::build::PAINT_CACHE_VERSION` versions the image keys and render maps. The keys
  also use the effective inputs and program or package digest. Changing only a colour can
  replace a crowd atlas while the mesh stays shared. A change to the fit can affect projected
  facial marks, so the atlas also checks the geometry key.
- Runtime bakes store the derived variant and material keys. An earlier version 2 bake with
  stale keys triggers a live rebuild if the pinned packages are present. Regenerate the file
  to avoid that work on later loads. A cache version change does not change the recipe schema,
  L0 export identity or file format number.

## Recipe conversion between releases

```sh
cargo run --locked -p human_tool -- convert-recipe old.human.json --from 0.1.1 --output new.human.json
```

A recipe has no version field, so the source release is a necessary argument. It is never detected.
The command writes a new file and does not change the input. It prints one line for each change.

The command converts a recipe of the releases `0.1.x` to `0.6.x`:

| Recipe | Result |
| --- | --- |
| Release 0.1: an attachment with the slot `eyes`, `eyebrows`, or `eyelashes` | Removed. The `face` section builds the part with its default values: seed `0` and no inputs. |
| Release 0.1 or 0.2: an attachment with the slot `teeth` or `tongue` | Removed. The `face` section builds the part. |
| Release 0.1 or 0.2: `surface.material` is `human.wardrobe/materials/skin-light` | Removed. The `skin` section paints the skin. |
| Release 0.1: the package pin `mh2.core` at `4f00e666-hm08-v1` | Package `human.core` at `hm08-v1` |
| Release 0.2 to 0.5: the package pin `mh2.core` at `4f00e666-hm08-v2` | Package `human.core` at `hm08-v1` |
| An asset ID of a moved `mh2.core` pin, for example `mh2.core/models/hm08` | The same ID in `human.core`: `human.core/models/hm08` |
| Release 0.1: the package pin `human.wardrobe` at `system-20240414-hm08-v1` | Revision `generated-hm08-v3` |
| Release 0.2: the package pin `human.wardrobe` at `system-20240414-hm08-v2` | Revision `generated-hm08-v3` |
| Release 0.3 to 0.5: the package pin `human.wardrobe` at `system-20240414-hm08-v3` | Revision `generated-hm08-v3` |
| Release 0.6: the package pin `human.wardrobe` at `generated-hm08-v2` | Revision `generated-hm08-v3` |
| Any release: the slot `hair`, `physics.hair`, a `human.hair` pin, or a `human.wardrobe/hair/` or `human.wardrobe/materials/hair-` asset, also disabled | Error at the field. No file. The old hair has no conversion. |
| Release 0.1: the package pin `ual.core` at `desktop-ual1-v1` | Revision `desktop-ual1-v3` |
| Release 0.2 to 0.5: the package pin `ual.core` at `desktop-ual1-v2` | Revision `desktop-ual1-v3` |

Other fields keep their values. A pin of a different package or of a different revision stays as it is.
The core package has its own name, `human.core`, since release 0.6. The command prints one line for each changed asset ID.
The material of a removed eye attachment has no equivalent. Set `face.eyes.inputs.iris` for an eye color,
and `skin.inputs.tone` for a skin tone.
The result is checked as a recipe of this release. If it is not valid, the command writes no file.

The new package revisions have no eye, eyebrow, eyelash, teeth, tongue, skin, or hair assets. They are in `assets/packs`.
For a different source release, the command stops and writes nothing.

## Verification

```sh
cargo test --locked -p human_assets --features export,source-import,ips --test export
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --features export,source-import,ips --test export -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_tool --test packages -- --ignored
```

The export tests read each GLB with the `gltf` crate, which is independent of the writer.
They check the skin, the weights, the embedded images, and the clip values.
The real-package tests check the baked round trip, the rest-pose identity of the stored weights,
all 240 clip names, and the rewrite of a package in the current format.

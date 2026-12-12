# Build outputs and conversion

`human_tool` writes two build outputs from a recipe and converts two kinds of input.
All four commands are headless. They need no window, GPU, Python, or Blender.

| Command | Result |
| --- | --- |
| `bake` | One native file with the complete build result. |
| `export-glb` | One GLB with a static mesh, or a skinned mesh with adapted clips. |
| `import-mhm` | A native recipe from a MakeHuman II model file, with a report. |
| `convert-recipe` | A recipe of an earlier release in the current schema. |

No command changes the human JSON schema. Output settings are command arguments.
An output file is always new. A command stops before it starts work if the output path exists.
A failed write leaves no partial file at the output path.
A notice of a package must be UTF-8 text.

## Shared build result

Both outputs use the same build result, `human_core::export::ExportHuman`:

- The body mesh is first. The attachments follow in draw order. The face parts come last: eyes, lashes, eyebrows,
  teeth, tongue.
- A proxy body replaces the body mesh. Its skin weights come through its fitting references.
- Each mesh has only the vertices that a visible triangle uses. Helper and masked vertices are removed.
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
Its artifact version is `1`. This version is separate from the release, the recipe schema,
the package format, and a package revision.

| Section | Format | Content |
| --- | --- | --- |
| `META` | UTF-8 JSON | Artifact name and version, identity, mesh table, rig names and parents, bounds. |
| `POSI` | vec3 | Positions of all meshes, in mesh-table order. |
| `NORM` | vec3 | Normals. |
| `TEXC` | vec2 | Texture coordinates with the image origin at the top left. |
| `TRIS` | u32 | Triangle indices. Each index is relative to its own mesh. |
| `WOFF` | u32 | Start of the influences of each vertex, and one final end value. |
| `WIDX` | u32 | Joint index of each influence. |
| `WGHT` | f32 | Weight of each influence. |
| `IBND` | mat4 | Inverse bind matrix of each joint, column-major. |
| `JLOC` | f32 | Ten values for each joint: translation, rotation `xyzw`, scale. The rest transforms of all joints come first, then the initial pose transforms. |

`WOFF`, `WIDX`, `WGHT`, `IBND`, and `JLOC` are present only when the recipe has a rig.
A file does not contain textures. The mesh table names each material by its asset ID.
A face part has the material ID `human.face/materials/<part>`, and the painted skin has the material ID
`human.skin/materials/body`. No package holds these IDs. `human_assets::export::resolve_material` paints their images
from the `face` and `skin` sections of the canonical recipe in the identity. Painting the skin takes about a second
of CPU time and needs a painter (the feature `ips`, or `human_face::set_painter`); see [painted skin](skin.md).

`decode_baked` applies the package limits and checks each index, weight, parent, and transform.
The weights of a vertex must sum to 1 within `1e-4`. A joint must come after its parent.
`encode_baked` decodes its own result before it returns it.
A baked file contains no animation clips. Clips are adapted at load time from the pinned package.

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
  The left side has mirrored texture coordinates.
- The painted skin is embedded as `skin/color.png` and `skin/normal.png`, 2048 by 2048 pixels each,
  and its material maps. A GLB with the painted skin is about 4 MB larger.
- The material maps of the face parts and of the skin are embedded with the names `face/<part>-<map>.png`
  and `skin/<map>.png`. `surface` has the ambient occlusion in red, the roughness in green, and the specular
  reflection in alpha. `coat` has the clear coat in red, its roughness in green, and the subsurface scattering
  in alpha. `thickness` has the thickness in green. `anisotropy` has the direction of the highlights.
  The materials read them through the occlusion and metallic-roughness textures, and through
  `KHR_materials_specular`, `KHR_materials_clearcoat`, `KHR_materials_diffuse_transmission`, `KHR_materials_volume`,
  and `KHR_materials_anisotropy`, which the file lists in `extensionsUsed`.
  The Bevy glTF loader does not read `KHR_materials_diffuse_transmission`.
- `asset.extras.bevy_human` has the identity, the coordinate statement, the skinning profile,
  and the notice texts.

### Limits

- Skinning is always the `gpu4` profile: the four largest weights of each vertex, normalized again.
  This applies also when the recipe selects `cpu_full`. The command and `extras` report the largest
  and the total discarded weight. Use the baked file when you need the complete weights.
- Tangents are not written. A viewer calculates them for normal maps.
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
- `mh2.core`, `human.wardrobe`, and `ual.core`, as the README imports them, declare CC0 1.0 in their notices.
- A package with other terms, for example an asset with an attribution condition, gives those terms to each file that is built with it.
- The images of the face parts and the painted skin are output of the tool. The tool adds no terms to them.
- Each exported file contains the source lock and the full notice texts of the selected packages. Keep them in the file.

The statement about a package comes from the notice files of its source. The tool records these files. It does not examine the rights of their authors.

## Reload check

`load_export` is a separate Bevy application. It loads a GLB with Bevy's glTF loader and plays
each clip with Bevy's animation player. It compares joint and skinned vertex positions with a
live build of the same recipe. With `--baked`, it also compares a decoded baked file.

```sh
cargo run --locked -p bevy_human --example load_export -- dressed-walk.glb \
  assets/humans/dressed-walk.human.json assets/packs --baked dressed-walk.human.baked
```

The limit is `1e-4` m. The exit code is 1 when a comparison fails.
If the GLB was written with `--root-motion`, give the same argument to `load_export`.

## MakeHuman II model file

```sh
cargo run --locked -p human_tool -- import-mhm model.mhm --package-root assets/packs \
  --package mh2.core@4f00e666-hm08-v2 --package human.wardrobe@system-20240414-hm08-v3 \
  --output model.human.json
```

The result uses native generation rules. It does not reproduce the MakeHuman appearance or geometry.
A model file does not name its base mesh. Select packages of the correct base.
Only MakeHuman II files (version 2) are accepted.

The conversion uses exact identities only. It does not match by display name.

| Model file line | Recipe field | Rule |
| --- | --- | --- |
| `name` | `id` | At most 128 characters. |
| `uuid`, `author`, `tags`, `version` | `metadata.mhm` | Copied as application data. |
| `modifier macrodetails/Gender` | `body.gender` | Range 0 to 1. |
| `modifier macrodetails/Age` | `body.age` | |
| `modifier macrodetails-universal/Muscle` | `body.muscle` | |
| `modifier macrodetails-universal/Weight` | `body.weight` | |
| `modifier macrodetails-height/Height` | `body.height` | |
| `modifier macrodetails-proportions/BodyProportions` | `body.proportions` | |
| `modifier breast/BreastSize` | `body.breast_size` | |
| `modifier breast/BreastFirmness` | `body.breast_firmness` | |
| `modifier macrodetails/African`, `Asian`, `Caucasian` | `body.phenotype` | An absent channel has the value one third. The three values must sum to 1. |
| other `modifier` | `modifiers` | The name must be a control ID of the model catalog. The range comes from the catalog. |
| `skinMaterial` | `surface.material` | The source path must be in an import manifest. Without such a path the line is reported as unsupported: the recipe paints the skin itself (the `skin` section). |
| `hair`, `clothes` | `attachments` | The UUID must be the source UUID of an attachment in a selected package. |
| `eyes`, `eyebrows`, `eyelashes`, `teeth`, `tongue` | none | Reported as unsupported. The `face` section of the recipe builds these parts with its default values. The source mesh and its `material` line are not used. |
| `proxy` | `geometry.proxy` | The UUID must be the source UUID of a proxy. |
| `material` | attachment `material` | The UUID selects the attachment. The source path must be in an import manifest. |
| `skeleton` | none | Reported as unsupported. Add `ual.core/rigs/ual1` to the recipe. |

An import manifest is the file that made a package. It is the only record of the source path of a material.
Without `--import-manifest`, the command uses the hm08 selection and the system wardrobe selection that the tool contains.
Give `--import-manifest <file>` for each package that a different selection made.
For a material that no manifest names, the line stays unresolved and the default material is used.
The manifests record a source path only for materials that are separate import entries.
The material that an attachment brings with it has no recorded source path. Its `material` line
stays unresolved, the attachment keeps its default material, and the result is not complete.

An asset name can contain spaces. The UUID is the last word of an equipment line.
In a slot other than `clothes`, a later line replaces an earlier line, and the report has a note.

The command writes the JSON report and then the recipe. The default report path is the output path
with `.report.json` added. The report has these lists:

| List | Content |
| --- | --- |
| `mapped` | Lines that the recipe contains. |
| `normalized` | Values that `--normalize` changed. |
| `unresolved` | Lines of a supported kind without an exact match: an unknown control, a user target, an unknown UUID, a material path that no manifest names, or a value outside its range. |
| `unsupported` | Lines without a native equivalent: `skeleton`, unknown keywords, the eye, eyebrow, eyelash, teeth, and tongue lines with their `material` lines, and a skin material that no manifest names. |

When `unresolved` is not empty, `complete` is `false` and the exit code is 1. The two files are still
written for inspection. A value outside its range is not changed silently. With `--normalize`, the
value is limited to its range and the change is reported.

## Recipe conversion between releases

```sh
cargo run --locked -p human_tool -- convert-recipe old.human.json --from 0.1.1 --output new.human.json
```

A recipe has no version field, so the source release is a necessary argument. It is never detected.
The command writes a new file and does not change the input. It prints one line for each change.

The command converts a recipe of the releases `0.1.x` and `0.2.x`:

| Recipe | Result |
| --- | --- |
| Release 0.1: an attachment with the slot `eyes`, `eyebrows`, or `eyelashes` | Removed. The `face` section builds the part with its default values: seed `0` and no inputs. |
| Release 0.1 or 0.2: an attachment with the slot `teeth` or `tongue` | Removed. The `face` section builds the part. |
| Release 0.1 or 0.2: `surface.material` is `human.wardrobe/materials/skin-light` | Removed. The `skin` section paints the skin. |
| Release 0.1: the package pin `mh2.core` at `4f00e666-hm08-v1` | Revision `4f00e666-hm08-v2` |
| Release 0.1: the package pin `human.wardrobe` at `system-20240414-hm08-v1` | Revision `system-20240414-hm08-v3` |
| Release 0.2: the package pin `human.wardrobe` at `system-20240414-hm08-v2` | Revision `system-20240414-hm08-v3` |
| Release 0.1: the package pin `ual.core` at `desktop-ual1-v1` | Revision `desktop-ual1-v2` |

Other fields keep their values. A pin of a different package or of a different revision stays as it is.
The material of a removed eye attachment has no equivalent. Set `face.eyes.inputs.iris` for an eye color,
and `skin.inputs.tone` for a skin tone.
The result is checked as a recipe of this release. If it is not valid, the command writes no file.

The new package revisions have no eye, eyebrow, eyelash, teeth, tongue, or skin assets. Make them with `scripts/setup-packs.sh`.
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
all 240 clip names, and the model file mapping.

# Native asset packages

S2 imports selected asset data offline. The runtime reads native packages.
It does not run MakeHuman, Python, NumPy, Qt, or Blender.

## Import

Use the confirmed MakeHuman II checkout and the supplied UAL directory:

```sh
cargo run --locked -p human_tool -- import --source ../makehuman2 --base hm08 --output assets/packs/human.core/hm08-v1
cargo run --locked -p human_tool -- import-ual --source 'path/to/Universal Animation Library[Pro]' --output assets/packs/ual.core/desktop-ual1-v3
```

The commands use the tracked [hm08 selection](../crates/human_assets/import/makehuman-hm08.json) and
[UAL selection](../crates/human_assets/import/ual1.json). Use `--manifest <file>` for an explicit alternative selection.
Source paths in the hm08 selection are relative to named roots. Relative root paths use `--source` as their parent.
An absolute root path must be set explicitly in the selection file.
The importer does not read MakeHuman preferences or discover user asset directories.

The hm08 selection pins critical input hashes and names the skin material.
It selects no fitted parts: the `face` section of a recipe builds the eyes, the eyelashes, the eyebrows, the teeth,
and the tongue, and the `skin` section paints the skin.
It also selects `body-poses.json`, `face-poses.json`, and the three native expression definitions.
Target roots use manifest order. A later root replaces a target with the same virtual ID,
merges modelling entries, and can replace the complete macro table.
The report records every override. Each root must supply license evidence.
The default selection uses only the confirmed repository data.

The UAL selection pins both GLB hashes, joint names, parent names, skin order, and all 120 clip names.
The importer accepts only embedded GLB buffers and LINEAR TRS tracks for this profile.
It never opens glTF URLs or reads the FBX variants.

Import writes to an owned temporary directory next to the destination.
The runtime decoder reopens and validates it before the directory is renamed.
An existing destination is an error. Choose a new immutable package revision for changed content.
The output must be outside all source roots. Source files are read only.
The repository holds the body, wardrobe, and hair packages of the example recipes in `assets/packs`.
See [asset licenses](../assets/LICENSE-ASSETS.md) for their terms and origin.

## Contents

The core package has its own name, `human.core`, since release 0.6. The releases before 0.6 used `mh2.core`
at `4f00e666-hm08-v2`. Use [`convert-recipe`](exports.md#recipe-conversion-between-releases) for an earlier recipe.

`human.core` contains the complete logical base, separate UV/corner identities,
source polygon groups, helper ranges, joint ranges, sparse targets, native control associations,
raw joint/plane data, and all original bone influences.
It also contains the native hm08 body/face pose set and three expression payloads.
The plain skin material is included: it is the default material of the model, for a body that cannot get the
[painted skin](skin.md). The package contains no eye, eyebrow, eyelash, teeth, or tongue assets;
see [face parts](face.md). The helper groups of the eyes, the eyelashes, the teeth, and the tongue stay in the base,
because the face parts use them as anchors. The tights, skirt, and hair helpers also stay: fitted clothes and hair use them.
The hm08 selection removes the `helper-genital` group (`remove_groups`), because no asset uses it.
The import removes its 200 vertices, its polygons and UV coordinates, and their target deltas and weights.
The source vertices after the group get IDs that are lower by 200.
The model metadata records the removed source range in `removed_source_vertices`.
An import of fitting assets uses it to change the source vertex IDs of `.mhclo` files to package IDs. The texture coordinates of the body give the layout of the painted skin.
Legacy shader fields produce diagnostics. They are not executed or treated as identical PBR shading.

Native generation rules are independent of MakeHuman results.
The package keeps target aliases, explicit null links, and omitted macro combinations.
An omitted macro combination contributes no target. UI formulas and source default values are excluded.
The model catalog declares native detail ranges and the supported public body controls.

The imported source weights are raw data. S2 does not normalize or reduce them to four influences.
It does not reproduce the source runtime skeleton.
S6 uses the anatomical data to fit UAL1 and apply the native skin-weight rules.

`ual.core` contains both source node hierarchies, rest TRS values, inverse binds,
65 canonical skin slots, and all 240 separately identified clip payloads.
Ordinary clips use `ual.core/animations/in_place/<name>`.
Motion clips use `ual.core/animations/root_motion/<name>`.
Source-static offsets and all scale tracks are retained for the fitted-rig adapter.
S7 adapts selected clips lazily and does not reinterpret MakeHuman geometry from the clips.

The manifest includes asset-to-payload mappings and exact dependency locks.
`catalog.json` contains public IDs and compatibility declarations.
`provenance.json` lists every selected input file, SHA-256 identity, and license evidence.
`import-report.json` records counts, imported features, unsupported source entries, and conversion diagnostics.
Notice files remain in the package.

## Validate and inspect

```sh
cargo run --locked -p human_tool -- validate-package assets/packs/human.core/hm08-v1/manifest.human.pack.json
cargo run --locked -p human_tool -- validate-package assets/packs/ual.core/desktop-ual1-v3/manifest.human.pack.json
cargo run --locked -p human_tool -- catalog --package assets/packs/human.core/hm08-v1/manifest.human.pack.json
cargo run --locked -p human_tool -- validate assets/humans/default.human.json --package-root assets/packs
cargo run --locked -p human_tool -- validate assets/humans/ual-walk.human.json --package-root assets/packs --contract-only
```

Normal validation rejects capabilities unavailable in the current build.
`--contract-only` validates authoring data and catalog references. It does not qualify runtime features or GPU hardware.
Pose units and expressions are resolved from `human.core/poses/hm08` and the compatible `ual.core/rigs/ual1`.
The complete `adult.human.json` example now resolves its pose unit references.
Fitted rigs use `ual.core/rigs/ual1`. See [rig and skinning](rig-and-skinning.md)
and [native poses and UAL playback](poses-and-animation.md).

Preview one generated human:

```sh
cargo run --locked -p human_preview -- --human assets/humans/default.human.json --package-root assets/packs
cargo run --locked -p human_preview -- --human assets/humans/default.human.json --package-root assets/packs --screenshot screenshots/s4-front.png
```

The window shows the body installed by `HumanPlugin`, with an orbit camera, a neutral light, and a ground plane.
Press `1` through `4` for front, side, rear, and top. `F` frames the body, `F5` reloads the recipe, and `Esc` exits.
`--watch` reloads after the JSON file changes. The preview does not draw the imported rest mesh by itself.
S6 supports materials, fitted attachments, layer masks, a body proxy, the fitted UAL1 rig,
and both skinning modes.
S7 adds native body/face pose units, expressions, adapted UAL clips, independent playback,
and root-motion controls in the preview.
See [fitting and materials](fitting-and-materials.md) for the selected external package and dressed examples,
and [native poses and UAL playback](poses-and-animation.md) for clip and control behavior.

## Limits and failure handling

Use a global `--limits <json>` argument to override `PackageLimits` fields.
The defaults cap individual payloads at 128 MiB, JSON at 16 MiB, package bytes at 512 MiB,
and the conservative decoded working-set budget at 1 GiB.
A Zstandard frame of a binary payload must decode to a container inside the payload limit.
The decoder checks the declared record counts, file bounds, arithmetic overflow,
directory overlap, cross-section indices, finite values, and required sections before use.
It also checks topology adjacency, all target references, hierarchy cycles,
fitting arrays, raw weights, animation time ranges, and every selected payload hash.
Paths must stay inside the package or explicit source root. Symlink escapes fail.
PNG dimensions, chunks, and checksums are checked before renderer loading.

The focused S2 tests use native records and analytic geometry.
The local package acceptance test needs existing packages and uses only the runtime feature set:

```sh
cargo test --locked -p human_assets --features source-import
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test imported_packages -- --ignored
```

See the [wire format](package-format.md) for all record layouts.

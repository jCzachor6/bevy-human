# Native asset packages

The runtime reads native packages. It does not run MakeHuman, Python, NumPy, Qt, or Blender.

## Packages of this repository

The repository holds the body, wardrobe, and animation packages of the example recipes in `assets/packs`.
See [asset licenses](../assets/LICENSE-ASSETS.md) for their terms and origin.
The importers of the MakeHuman formats made the body package and the wardrobe proxy once, offline, from the
MakeHuman II `hm08` data and the MakeHuman CC0 system assets. Release 0.6 removed these importers and the
conversion of MakeHuman model files (`.mhm`): the tools need no MakeHuman source files. Each package records its selection:
`provenance.json` lists every input file with its SHA-256 digest and license evidence,
and `import-report.json` records the counts and the conversion decisions.

An existing package directory is immutable. Changed content needs a new revision, and each pin moves to it.

## Release archive

The crates do not include the packages. Each GitHub release has `bevy-human-packs-<version>.zip` with
`LICENSE-ASSETS.md` and the folder `packs`, and its SHA-256 digest in `bevy-human-packs-<version>.zip.sha256`.
Use the ZIP of the version of the crate: a release can move the package revisions.
Extract it into the `assets` folder of a game: the packages are then in `assets/packs`.

```sh
scripts/zip-packs.sh 0.6.0 dist
```

The script writes the ZIP and the `.sha256` file into the output folder; an existing ZIP is an error.
The file list is sorted and the file times are fixed: the same packages and the same `zip` program give the same ZIP.
The workflow `release-packs` runs the script when a release is published, and adds both files to the release.
For an existing tag, start it by hand: `gh workflow run release-packs -f tag=v0.6.0`.

## Rewrite in the current format

`repack` writes a checked package again in the package format of this release, under a new revision.
It decodes each binary payload and encodes it again. The other payloads keep their bytes.
A later change of the package format uses this command, because it needs no source files.

```sh
cargo run --locked -p human_tool -- repack assets/packs/human.wardrobe/generated-hm08-v3/manifest.human.pack.json \
  --revision generated-hm08-v4 --output assets/packs/human.wardrobe/generated-hm08-v4
```

Give `--lock <ID@REVISION>` to move a dependency lock, for example after a rewrite of the core package.
The command refuses the revision of the package and an existing output folder.
The import report of the new package gets a line that names the earlier revision.
A rewrite of a package of this format gives the same payload bytes: only the revision and the report change.

## Import of the animation library

```sh
cargo run --locked -p human_tool -- import-ual --source 'path/to/Universal Animation Library[Pro]' --output assets/packs/ual.core/desktop-ual1-v3
```

The repository holds `ual.core`. The command makes it again from the files of the Pro edition,
for example for a new release of the library; use a new revision.
The command uses the tracked [UAL selection](../crates/human_assets/import/ual1.json).
Use `--manifest <file>` for an explicit alternative selection.
The UAL selection pins both GLB hashes, joint names, parent names, skin order, and all 120 clip names.
The importer accepts only embedded GLB buffers and LINEAR TRS tracks for this profile.
It never opens glTF URLs or reads the FBX variants.

## The motions of this project

```sh
cargo run --locked --release -p human_tool -- build-motion \
  --rig-package assets/packs/ual.core/desktop-ual1-v3/manifest.human.pack.json \
  --revision people-v1 --output assets/packs/human.motion/people-v1
```

`human.motion` holds loops of people who stand at ease, and a folk dance for a couple. They come from code, `human_tool/src/motion`:
`body.rs` turns a pose in the words of an animator (the weight on a leg, the turn of the hips, the place of a hand) into the
joints of the UAL skeleton, and `clips.rs` has the poses of each clip and what moves between them. Every wave has a whole
number of turns in the loop, so no loop has a seam. The package has no rig: it locks `ual.core` and moves its joints.
A recipe that plays a clip of it pins both packages.

`dance.rs` moves a dancer: a path on the floor, the beats on which the feet land, and keys for the arms. The feet, the weight and the
bounce follow from them, so a change of the steps needs no other change. `couple.rs` is the dance of the couple: 48 beats at 110 per minute,
in figures of eight beats. They balance with both hands, clap, turn in a right hand star, walk hand in hand to the front and back, she turns
under his arm, and they bow to each other. Both clips have the times in which [the hands hold each
other](poses-and-animation.md#two-humans-who-hold-hands).

A new or changed motion needs a new revision of the package, and each pin moves to it.

## How a package is written

A rewrite, an import, and a build write to an owned temporary directory next to the destination.
The runtime decoder reopens and validates it before the directory is renamed.
An existing destination is an error. The output must be outside all source roots. Source files are read only.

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
because the face parts use them as anchors. The tights, skirt, and hair helpers also stay: the fitting of clothes uses them as reference groups.
The import of hm08 removed the `helper-genital` group, because no asset uses it:
its 200 vertices, its polygons and UV coordinates, and their target deltas and weights.
The source vertices after the group have IDs that are lower by 200.
The model metadata records the removed source range in `removed_source_vertices`.
The import of the earlier wardrobe used it to change the source vertex IDs of its `.mhclo` files.
The texture coordinates of the body give the layout of the painted skin.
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
Ordinary clips use `ual.core/animations/in_place/<name>`, and those of `human.motion` use
`human.motion/animations/in_place/<name>`.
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

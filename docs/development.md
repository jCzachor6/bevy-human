# Development

How the workspace is built, run and tested, and the rules of its releases.

## Workspace

| Crate | Current function |
| --- | --- |
| `human_core` | Recipe schema, validation, body generation, affine fitting, layer masks, proxy geometry, the meshes of the face parts, fitted UAL1 rig, inverse binds, weight transfer, CPU/GPU skinning math, native pose layers, UAL clip adaptation, and root-motion playback. No Bevy or I/O runtime. |
| `human_face` | The images of the face parts and the painted skin of the body. It runs the compiled Infinite Props programs of `human_core` with a seed and the recipe inputs, and puts the images of the skin regions into one skin image. No Bevy or I/O runtime. |
| `human_assets` | Explicit binary codecs, checked package loading, catalog composition, landmark/pose/UAL rig resolution, animation clip loading, the baked human codec, material resolution for build outputs, a feature-gated GLB writer, and the feature-gated package writer, package rewrite, and UAL import. |
| `bevy_human_hair` | Scalp hair: the guide layout and fiber atlas of a style, the fitted scalp, the shared hair build, its detail levels, and the identity of the generator. Feature `ips` runs the [programs of the styles](hair.md). Feature `render` adds the Bevy plugin and the [hair material](hair.md#material), and `motion` the [GPU solver](hair.md#motion). No Bevy or I/O runtime without features. |
| `bevy_human` | `HumanPlugin` installs a complete generated human with shared immutable resources, private edits, joint entities, `SkinnedMesh` GPU4 surfaces, or CPU-full updating surfaces, plus independent per-instance clip and facial-layer playback. Failed reloads retain the last valid generation. |
| `human_tool` | UAL import, package rewrite, package validation, catalog output, recipe validation, headless body generation, native pose and all-240-clip reports, schemas, canonical JSON, baked and GLB output, and recipe conversion. |
| `human_preview` | One generated human, orbit camera, JSON reload, animation playback controls, screenshots with reports, and surface/mask/reference inspection. |

`human_tool` separates CLI parsing, application services, data interfaces, and local
adapters. See [tool architecture](tool-architecture.md) for reuse and extension.

`human_face` runs its programs on the crate [`infinite_props`](https://crates.io/crates/infinite_props) 2.2.0,
the Infinite Props runtime without an engine. The source of that crate is in the repository
[bevy-infinite-props](https://github.com/jCzachor6/bevy-infinite-props).

The workspace requires Rust 1.97.1 or later and Bevy 0.20 (0.20.1 or later).
The core uses glam 0.33, which is also the glam of Bevy 0.20.
`Cargo.lock` records the dependency set. Validation was run with Rust 1.100.1 on macOS.
## Recipe and release rules

See the generated [JSON Schema](../schemas/human.schema.json) and
the [semantic contract](../schemas/human.contract.md).
Use `HumanRecipe::from_json` for text input and `HumanRecipe::validate` for inline input.
Both return a `ValidatedRecipe`. Catalog validation is a separate step with explicit capabilities.

Human JSON has no schema version field. Every schema change requires a release with a greater major.
While the major is `0`, a greater minor is sufficient: release `0.3.0` can change the schema of release `0.2.0`.
The rule includes optional additions, defaults, ranges, and interpretation changes.
A patch release never changes the schema.
Before a release, compare both contract files with the previous release tag.
The first release establishes the baseline. `human_tool check-schema-release` enforces the rule.
The CI workflow applies it against the latest release tag (`v<version>`). Start that workflow by hand:
`gh workflow run ci`.

## Commands

Validate the minimal contract:

```sh
cargo run --locked -p human_tool -- validate assets/humans/default.human.json
```

Validate the complete target contract and native pose/animation examples:

```sh
cargo run --locked -p human_tool -- validate assets/humans/adult.human.json --contract-only
cargo run --locked -p human_tool -- validate assets/humans/ual-walk.human.json --contract-only
```

These commands check the recipe contract. Add `--package-root assets/packs` to resolve exact local package references.
Without `--contract-only`, features this build does not run return `HUMAN_UNSUPPORTED_FEATURE`.
Body macros, catalog details, materials, attachments, proxies, the fitted UAL1 rig,
native body/face poses, expressions, and UAL playback are supported.

Generate a rest body without a window:

```sh
cargo run --locked -p human_tool -- generate assets/humans/default.human.json --package-root assets/packs
```

The command copies logical positions onto render vertices, recomputes normals, and applies the recipe origin.
It does not open a window.

Generate and fit the canonical UAL1 rig with full CPU weights or explicit four-weight GPU skinning:

```sh
cargo run --locked -p human_tool -- generate assets/humans/rigged.human.json --package-root assets/packs
cargo run --locked -p human_tool -- generate assets/humans/rigged-gpu4.human.json --package-root assets/packs
cargo run --locked -p human_tool -- generate assets/humans/dressed-rigged.human.json --package-root assets/packs
```

The report includes canonical joint count, fitted joints, source-bone resolution, rest-pose bind error,
and GPU4 discarded weight. See [rig and skinning](rig-and-skinning.md).

Apply native body and face poses, layer an expression, or play an adapted clip:

```sh
cargo run --locked -p human_tool -- generate assets/humans/posed.human.json --package-root assets/packs
cargo run --locked -p human_tool -- generate assets/humans/ual-walk.human.json --package-root assets/packs
cargo run --locked -p human_tool -- generate assets/humans/dressed-walk.human.json --package-root assets/packs
cargo run --locked -p human_tool -- generate assets/humans/ual-walk-root-motion.human.json --package-root assets/packs
cargo run --locked -p human_tool -- generate assets/humans/ual-face-layer.human.json --package-root assets/packs
```

The pose report names the body/face layer sizes. The animation report gives the source name,
variant, duration, adapted sample count, static-translation policy, adapter version,
finite sample check, and root-motion policy.
Adapt and sample every supplied clip case with:

```sh
cargo run --locked -p human_tool -- animation-suite assets/humans/rigged.human.json --package-root assets/packs
```

See [native poses and UAL playback](poses-and-animation.md).

Install that same body through `HumanPlugin` without a window:

```sh
cargo run --locked -p bevy_human --example generate_body -- assets/humans/default.human.json --package-root assets/packs
```

The example creates no camera, light, ground, or UI. The S1 host probe remains available:

```sh
cargo run --locked -p bevy_human --no-default-features --features animation --example minimal_host
```

The S1 probe checks compound recipe loading, shared math types, mesh and skin assets,
buffered messages, an asynchronous task, and an animation graph.
Its triangle is diagnostic geometry. It does not represent a generated human.
The example exits after the checks. It needs no window, render device, Python, or source asset checkout.

With a package folder as argument, the probe also runs the game path for a player and an NPC on the real packages:

```sh
cargo run --locked -p bevy_human --no-default-features --features animation --example minimal_host -- assets/packs
```

Generate the schema and canonical JSON:

```sh
cargo run --locked -p human_tool -- schema --output schemas/human.schema.json
cargo run --locked -p human_tool -- canonical assets/humans/default.human.json
```

Preview one generated human. `F5` reloads the JSON file. `--watch` reloads after the file changes.
`--screenshot` writes the view and exits. The window supplies the camera, light, ground, and status text.

```sh
cargo run --locked -p human_preview -- --human assets/humans/default.human.json --package-root assets/packs
cargo run --locked -p human_preview -- --human assets/humans/ual-walk.human.json --package-root assets/packs --time 0.6 --paused
cargo run --locked -p human_preview -- --human assets/humans/ual-walk-root-motion.human.json --package-root assets/packs --root-motion extract
```

Animation keys: `Space` play/pause, `Left`/`Right` seek, `Home` reset, `O` cycles
`in_place`/`preserve`/`extract`, `[`/`]` change speed, and `K` shows the fitted skeleton.
`--animation`, `--time`, `--speed`, `--root-motion`, and `--paused` override the recipe for one preview run.
When extraction is selected, the preview applies the emitted root delta to its host entity once;
the rig root does not also receive it.

To move skirts, coats and cloaks, build with `cloth-motion` and set `physics.cloth.enabled` in the recipe.
The status text shows when the garments move, or why they follow the skin.
See [moving garments](integration.md#moving-garments).

### Rewrite and import packages

```sh
cargo run --locked -p human_tool -- repack assets/packs/human.core/hm08-v1/manifest.human.pack.json --revision hm08-v2 --output assets/packs/human.core/hm08-v2
cargo run --locked -p human_tool -- import-ual --source 'path/to/Universal Animation Library[Pro]' --output assets/packs/ual.core/desktop-ual1-v3
```

`repack` writes a package again in the current package format, under a new revision. A change of the format uses it.
See [asset package instructions](asset-packages.md) for the packages, validation, screenshots, and limits.
The [binary format](package-format.md) specifies all native section layouts.

Preview a dressed human:

```sh
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs
```

See [fitting and materials](fitting-and-materials.md) for the wardrobe, declared body examples,
material conversion, layer rules, proxy use, and inspection commands.

Write build outputs and convert a recipe of an earlier release:

```sh
cargo run --locked -p human_tool -- bake assets/humans/dressed-walk.human.json --package-root assets/packs --output dressed-walk.human.baked
cargo run --locked -p human_tool -- export-glb assets/humans/dressed-walk.human.json --package-root assets/packs --output dressed-walk.glb
cargo run --locked -p bevy_human --features example-gltf --example load_export -- dressed-walk.glb assets/humans/dressed-walk.human.json assets/packs --baked dressed-walk.human.baked
cargo run --locked -p human_tool -- convert-recipe old.human.json --from 0.1.1 --output new.human.json
```

The baked file keeps the complete weights and the fitted rig. The GLB uses four weights for each vertex.
The last command converts a recipe of the releases `0.1.x` to `0.5.x`: it removes the attachments of the parts that
the `face` section builds, and it sets the new package revisions. The core package `mh2.core` becomes `human.core`.
See [build outputs and conversion](exports.md) for the formats, clip selection, limits, and the mapping report.

Measure the headless build stages and check the schema release rule:

```sh
cargo run --release --locked -p human_tool -- measure assets/humans/dressed-rigged.human.json --package-root assets/packs
cargo run --locked -p human_tool -- check-schema-release
```

See [performance](performance.md) for the measured values, the machine, and what is not measured.

## Validate changes

```sh
cargo fmt --all --check
cargo test --locked -p human_core -p human_face -p human_assets --features human_assets/source-import
cargo test --locked -p bevy_human
cargo test --locked -p human_tool
cargo test --locked -p human_preview
cargo test --locked -p human_assets --features export,source-import,ips --test export
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --features export,source-import,ips --test export -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_tool --test packages -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test imported_packages -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test fitting --test rig --test animation -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p bevy_human --test instance --test dressed --test rig --test animation -- --ignored
cargo check --locked --workspace --all-targets --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

Tests cover our contract and focused native math invariants.
They do not compare MakeHuman output or require Python, NumPy, Qt, or Blender.

## Asset and animation scope

The initial mesh and target source is MakeHuman II `hm08`.
The Rust implementation defines its own behavior and does not translate the Python application.
The S2 importer converted approved data offline. The body, wardrobe, and animation packages are in `assets/packs`.

The eyes, the eyelashes, the eyebrows, the teeth, the tongue, and the painted skin are not MakeHuman assets.
The packages contain no such assets. The generator builds the face parts on the `hm08` body, and the programs in
`assets/ips` paint them and the skin. Each program draws the right side. The left side shows the mirror image,
or the result of a second run of the program for that side.

Generated humans must support both supplied UAL1 GLB variants from Universal Animation Library Pro.
The complete target contract contains the UAL rig, `cpu_full` and `gpu4` modes,
separate clip IDs, and root-motion policies. S6 fits the canonical 65-joint hierarchy,
supplementary face/deformation bones, rest transforms, inverse binds, and normalized weights.
S7 adds native body/face pose evaluation, masked expression layers, adaptation of all 240
clip/variant cases, independent per-instance playback, and all three root-motion policies.
S8 adds the native baked output, static and skinned GLB output with adapted clips,
recipe conversion, and a reload check in a separate Bevy application.


## Release history

Release `0.1.1` is the first release on crates.io. Release `0.1.0` is the schema baseline.
Release `0.2.0` changes the schema: it adds the `face` section and removes the attachment slots
`eyes`, `eyebrows`, and `eyelashes`. Release `0.3.0` changes the schema: it adds the `skin` section
and the face parts `teeth` and `tongue`, and removes the attachment slots `teeth` and `tongue`.
Release `0.4.0` adds tinyNeDO v3. It uses the same Human JSON schema and asset packages as `0.3.0`.
Release `0.5.0` changes the schema: it adds the optional [`physics` section](../schemas/human.contract.md#runtime-physics)
for Jelly on the hm08 chest, two-way contact with the tunic, and five simulated hairstyles.
It adds the `human.hair` package. Recipes from `0.3.x` and `0.4.x` need no conversion and keep their defaults.

Release `0.6.0` uses package format 2, the `human.core` package and new skin and brow layouts.
It keeps the JSON schema and changes the semantic contract: the brow seed also selects the brow mesh,
and the painted skin adds material maps and the inputs `lip_fullness`, `lip_gloss`, `lid_shade` and `under_eye`.
[Convert older recipes and rebuild derived assets](exports.md#upgrade-to-06) before you switch packages.

Release `1.0.0` includes the line `0.7.x`, which was never published by itself and replaces the scalp hair. Its first change removes the old hair:
the attachment slot `hair`, `physics.hair`, the `human.hair` package, the hair of the wardrobe,
and the hair solver. Recipes that select any of them fail with an error at the field.
The wardrobe revision is `generated-hm08-v3`: the same five garments and proxy, without hair.
[Convert 0.6 recipes](exports.md#upgrade-to-07) without hair to the new wardrobe revision.
Its second change adds the optional [`hair` object](../schemas/human.contract.md#scalp-hair) and the crate
`bevy_human_hair`. A recipe selects one of [seven styles](hair.md). The build keys include the shape of the hair and the
identity of its generator. In Bevy the hair has its own [material](hair.md#material), with reflections along the
fibers, gray fibers and a soft edge. It has [four detail levels](hair.md#detail-levels), and with the feature
`hair-motion` a [solver](integration.md#moving-hair) moves it on the GPU: it swings, lies on the shoulders and the
garments, and answers the wind.

Release `1.0.0` removes tinyNeDO and `physics.breasts`. The feature `cloth-motion` has a solver of this repository
that moves skirts, coats, cloaks and straps, and `physics.jelly` moves the [soft parts of the body](integration.md#soft-parts-of-the-body).
See [what replaces the old parts](exports.md#upgrade-to-10).

# Bevy Human

An original Rust human generator and Bevy plugin, inspired by MakeHuman II.
Human JSON is the authoring interface. The preview uses the same plugin.

Stages S1 through S7 provide the complete target recipe contract, native data types,
validation, canonical hashing, typed Bevy recipe loading, validated native asset packages,
headless body generation from body macros and catalog detail modifiers, plugin installation
of that generated body with fitted attachments, materials, layer masks, and a body proxy,
a fitted canonical 65-joint UAL1 rig with complete body and attachment skin weights,
native body and face poses, and independent UAL clip adaptation/playback with root motion.
The preview reloads one JSON recipe onto one human, supplies surface inspection modes,
and provides play/pause, seek, speed, and root-motion controls.
Offline import supports the selected MakeHuman II hm08 data and both supplied UAL1 GLBs.

## Workspace

| Crate | Current function |
| --- | --- |
| `human_core` | Recipe schema, validation, body generation, affine fitting, layer masks, proxy geometry, fitted UAL1 rig, inverse binds, weight transfer, CPU/GPU skinning math, native pose layers, UAL clip adaptation, and root-motion playback. No Bevy or I/O runtime. |
| `human_assets` | Explicit binary codecs, checked package loading, catalog composition, landmark/pose/UAL rig resolution, animation clip loading, and feature-gated offline source adapters. |
| `bevy_human` | `HumanPlugin` installs a complete generated human with instance-owned meshes and materials, joint entities, `SkinnedMesh` GPU4 surfaces, or CPU-full updating surfaces, plus independent per-instance clip and facial-layer playback. Failed reloads retain the last valid generation. |
| `human_tool` | Asset/UAL import, package validation, catalog output, recipe validation, headless body generation, native pose and all-240-clip reports, schemas, and canonical JSON. |
| `human_preview` | One generated human, orbit camera, JSON reload, animation playback controls, screenshots with reports, and surface/mask/reference inspection. |

`human_tool` separates CLI parsing, application services, data interfaces, and local
adapters. See [tool architecture](docs/tool-architecture.md) for reuse and extension.

The workspace requires Rust 1.97.1 or later and pins Bevy 0.20.1.
The core uses glam 0.33.2, which is also used by the Bevy adapter.
`Cargo.lock` records the dependency set. Validation was run with Rust 1.100.1 on macOS.
The first planned complete product release is `1.0.0`. The current `0.1.0` is an unpublished development version.

## Run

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
and GPU4 discarded weight. See [rig and skinning](docs/rig-and-skinning.md).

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

See [native poses and UAL playback](docs/poses-and-animation.md).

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

Import native packages:

```sh
cargo run --locked -p human_tool -- import --source ../makehuman2 --base hm08 --output assets/packs/mh2.core/4f00e666-hm08-v1
cargo run --locked -p human_tool -- import-ual --source '/Users/jakubczachor/Desktop/Universal Animation Library[Pro]' --output assets/packs/ual.core/desktop-ual1-v1
```

See [asset package instructions](docs/asset-packages.md) for selections, validation, screenshots, and limits.
The [binary format](docs/package-format.md) specifies all native section layouts.

Import the selected CC0 wardrobe and preview a dressed human:

```sh
cargo run --locked -p human_tool -- import-attachments --source assets/sources/system-cc0 --manifest import/wardrobe-hm08.json --base-package assets/packs/mh2.core/4f00e666-hm08-v1/manifest.human.pack.json --output assets/packs/human.wardrobe/system-20240414-hm08-v1
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs
```

See [fitting and materials](docs/fitting-and-materials.md) for the source download, declared body examples,
material conversion, layer rules, proxy use, and inspection commands.

## Validate changes

```sh
cargo fmt --all --check
cargo test --locked -p human_core -p human_assets --features human_assets/source-import
cargo test --locked -p bevy_human
cargo test --locked -p human_tool
cargo test --locked -p human_preview
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_tool --test packages -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test imported_packages -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test fitting --test rig --test animation -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p bevy_human --test instance --test dressed --test rig --test animation -- --ignored
cargo check --locked --workspace --all-targets --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

Tests cover our contract and focused native math invariants.
They do not compare MakeHuman output or require Python, NumPy, Qt, or Blender.

## Recipe and release rules

See the generated [JSON Schema](schemas/human.schema.json) and
the [semantic contract](schemas/human.contract.md).
Use `HumanRecipe::from_json` for text input and `HumanRecipe::validate` for inline input.
Both return a `ValidatedRecipe`. Catalog validation is a separate step with explicit capabilities.

Human JSON has no schema version field. Every schema change requires an increase
of the next release major, including optional additions, defaults, ranges, and interpretation changes.
This rule also applies after a `0.x` release.
Before a release, compare both contract files with the previous release tag.
The first release establishes the baseline. Automated release enforcement belongs to S9.

## Asset and animation scope

The initial mesh and target source is MakeHuman II `hm08`.
The Rust implementation defines its own behavior and does not translate the Python application.
The S2 importer converts approved data offline. Generated local packages stay outside source control.

Generated humans must support both supplied UAL1 GLB variants from Universal Animation Library Pro.
The complete target contract contains the UAL rig, `cpu_full` and `gpu4` modes,
separate clip IDs, and root-motion policies. S6 fits the canonical 65-joint hierarchy,
supplementary face/deformation bones, rest transforms, inverse binds, and normalized weights.
S7 adds native body/face pose evaluation, masked expression layers, adaptation of all 240
clip/variant cases, independent per-instance playback, and all three root-motion policies.

The detailed architecture plan remains local in the ignored `plan/` directory.

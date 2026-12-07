# Bevy Human

An original Rust human generator and Bevy plugin, inspired by MakeHuman II.
Human JSON is the authoring interface. The preview uses the same plugin.

Stages S1 through S4 provide the complete target recipe contract, native data types,
validation, canonical hashing, typed Bevy recipe loading, validated native asset packages,
headless body generation from body macros and catalog detail modifiers, and plugin
installation of that generated body. The preview reloads one JSON recipe onto one human.
Offline import supports the selected MakeHuman II hm08 data and both supplied UAL1 GLBs.

## Workspace

| Crate | Current function |
| --- | --- |
| `human_core` | Recipe schema, structural and catalog validation, native body generation, geometry, attachment, rig, and build contracts. No Bevy or I/O runtime. |
| `human_assets` | Explicit binary codecs, checked package loading, catalog composition, and feature-gated offline source adapters. |
| `bevy_human` | `HumanPlugin` installs a generated body from an inline or asset-backed recipe and reports explicit errors. |
| `human_tool` | Asset/UAL import, package validation, catalog output, recipe validation, headless body generation, schemas, and canonical JSON. |
| `human_preview` | One generated human, orbit camera, neutral light and ground, status text, JSON reload, and screenshot. |

The workspace requires Rust 1.97.1 or later and pins Bevy 0.20.1.
The core uses glam 0.33.2, which is also used by the Bevy adapter.
`Cargo.lock` records the dependency set. Validation was run with Rust 1.100.1 on macOS.
The first planned complete product release is `1.0.0`. The current `0.1.0` is an unpublished development version.

## Run

Validate the minimal contract:

```sh
cargo run --locked -p human_tool -- validate assets/humans/default.human.json
```

Validate the complete target contract, including fields for later stages:

```sh
cargo run --locked -p human_tool -- validate assets/humans/adult.human.json --contract-only
cargo run --locked -p human_tool -- validate assets/humans/ual-walk.human.json --contract-only
```

These commands check the recipe contract. Add `--package-root assets/packs` to resolve exact local package references.
Without `--contract-only`, features this build does not run return `HUMAN_UNSUPPORTED_FEATURE`.
Body macros and catalog detail modifiers are generated. Materials, attachments, proxies, rigs, poses, and animation are not.

Generate a rest body without a window:

```sh
cargo run --locked -p human_tool -- generate assets/humans/default.human.json --package-root assets/packs
```

The command copies logical positions onto render vertices, recomputes normals, and applies the recipe origin.
It does not open a window.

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
```

Import native packages:

```sh
cargo run --locked -p human_tool -- import --source ../makehuman2 --base hm08 --output assets/packs/mh2.core/4f00e666-hm08-v1
cargo run --locked -p human_tool -- import-ual --source '/Users/jakubczachor/Desktop/Universal Animation Library[Pro]' --output assets/packs/ual.core/desktop-ual1-v1
```

See [asset package instructions](docs/asset-packages.md) for selections, validation, screenshots, and limits.
The [binary format](docs/package-format.md) specifies all native section layouts.

## Validate changes

```sh
cargo fmt --all --check
cargo test --locked -p human_core -p human_assets --features human_assets/source-import
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test imported_packages -- --ignored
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
separate clip IDs, and root-motion policies. The fitted rig and playback start in S6 and S7.
S2 validates import of all 240 clip variants. Fitted human animation compatibility remains an S6/S7 gate.

The detailed architecture plan remains local in the ignored `plan/` directory.

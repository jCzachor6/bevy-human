# Tool architecture

`human_tool` has a library and a CLI executable. The library provides headless
application services. The executable selects local adapters and formats results.
It does not require Bevy, a window, or a render device.

## Responsibilities

| Module | Responsibility |
| --- | --- |
| `application` | Run validation, canonicalization, package operations, generation, the animation suite, build outputs, conversion, stage timing, and the schema release check. Return results without direct file or terminal access. |
| `requests` | Define operation inputs without `clap` attributes. |
| `reports` | Define structured results for other Rust callers and output adapters. |
| `ports` | Define the data interfaces used by application services. |
| `adapters` | Read local files, import selected source data, and write the existing text reports. |
| `cli` | Parse arguments, select an operation, and send its result to an output adapter. |
| `error` | Preserve typed I/O, JSON, asset, human, and tool errors. |

Generation math stays in `human_core`. Package checks and source conversion stay
in `human_assets`. The tool combines these functions. It does not duplicate them.

## Data interfaces

- `RecipeReader` supplies a validated recipe from the requested location.
- `PackageSource` supplies a checked package report, a catalog, or the catalog
  for the exact package revisions selected by a recipe.
- `HumanResolver` prepares the body, outfit, rig, pose library, expression, and
  selected clip. It returns `PreparedHuman` with the inputs for the core evaluator.
- `ClipSource` reads the clips for one animation variant through a fallible
  iterator. The suite does not retain the complete decoded animation library.
- `MaterialSource` supplies a material with its textures, and the notice texts of
  the selected packages. Build outputs use it. The prepared session implements it
  together with `ClipSource`.
- `PackageImporter` converts an explicit import request and returns its package
  identity and output location.
- `ModelFileConverter` converts a MakeHuman II model file against exact package
  revisions and returns the recipe with its report.

`LocalRecipeReader` reads bounded recipe text. `LocalPackages` implements package
lookup, human resolution, and source import with the selected `PackageLimits`.
Its prepared session owns the checked packages. `LocalClips` uses that session
and loads the source rig once for each variant.

Both `generate` and `animation_suite` use the same preparation function. They
then call the core evaluator. The suite adapts and checks each supplied clip.
Generation returns geometry, fitting, pose, and animation diagnostics as data.
The text adapter controls field names, line order, and numeric precision.

## Use the services

```rust
use human_tool::{
    adapters::{LocalPackages, LocalRecipeReader},
    application,
    requests::BuildRequest, ToolError,
};

fn main() -> Result<(), ToolError> {
    let request = BuildRequest {
        recipe: "assets/humans/dressed-walk.human.json".into(),
        package_root: "assets/packs".into(),
    };
    let report = application::generate(
        &request,
        &LocalRecipeReader,
        &LocalPackages::default(),
    )?;
    assert!(report.positions_finite);
    Ok(())
}
```

Other callers can implement the data interfaces without using local package
paths or a terminal. The interfaces return core data and tool results, not CLI
arguments or filesystem package handles.

`ToolError` retains the original `HumanError` and `AssetError` values. Rust callers
can inspect their codes and context. The CLI writes errors to stderr and exits
with code 1. Argument errors use the `clap` exit code 2.

`bake` and `export_glb` return an `Artifact`: the bytes and a report. `import_mhm`
returns the recipe text and its report. The services do not write these results.
The CLI checks that each output path is free before the operation starts. It writes
a complete new file and never replaces a file. `import-mhm` writes the recipe and
the report also when the conversion is incomplete, and then exits with code 1.
See [build outputs and conversion](exports.md) for the formats and rules.

Canonicalization returns a JSON document and does not write the recipe.
The CLI checks the output path before it reads the input. It rejects the input
path and existing symlink aliases. File output has one final newline. The output
adapter also accepts `std::io::Write` for terminal or memory output.

## Add an operation

1. Define its input and result types if existing types do not describe the operation.
2. Add the application service. Call existing core and asset functions.
3. Add a data interface only when the operation needs a replaceable dependency.
4. Implement the local adapter and text presentation where required.
5. Add CLI arguments and dispatch. Keep I/O and formatting out of the service.
6. Test the service with injected data and test the CLI behavior separately.

The command names, arguments, and successful text reports of earlier stages are
unchanged. The commands `bake`, `export-glb`, `import-mhm`, and `convert-recipe`
add no recipe fields.

## Verification

```sh
cargo test --locked -p human_tool
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_tool --test packages -- --ignored
```

Ordinary tests check operation boundaries with a small native mesh, CLI parsing,
typed failures, schema output, and canonical output protection. Package tests use
real local data to check all 240 UAL cases, one preparation session, lazy clip read
failures, resource limits, fitted attachments, CPU/GPU4 reports, the baked file,
GLB clip selection, and the model file mapping. They do not
compare MakeHuman application output or require its Python runtime.

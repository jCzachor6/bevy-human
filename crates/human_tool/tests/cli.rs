mod support;

use std::{
    path::Path,
    process::{Command, Output},
};
use support::TempDirectory;

const RECIPE: &str = include_str!("../../../assets/humans/default.human.json");

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_human_tool"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

#[test]
fn every_command_keeps_its_help_and_global_limits_option() {
    for command in [
        "import",
        "import-ual",
        "import-attachments",
        "validate-package",
        "catalog",
        "schema",
        "validate",
        "canonical",
        "generate",
        "animation-suite",
        "bake",
        "export-glb",
        "import-mhm",
        "convert-recipe",
        "measure",
        "check-schema-release",
    ] {
        let result = run(&[command, "--help"]);
        assert!(result.status.success(), "{command}: {:?}", result.stderr);
        assert!(result.stderr.is_empty());
        assert!(
            String::from_utf8(result.stdout)
                .unwrap()
                .contains("--limits")
        );
    }
}

#[test]
fn schema_output_matches_the_checked_in_contract_file() {
    let result = run(&["schema"]);
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        include_str!("../../../schemas/human.schema.json")
    );
}

#[test]
fn canonical_writes_the_selected_destination_and_preserves_input() {
    let directory = TempDirectory::new();
    let input = directory.0.join("source.json");
    let output = directory.0.join("result.json");
    std::fs::write(&input, RECIPE).unwrap();
    let result = run(&[
        "canonical",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
    assert_eq!(std::fs::read_to_string(&input).unwrap(), RECIPE);
    let document = std::fs::read(&output).unwrap();
    assert_eq!(document.last(), Some(&b'\n'));
    let result = run(&["canonical", input.to_str().unwrap()]);
    assert!(result.status.success());
    assert_eq!(result.stdout, document);
}

#[test]
fn canonical_rejects_the_input_as_output() {
    let directory = TempDirectory::new();
    let input = directory.0.join("source.json");
    std::fs::write(&input, RECIPE).unwrap();
    let result = run(&[
        "canonical",
        input.to_str().unwrap(),
        "--output",
        input.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert_eq!(
        String::from_utf8(result.stderr).unwrap(),
        "canonical output must use a different file from the input recipe\n"
    );
    assert_eq!(std::fs::read_to_string(input).unwrap(), RECIPE);
}

#[cfg(unix)]
#[test]
fn canonical_rejects_a_symlink_to_the_input() {
    let directory = TempDirectory::new();
    let input = directory.0.join("source.json");
    let output = directory.0.join("alias.json");
    std::fs::write(&input, RECIPE).unwrap();
    std::os::unix::fs::symlink(&input, &output).unwrap();
    let result = run(&[
        "canonical",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("different file")
    );
    assert_eq!(std::fs::read_to_string(input).unwrap(), RECIPE);
}

#[test]
fn recipe_failures_use_stderr_and_keep_the_domain_code() {
    let directory = TempDirectory::new();
    let input = directory.0.join("invalid.json");
    std::fs::write(&input, "{\"unknown\":true}").unwrap();
    let result = run(&["validate", input.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .starts_with("HUMAN_UNKNOWN_FIELD /unknown:")
    );
}

#[test]
fn invalid_limits_are_rejected_before_the_operation_runs() {
    let directory = TempDirectory::new();
    let limits = directory.0.join("limits.json");
    std::fs::write(&limits, "{\"unknown\":1}").unwrap();
    let result = run(&["schema", "--limits", limits.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("unknown field")
    );
}

#[test]
fn local_recipe_reads_keep_the_contract_byte_limit() {
    let directory = TempDirectory::new();
    let input = directory.0.join("oversized.json");
    std::fs::write(
        &input,
        " ".repeat(human_core::RecipeLimits::default().bytes + 1),
    )
    .unwrap();
    let result = run(&["validate", input.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .starts_with("HUMAN_RESOURCE_LIMIT")
    );
}

#[test]
fn missing_arguments_keep_the_cli_usage_exit_code() {
    let result = run(&["generate", "assets/humans/default.human.json"]);
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("--package-root")
    );
}

#[test]
fn output_io_errors_are_reported_without_stdout() {
    let directory = TempDirectory::new();
    let output = directory.0.join("absent/result.json");
    let result = run(&["schema", "--output", output.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(!result.stderr.is_empty());
    assert!(!output.exists());
}

#[test]
fn build_outputs_refuse_an_existing_file_before_any_work() {
    let directory = TempDirectory::new();
    let existing = directory.0.join("existing.bin");
    std::fs::write(&existing, "keep").unwrap();
    let path = existing.to_str().unwrap();
    // The package root does not exist. The output check must come first.
    for arguments in [
        vec![
            "bake",
            "assets/humans/default.human.json",
            "--package-root",
            "missing",
            "--output",
            path,
        ],
        vec![
            "export-glb",
            "assets/humans/default.human.json",
            "--package-root",
            "missing",
            "--output",
            path,
        ],
        vec![
            "import-mhm",
            "missing.mhm",
            "--package-root",
            "missing",
            "--package",
            "human.core@r",
            "--output",
            path,
        ],
        vec![
            "convert-recipe",
            "assets/humans/default.human.json",
            "--from",
            "1.0.0",
            "--output",
            path,
        ],
    ] {
        let result = run(&arguments);
        assert_eq!(result.status.code(), Some(1), "{arguments:?}");
        assert!(result.stdout.is_empty());
        assert!(
            String::from_utf8(result.stderr)
                .unwrap()
                .starts_with("output already exists: "),
            "{arguments:?}"
        );
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "keep");
    }
}

#[test]
fn export_and_conversion_arguments_are_checked() {
    let directory = TempDirectory::new();
    let output = directory.0.join("out.glb");
    let output = output.to_str().unwrap();
    let recipe = "assets/humans/default.human.json";
    // A static file has no clips, and one selection excludes the other.
    for extra in [
        vec!["--static", "--all-clips"],
        vec![
            "--static",
            "--clip",
            "ual.core/animations/in_place/Walk_Loop",
        ],
        vec![
            "--all-clips",
            "--clip",
            "ual.core/animations/in_place/Walk_Loop",
        ],
        vec!["--root-motion", "sideways"],
    ] {
        let mut arguments = vec![
            "export-glb",
            recipe,
            "--package-root",
            "missing",
            "--output",
            output,
        ];
        arguments.extend(extra);
        assert_eq!(run(&arguments).status.code(), Some(2), "{arguments:?}");
    }
    let result = run(&[
        "import-mhm",
        "missing.mhm",
        "--package-root",
        "missing",
        "--package",
        "human.core",
        "--output",
        output,
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(result.stderr).unwrap().trim(),
        "human.core is not a package selection; expected ID@REVISION"
    );
    assert_eq!(
        run(&[
            "import-mhm",
            "missing.mhm",
            "--package-root",
            "missing",
            "--output",
            output
        ])
        .status
        .code(),
        Some(2)
    );
    // Only the releases 0.1.x have a conversion. For a different release, the command
    // states that and writes nothing.
    let result = run(&[
        "convert-recipe",
        recipe,
        "--from",
        "1.0.0",
        "--output",
        output,
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .starts_with("no recipe conversion exists from release 1.0.0")
    );
    let result = run(&[
        "convert-recipe",
        recipe,
        "--from",
        "latest",
        "--output",
        output,
    ]);
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("expected MAJOR.MINOR.PATCH")
    );
    // The input is refused as the output before the existing-file check.
    let result = run(&[
        "convert-recipe",
        recipe,
        "--from",
        "1.0.0",
        "--output",
        recipe,
    ]);
    assert_eq!(result.status.code(), Some(1));
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(
        !message.starts_with("output already exists")
            && !message.starts_with("no recipe conversion"),
        "{message}"
    );
    let result = run(&[
        "import-mhm",
        "missing.mhm",
        "--package-root",
        "missing",
        "--package",
        "human.core@r",
        "--output",
        output,
        "--report",
        output,
    ]);
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .starts_with("the report path is the same")
    );
    assert!(!Path::new(output).exists());
}

#[test]
fn the_schema_release_check_compares_this_release_with_given_files() {
    let directory = TempDirectory::new();
    // No previous release: the checked-in contract is the baseline.
    let result = run(&["check-schema-release"]);
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("establishes the schema baseline")
    );

    let version = env!("CARGO_PKG_VERSION");
    let schema = "schemas/human.schema.json";
    let contract = "schemas/human.contract.md";
    let changed = directory.0.join("old.schema.json");
    std::fs::write(&changed, "{}").unwrap();
    let changed = changed.to_str().unwrap();
    // The same release is not later than itself.
    let result = run(&[
        "check-schema-release",
        "--previous-version",
        version,
        "--previous-schema",
        schema,
        "--previous-contract",
        contract,
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("is not later than")
    );
    // An unchanged schema passes for an earlier release.
    let result = run(&[
        "check-schema-release",
        "--previous-version",
        "0.0.1",
        "--previous-schema",
        schema,
        "--previous-contract",
        contract,
    ]);
    assert!(
        result.status.success(),
        "{:?}",
        String::from_utf8(result.stderr)
    );
    // A changed schema needs a greater minor after a 0.x release, and a greater major
    // after release 1.0.0. `--release` names the release to check.
    for (release, previous, required) in [
        ("0.1.2", "0.1.1", Some("0.2.0")),
        ("0.2.0", "0.1.1", None),
        ("1.3.0", "1.2.0", Some("2.0.0")),
        ("2.0.0", "1.2.0", None),
    ] {
        let result = run(&[
            "check-schema-release",
            "--release",
            release,
            "--previous-version",
            previous,
            "--previous-schema",
            changed,
            "--previous-contract",
            contract,
        ]);
        let message = String::from_utf8(result.stderr).unwrap();
        match required {
            Some(required) => {
                assert_eq!(result.status.code(), Some(1), "{release}");
                assert!(
                    message.contains(&format!("must be {required} or later")),
                    "{release}: {message}"
                );
            }
            None => assert!(result.status.success(), "{release}: {message}"),
        }
    }
    // The previous files are necessary with a previous version.
    assert_eq!(
        run(&["check-schema-release", "--previous-version", "0.0.1"])
            .status
            .code(),
        Some(2)
    );
}

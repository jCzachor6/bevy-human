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

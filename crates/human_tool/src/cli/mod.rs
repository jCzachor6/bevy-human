mod args;

use args::{Cli, Command};
use clap::Parser;
use human_tool::{
    ToolResult,
    adapters::{
        LocalPackages, LocalRecipeReader, ensure_distinct_output, read_limits, text, write_text,
    },
    application,
    requests::{BuildRequest, ImportRequest, ValidateRequest},
};

pub(super) fn run() -> ToolResult<()> {
    let cli = Cli::parse();
    let packages = LocalPackages::new(read_limits(cli.limits.as_deref())?);
    let recipes = LocalRecipeReader;
    let out = &mut std::io::stdout().lock();
    match cli.command {
        Command::Import {
            source,
            base,
            output,
            manifest,
        } => text::write_import(
            &application::import(
                &ImportRequest::MakeHuman {
                    source,
                    base,
                    output,
                    manifest,
                },
                &packages,
            )?,
            out,
        )?,
        Command::ImportUal {
            source,
            output,
            manifest,
        } => text::write_import(
            &application::import(
                &ImportRequest::Ual {
                    source,
                    output,
                    manifest,
                },
                &packages,
            )?,
            out,
        )?,
        Command::ImportAttachments {
            source,
            output,
            manifest,
            base_package,
        } => text::write_import(
            &application::import(
                &ImportRequest::Attachments {
                    source,
                    output,
                    manifest,
                    base_package,
                },
                &packages,
            )?,
            out,
        )?,
        Command::ValidatePackage { manifest } => {
            text::write_package(&application::validate_package(&manifest, &packages)?, out)?
        }
        Command::Catalog { package } => {
            text::write_json(&application::catalog(&package, &packages)?, out)?
        }
        Command::Schema { output } => write_text(
            &serde_json::to_string_pretty(&application::schema())?,
            output.as_deref(),
            out,
        )?,
        Command::Validate {
            recipe,
            contract_only,
            package_root,
        } => text::write_validation(
            &application::validate(
                &ValidateRequest {
                    recipe,
                    contract_only,
                    package_root,
                },
                &recipes,
                &packages,
            )?,
            out,
        )?,
        Command::Canonical { recipe, output } => {
            ensure_distinct_output(&recipe, output.as_deref())?;
            write_text(
                &application::canonical(&recipe, &recipes)?,
                output.as_deref(),
                out,
            )?;
        }
        Command::Generate {
            recipe,
            package_root,
        } => text::write_generation(
            &application::generate(
                &BuildRequest {
                    recipe,
                    package_root,
                },
                &recipes,
                &packages,
            )?,
            out,
        )?,
        Command::AnimationSuite {
            recipe,
            package_root,
        } => text::write_animation_suite(
            &application::animation_suite(
                &BuildRequest {
                    recipe,
                    package_root,
                },
                &recipes,
                &packages,
            )?,
            out,
        )?,
    }
    Ok(())
}

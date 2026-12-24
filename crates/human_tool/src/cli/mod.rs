mod args;

use args::{Cli, Command, RootPolicy};
use clap::Parser;
use human_tool::{
    ToolError, ToolResult,
    adapters::{
        LocalPackages, LocalRecipeReader, ensure_distinct_output, ensure_new_output, read_limits,
        text, write_artifact, write_text,
    },
    application,
    requests::{
        BuildRequest, ClipSelection, ConvertRequest, ExportReferenceRequest, ExportRequest,
        ImportRequest, ValidateRequest,
    },
};
use std::io::Write;

pub(super) fn run() -> ToolResult<()> {
    let cli = Cli::parse();
    let packages = LocalPackages::new(read_limits(cli.limits.as_deref())?);
    let recipes = LocalRecipeReader;
    let out = &mut std::io::stdout().lock();
    match cli.command {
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
            "Imported",
            out,
        )?,
        Command::Repack {
            package,
            revision,
            locks,
            output,
        } => text::write_import(
            &application::import(
                &ImportRequest::Repack {
                    package,
                    output,
                    revision,
                    locks: locks
                        .iter()
                        .map(|pin| package_pin(pin))
                        .collect::<ToolResult<_>>()?,
                },
                &packages,
            )?,
            "Rewrote",
            out,
        )?,
        Command::ValidatePackage { manifest } => {
            text::write_package(&application::validate_package(&manifest, &packages)?, out)?
        }
        Command::Catalog { package } => {
            text::write_json(&application::catalog(&package, &packages)?, out)?
        }
        Command::SkinGuide {
            package,
            output,
            scale,
        } => {
            ensure_new_output(&output)?;
            let images = application::skin_guide(&package, scale, &packages)?;
            std::fs::create_dir(&output)?;
            for image in images {
                let path = output.join(format!("{}.png", image.name));
                write_artifact(&image.png, &path)?;
                writeln!(
                    out,
                    "{}: {} x {} canvas pixels, {}",
                    image.name,
                    image.width / scale,
                    image.height / scale,
                    path.display()
                )?;
            }
        }
        Command::ExportReference { package, output } => {
            ensure_new_output(&output)?;
            let artifact =
                application::export_reference(&ExportReferenceRequest { package }, &packages)?;
            write_artifact(&artifact.bytes, &output)?;
            text::write_reference(&artifact.report, &output, out)?;
        }
        Command::FitClothes {
            package,
            base_package,
            source,
            revision,
            locks,
            output,
        } => text::write_import(
            &application::import(
                &ImportRequest::FitClothes {
                    package,
                    base_package,
                    source,
                    output,
                    revision,
                    locks: locks
                        .iter()
                        .map(|pin| package_pin(pin))
                        .collect::<ToolResult<_>>()?,
                },
                &packages,
            )?,
            "Fitted",
            out,
        )?,
        Command::BuildMotion {
            rig_package,
            revision,
            output,
        } => text::write_import(
            &application::import(
                &ImportRequest::BuildMotion {
                    rig_package,
                    output,
                    revision,
                },
                &packages,
            )?,
            "Wrote",
            out,
        )?,
        Command::BuildWardrobe {
            package,
            source_wardrobe,
            only,
            programs,
            revision,
            output,
        } => text::write_import(
            &application::import(
                &ImportRequest::BuildWardrobe {
                    package,
                    source_wardrobe,
                    only,
                    programs,
                    output,
                    revision,
                },
                &packages,
            )?,
            "Generated wardrobe",
            out,
        )?,
        Command::Schema { output } => write_text(
            &serde_json::to_string_pretty(&application::schema())?,
            output.as_deref(),
            out,
        )?,
        Command::CheckSchemaRelease {
            release,
            contract,
            previous_version,
            previous_schema,
            previous_contract,
        } => {
            let read = |path: &std::path::Path| -> ToolResult<String> {
                let bytes = human_assets::path::read_bounded(path, 16 << 20)?;
                String::from_utf8(bytes).map_err(|_| {
                    human_assets::AssetError::data(path.display(), "not UTF-8 text").into()
                })
            };
            let previous = match (previous_version, previous_schema, previous_contract) {
                (Some(version), Some(schema), Some(contract)) => {
                    Some(human_tool::requests::PreviousRelease {
                        version,
                        schema: read(&schema)?,
                        contract: read(&contract)?,
                    })
                }
                _ => None,
            };
            let report =
                application::check_schema_release(&human_tool::requests::SchemaReleaseRequest {
                    version: release.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned()),
                    schema: serde_json::to_string(&application::schema())?,
                    contract: read(&contract)?,
                    previous,
                })?;
            text::write_schema_release(&report, out)?;
        }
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
        } => {
            let report = application::generate(
                &BuildRequest {
                    recipe,
                    package_root,
                },
                &recipes,
                &packages,
            )?;
            let peak = human_tool::adapters::peak_memory();
            text::write_generation(&report, out)?;
            text::write_peak_memory(peak, out)?;
        }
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
        Command::Measure {
            recipe,
            package_root,
            runs,
            json,
        } => {
            if let Some(path) = &json {
                ensure_new_output(path)?;
            }
            let report = application::measure(
                &human_tool::requests::MeasureRequest {
                    build: BuildRequest {
                        recipe,
                        package_root,
                    },
                    runs: runs as usize,
                },
                &recipes,
                &packages,
            )?;
            let peak = human_tool::adapters::peak_memory();
            let host = human_tool::adapters::host();
            if let Some(path) = &json {
                let document = serde_json::json!({
                    "host": host,
                    "measurement": report,
                    "peak_memory_bytes": peak,
                });
                write_artifact(
                    format!("{}\n", serde_json::to_string_pretty(&document)?).as_bytes(),
                    path,
                )?;
            }
            text::write_measure(&report, &host, out)?;
            text::write_peak_memory(peak, out)?;
        }
        Command::Bake {
            recipe,
            package_root,
            output,
        } => {
            ensure_new_output(&output)?;
            let artifact = application::bake(
                &BuildRequest {
                    recipe,
                    package_root,
                },
                &recipes,
                &packages,
            )?;
            write_artifact(&artifact.bytes, &output)?;
            text::write_bake(&artifact.report, &output, out)?;
        }
        Command::ExportGlb {
            recipe,
            package_root,
            output,
            static_mesh,
            clip,
            all_clips,
            root_motion,
        } => {
            ensure_new_output(&output)?;
            let clips = if all_clips {
                ClipSelection::All
            } else if clip.is_empty() {
                ClipSelection::Recipe
            } else {
                ClipSelection::Listed(
                    clip.iter()
                        .map(human_core::AssetId::new)
                        .collect::<Result<_, _>>()?,
                )
            };
            let artifact = application::export_glb(
                &ExportRequest {
                    build: BuildRequest {
                        recipe,
                        package_root,
                    },
                    static_mesh,
                    clips,
                    root_motion: root_motion.map(|policy| match policy {
                        RootPolicy::InPlace => human_core::recipe::RootMotion::InPlace,
                        RootPolicy::Preserve => human_core::recipe::RootMotion::Preserve,
                        RootPolicy::Extract => human_core::recipe::RootMotion::Extract,
                    }),
                },
                &recipes,
                &packages,
            )?;
            write_artifact(&artifact.bytes, &output)?;
            text::write_glb(&artifact.report, &output, out)?;
        }
        Command::ConvertRecipe {
            recipe,
            from,
            output,
        } => {
            ensure_distinct_output(&recipe, Some(&output))?;
            ensure_new_output(&output)?;
            let report = application::convert_recipe(&ConvertRequest { recipe, from }, &recipes)?;
            write_artifact(format!("{}\n", report.recipe).as_bytes(), &output)?;
            text::write_conversion(&report, &output, out)?;
        }
    }
    Ok(())
}

/// A package and its revision, as `ID@REVISION`.
fn package_pin(pin: &str) -> ToolResult<(human_core::PackageId, String)> {
    let (id, revision) = pin
        .split_once('@')
        .filter(|(_, revision)| !revision.is_empty())
        .ok_or_else(|| ToolError::InvalidPackagePin(pin.to_owned()))?;
    Ok((
        id.parse()
            .map_err(|_| ToolError::InvalidPackagePin(pin.to_owned()))?,
        revision.to_owned(),
    ))
}

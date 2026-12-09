//! Conversion of external and older inputs into current native recipes.
use crate::{
    ToolError, ToolResult,
    ports::{ModelFileConverter, RecipeReader},
    reports::{ConvertReport, MhmOutput, SchemaReleaseReport},
    requests::{ConvertRequest, MhmRequest, SchemaReleaseRequest},
};

/// Release majors that have a published human JSON schema, with their converters.
/// No release exists yet. The first entry arrives with the first schema change after `0.1.0`.
const RELEASED_SCHEMA_MAJORS: [u64; 0] = [];

/// Convert a MakeHuman II model file. An incomplete result is returned with its report;
/// the caller decides how to signal it.
pub fn import_mhm(
    request: &MhmRequest,
    converter: &impl ModelFileConverter,
) -> ToolResult<MhmOutput> {
    let conversion = converter.convert(request)?;
    Ok(MhmOutput {
        recipe: serde_json::to_string_pretty(&conversion.document)?,
        report: conversion.report,
    })
}

/// Convert a recipe from an earlier release major. The source release is an explicit input,
/// because a recipe has no version marker.
pub fn convert_recipe(
    request: &ConvertRequest,
    _recipes: &impl RecipeReader,
) -> ToolResult<ConvertReport> {
    let (major, _, _) = release(&request.from)?;
    if !RELEASED_SCHEMA_MAJORS.contains(&major) {
        return Err(ToolError::NoSchemaBaseline(request.from.clone()));
    }
    // A converter for each released major is added here, together with its change list.
    Err(ToolError::NoSchemaBaseline(request.from.clone()))
}

fn release(text: &str) -> ToolResult<(u64, u64, u64)> {
    let parts: Vec<_> = text.split('.').map(str::parse::<u64>).collect();
    let [Ok(major), Ok(minor), Ok(patch)] = parts[..] else {
        return Err(ToolError::InvalidRelease(text.to_owned()));
    };
    Ok((major, minor, patch))
}

/// Apply the schema release rule: a change of the recipe schema or of its semantic contract
/// after a release needs a greater release major. The rule also applies to `0.x` releases.
pub fn check_schema_release(request: &SchemaReleaseRequest) -> ToolResult<SchemaReleaseReport> {
    let current = release(&request.version)?;
    let Some(previous) = &request.previous else {
        return Ok(SchemaReleaseReport {
            version: request.version.clone(),
            previous: None,
            schema_changed: false,
            contract_changed: false,
        });
    };
    let earlier = release(&previous.version)?;
    if current <= earlier {
        return Err(ToolError::ReleaseNotLater {
            version: request.version.clone(),
            previous: previous.version.clone(),
        });
    }
    // Formatting of the schema file is not a schema change.
    let schema_changed = serde_json::from_str::<serde_json::Value>(&previous.schema)?
        != serde_json::from_str::<serde_json::Value>(&request.schema)?;
    let lines = |text: &str| {
        text.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let contract_changed = lines(&previous.contract) != lines(&request.contract);
    if (schema_changed || contract_changed) && current.0 <= earlier.0 {
        return Err(ToolError::SchemaNeedsMajor {
            changed: match (schema_changed, contract_changed) {
                (true, true) => "schema and its semantic contract",
                (true, false) => "schema",
                _ => "semantic contract",
            },
            version: request.version.clone(),
            previous: previous.version.clone(),
            required: earlier.0 + 1,
        });
    }
    Ok(SchemaReleaseReport {
        version: request.version.clone(),
        previous: Some(previous.version.clone()),
        schema_changed,
        contract_changed,
    })
}

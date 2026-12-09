//! Conversion of external and older inputs into current native recipes.
use crate::{
    ToolError, ToolResult,
    ports::{ModelFileConverter, RecipeReader},
    reports::{ConvertReport, MhmOutput},
    requests::{ConvertRequest, MhmRequest},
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
    let parts: Vec<_> = request.from.split('.').map(str::parse::<u64>).collect();
    let [Ok(major), Ok(_), Ok(_)] = parts[..] else {
        return Err(ToolError::InvalidRelease(request.from.clone()));
    };
    if !RELEASED_SCHEMA_MAJORS.contains(&major) {
        return Err(ToolError::NoSchemaBaseline(request.from.clone()));
    }
    // A converter for each released major is added here, together with its change list.
    Err(ToolError::NoSchemaBaseline(request.from.clone()))
}

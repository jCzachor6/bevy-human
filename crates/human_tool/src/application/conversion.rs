//! Conversion of external and older inputs into current native recipes.
use crate::{
    ToolError, ToolResult,
    ports::{ModelFileConverter, RecipeReader},
    reports::{ConvertReport, MhmOutput, SchemaReleaseReport},
    requests::{ConvertRequest, MhmRequest, SchemaReleaseRequest},
};

/// The schema line of the earlier releases that have a converter here: the releases
/// `0.1.x`. Release `0.1.0` is the first schema baseline.
const CONVERTED_LINE: (u64, u64) = (0, 1);

/// Slots of release 0.1 that the `face` section replaces.
const FACE_SLOTS: [&str; 3] = ["eyes", "eyebrows", "eyelashes"];

/// The package revisions that the importers of release 0.1 made, and the revisions
/// that replace them. The new revisions hold no eye, eyebrow or eyelash assets.
const REPLACED_REVISIONS: [(&str, &str, &str); 3] = [
    ("mh2.core", "4f00e666-hm08-v1", "4f00e666-hm08-v2"),
    (
        "human.wardrobe",
        "system-20240414-hm08-v1",
        "system-20240414-hm08-v2",
    ),
    ("ual.core", "desktop-ual1-v1", "desktop-ual1-v2"),
];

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

/// Convert a recipe from an earlier release. The source release is an explicit input,
/// because a recipe has no version marker.
pub fn convert_recipe(
    request: &ConvertRequest,
    recipes: &impl RecipeReader,
) -> ToolResult<ConvertReport> {
    if schema_line(release(&request.from)?) != CONVERTED_LINE {
        return Err(ToolError::NoConversion(request.from.clone()));
    }
    let (recipe, changes) = from_0_1(&recipes.read_text(&request.recipe)?)?;
    Ok(ConvertReport {
        from: request.from.clone(),
        recipe,
        changes,
    })
}

/// Release 0.1 to the current schema: the `face` section builds the eyes, eyelashes and
/// eyebrows, so their attachments go. All other fields keep their value and meaning.
fn from_0_1(text: &str) -> ToolResult<(String, Vec<String>)> {
    let mut document: serde_json::Value = serde_json::from_str(text)?;
    let mut changes = Vec::new();
    if let Some(attachments) = document
        .get_mut("attachments")
        .and_then(serde_json::Value::as_array_mut)
    {
        let mut index = 0;
        attachments.retain(|attachment| {
            let position = index;
            index += 1;
            let slot = attachment.get("slot").and_then(serde_json::Value::as_str);
            match slot.filter(|slot| FACE_SLOTS.contains(slot)) {
                Some(slot) => {
                    let part = if slot == "eyelashes" { "lashes" } else { slot };
                    changes.push(format!(
                        "/attachments/{position}: removed; `face.{part}` builds this part"
                    ));
                    false
                }
                None => true,
            }
        });
    }
    if let Some(packages) = document
        .get_mut("packages")
        .and_then(serde_json::Value::as_array_mut)
    {
        for (index, package) in packages.iter_mut().enumerate() {
            let id = package.get("id").and_then(serde_json::Value::as_str);
            let revision = package.get("revision").and_then(serde_json::Value::as_str);
            if let Some((_, _, new)) = REPLACED_REVISIONS
                .iter()
                .find(|(known, old, _)| Some(*known) == id && Some(*old) == revision)
            {
                changes.push(format!(
                    "/packages/{index}/revision: {} -> {new}",
                    revision.unwrap_or_default()
                ));
                package["revision"] = serde_json::Value::from(*new);
            }
        }
    }
    let recipe = serde_json::to_string_pretty(&document)?;
    // The result must be a valid recipe of this release.
    human_core::HumanRecipe::from_json(&recipe)?;
    Ok((recipe, changes))
}

fn release(text: &str) -> ToolResult<(u64, u64, u64)> {
    let parts: Vec<_> = text.split('.').map(str::parse::<u64>).collect();
    let [Ok(major), Ok(minor), Ok(patch)] = parts[..] else {
        return Err(ToolError::InvalidRelease(text.to_owned()));
    };
    Ok((major, minor, patch))
}

/// The schema line of a release: the part of its version that a schema change must
/// increase. It is the major, and for a `0.x` release also the minor.
fn schema_line((major, minor, _): (u64, u64, u64)) -> (u64, u64) {
    (major, if major == 0 { minor } else { 0 })
}

/// The first release of the schema line that follows this release.
fn next_schema_line((major, minor, _): (u64, u64, u64)) -> String {
    if major == 0 {
        format!("0.{}.0", minor + 1)
    } else {
        format!("{}.0.0", major + 1)
    }
}

/// Apply the schema release rule: a change of the recipe schema or of its semantic contract
/// after a release needs a greater release major. While the major is `0`, a greater minor
/// is sufficient. A patch release never changes the schema.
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
    if (schema_changed || contract_changed) && schema_line(current) <= schema_line(earlier) {
        return Err(ToolError::SchemaNeedsRelease {
            changed: match (schema_changed, contract_changed) {
                (true, true) => "schema and its semantic contract",
                (true, false) => "schema",
                _ => "semantic contract",
            },
            version: request.version.clone(),
            previous: previous.version.clone(),
            required: next_schema_line(earlier),
        });
    }
    Ok(SchemaReleaseReport {
        version: request.version.clone(),
        previous: Some(previous.version.clone()),
        schema_changed,
        contract_changed,
    })
}

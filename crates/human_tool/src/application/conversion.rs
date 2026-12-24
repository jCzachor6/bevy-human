//! Conversion of recipes of earlier releases into current native recipes.
use crate::{
    ToolError, ToolResult,
    ports::RecipeReader,
    reports::{ConvertReport, SchemaReleaseReport},
    requests::{ConvertRequest, SchemaReleaseRequest},
};

/// One earlier schema line that has a converter here: the releases `0.1.x` to `0.6.x`.
/// Release `0.1.0` is the first schema baseline. A line has the slots that the `face`
/// section replaces since then, each with the name of its face part, and the package pins
/// that its releases made, each with the pin that replaces it. The new revisions hold no
/// asset of a replaced part.
struct Line {
    slots: &'static [(&'static str, &'static str)],
    pins: &'static [Pin],
}

/// An earlier package ID and revision, and the ID and revision that replace them.
type Pin = (&'static str, &'static str, &'static str, &'static str);

/// The core package has its own name since release 0.6. Its asset IDs change with it.
const CORE: (&str, &str) = ("human.core", "hm08-v1");
const WARDROBE: &str = human_core::profile::hm08::WARDROBE_REVISION;
const UAL: &str = "desktop-ual1-v3";

const FROM_0_1: Line = Line {
    slots: &[
        ("eyes", "eyes"),
        ("eyebrows", "eyebrows"),
        ("eyelashes", "lashes"),
        ("teeth", "teeth"),
        ("tongue", "tongue"),
    ],
    pins: &[
        ("mh2.core", "4f00e666-hm08-v1", CORE.0, CORE.1),
        (
            "human.wardrobe",
            "system-20240414-hm08-v1",
            "human.wardrobe",
            WARDROBE,
        ),
        ("ual.core", "desktop-ual1-v1", "ual.core", UAL),
    ],
};

const FROM_0_2: Line = Line {
    slots: &[("teeth", "teeth"), ("tongue", "tongue")],
    pins: &[
        ("mh2.core", "4f00e666-hm08-v2", CORE.0, CORE.1),
        (
            "human.wardrobe",
            "system-20240414-hm08-v2",
            "human.wardrobe",
            WARDROBE,
        ),
        ("ual.core", "desktop-ual1-v2", "ual.core", UAL),
    ],
};

/// The releases 0.3 to 0.6 have the clothing slot of this release. Only their pins change.
/// Their scalp hair has no conversion: see [`reject_hair`].
const FROM_0_3: Line = Line {
    slots: &[],
    pins: &[
        ("mh2.core", "4f00e666-hm08-v2", CORE.0, CORE.1),
        (
            "human.wardrobe",
            "system-20240414-hm08-v3",
            "human.wardrobe",
            WARDROBE,
        ),
        (
            "human.wardrobe",
            "generated-hm08-v2",
            "human.wardrobe",
            WARDROBE,
        ),
        ("ual.core", "desktop-ual1-v2", "ual.core", UAL),
    ],
};

/// The package of the scalp hair of the releases `0.3.x` to `0.6.x`.
const HAIR_PACKAGE: &str = "human.hair";
/// Asset ID prefixes of that hair and of the hair in the earlier wardrobe packages.
const HAIR_ASSETS: [&str; 3] = [
    "human.hair/",
    "human.wardrobe/hair/",
    "human.wardrobe/materials/hair-",
];

/// The skin image of the earlier wardrobe packages. The `skin` section replaces it.
const SKIN_IMAGE: &str = "human.wardrobe/materials/skin-light";

/// Convert a recipe from an earlier release. The source release is an explicit input,
/// because a recipe has no version marker.
pub fn convert_recipe(
    request: &ConvertRequest,
    recipes: &impl RecipeReader,
) -> ToolResult<ConvertReport> {
    let line = match schema_line(release(&request.from)?) {
        (0, 1) => &FROM_0_1,
        (0, 2) => &FROM_0_2,
        (0, 3..=6) => &FROM_0_3,
        _ => return Err(ToolError::NoConversion(request.from.clone())),
    };
    let (recipe, changes) = convert(&recipes.read_text(&request.recipe)?, line)?;
    Ok(ConvertReport {
        from: request.from.clone(),
        recipe,
        changes,
    })
}

/// An earlier schema line to the current schema: the `face` section builds the eyes,
/// eyelashes, eyebrows, teeth and tongue, so their attachments go; the `skin` section
/// paints the skin, so the skin image of the wardrobe goes. All other fields keep their
/// value and meaning.
fn convert(text: &str, line: &Line) -> ToolResult<(String, Vec<String>)> {
    let mut document: serde_json::Value = serde_json::from_str(text)?;
    reject_hair(&document)?;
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
            match line.slots.iter().find(|(old, _)| Some(*old) == slot) {
                Some((_, part)) => {
                    changes.push(format!(
                        "/attachments/{position}: removed; `face.{part}` builds this part"
                    ));
                    false
                }
                None => true,
            }
        });
    }
    if let Some(surface) = document
        .get_mut("surface")
        .and_then(serde_json::Value::as_object_mut)
        && surface.get("material").and_then(serde_json::Value::as_str) == Some(SKIN_IMAGE)
    {
        surface.remove("material");
        changes.push("/surface/material: removed; the `skin` section paints the skin".into());
        // A section that has no other value goes too: its defaults are the same.
        if surface.is_empty()
            && let Some(object) = document.as_object_mut()
        {
            object.remove("surface");
        }
    }
    if let Some(physics) = document
        .get_mut("physics")
        .and_then(serde_json::Value::as_object_mut)
        && physics.remove("breasts").is_some()
    {
        changes.push("/physics/breasts: removed; `physics.jelly` moves the soft parts".into());
    }
    let mut renamed = Vec::new();
    if let Some(packages) = document
        .get_mut("packages")
        .and_then(serde_json::Value::as_array_mut)
    {
        for (index, package) in packages.iter_mut().enumerate() {
            let id = package.get("id").and_then(serde_json::Value::as_str);
            let revision = package.get("revision").and_then(serde_json::Value::as_str);
            if let Some(&(old_id, old, new_id, new)) = line
                .pins
                .iter()
                .find(|(known, old, _, _)| Some(*known) == id && Some(*old) == revision)
            {
                if old_id != new_id {
                    changes.push(format!("/packages/{index}/id: {old_id} -> {new_id}"));
                    package["id"] = serde_json::Value::from(new_id);
                    renamed.push((format!("{old_id}/"), format!("{new_id}/")));
                }
                changes.push(format!("/packages/{index}/revision: {old} -> {new}"));
                package["revision"] = serde_json::Value::from(new);
            }
        }
    }
    for (old, new) in &renamed {
        rename_assets(&mut document, old, new, &mut changes);
    }
    let recipe = serde_json::to_string_pretty(&document)?;
    // The result must be a valid recipe of this release.
    human_core::HumanRecipe::from_json(&recipe)?;
    Ok((recipe, changes))
}

/// Release 0.7 removed the scalp hair: the `hair` slot, `physics.hair`, the `human.hair`
/// package and the hair of the wardrobe. No conversion keeps or drops a hair selection,
/// so any of them, also a disabled one, stops the conversion at its field.
fn reject_hair(document: &serde_json::Value) -> ToolResult<()> {
    use human_core::{ErrorCode, HumanError};
    let removed = |code, pointer: String, what: &str| {
        Err(HumanError::new(
            code,
            pointer,
            format!("{what} was removed in release 0.7.0 and has no conversion"),
        )
        .into())
    };
    let hair_asset = |value: Option<&serde_json::Value>| {
        value
            .and_then(serde_json::Value::as_str)
            .is_some_and(|id| HAIR_ASSETS.iter().any(|prefix| id.starts_with(prefix)))
    };
    for (index, package) in document["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if package.get("id").and_then(serde_json::Value::as_str) == Some(HAIR_PACKAGE) {
            return removed(
                ErrorCode::HumanPackageRevision,
                format!("/packages/{index}/id"),
                "the human.hair package",
            );
        }
    }
    for (index, attachment) in document["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if attachment.get("slot").and_then(serde_json::Value::as_str) == Some("hair") {
            return removed(
                ErrorCode::HumanStructure,
                format!("/attachments/{index}/slot"),
                "the hair slot",
            );
        }
        for field in ["asset", "material"] {
            if hair_asset(attachment.get(field)) {
                return removed(
                    ErrorCode::HumanMissingAsset,
                    format!("/attachments/{index}/{field}"),
                    "the scalp hair asset",
                );
            }
        }
    }
    if document.pointer("/physics/hair").is_some() {
        return removed(
            ErrorCode::HumanUnknownField,
            "/physics/hair".into(),
            "hair simulation",
        );
    }
    Ok(())
}

/// Rewrite only the asset references of the source contract. A display label or
/// a value in game metadata can start with the same package name.
fn rename_assets(
    document: &mut serde_json::Value,
    old: &str,
    new: &str,
    changes: &mut Vec<String>,
) {
    let count = document["attachments"].as_array().map_or(0, Vec::len);
    let mut rename = |pointer: &str| {
        if let Some(serde_json::Value::String(text)) = document.pointer_mut(pointer)
            && let Some(rest) = text.strip_prefix(old)
        {
            let renamed = format!("{new}{rest}");
            changes.push(format!("{pointer}: {text} -> {renamed}"));
            *text = renamed;
        }
    };
    for i in 0..count {
        rename(&format!("/attachments/{i}/asset"));
        rename(&format!("/attachments/{i}/material"));
    }
    for pointer in [
        "/geometry/proxy",
        "/model",
        "/pose/animation/asset",
        "/pose/expression/asset",
        "/rig/asset",
        "/surface/material",
    ] {
        rename(pointer);
    }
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

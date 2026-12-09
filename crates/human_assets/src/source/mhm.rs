//! MakeHuman II model file (`.mhm`) to native recipe conversion.
//!
//! The conversion maps data by exact identity: control names, attachment UUIDs, and source
//! paths from import manifests. It does not match by display name, and it makes no claim
//! that the result looks like the model in MakeHuman.
use crate::{AssetError, AssetResult, ValidatedPackage};
use human_core::{
    AssetId, HumanRecipe, ValidatedRecipe,
    catalog::{HumanCatalog, NumericRange},
    recipe::AttachmentSlot,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// A model file is a short list of settings. A larger file is not a model file.
pub const MHM_BYTE_LIMIT: u64 = 1024 * 1024;

const BODY_FIELDS: [(&str, &str); 8] = [
    ("macrodetails/Gender", "gender"),
    ("macrodetails/Age", "age"),
    ("macrodetails-universal/Muscle", "muscle"),
    ("macrodetails-universal/Weight", "weight"),
    ("macrodetails-height/Height", "height"),
    ("macrodetails-proportions/BodyProportions", "proportions"),
    ("breast/BreastSize", "breast_size"),
    ("breast/BreastFirmness", "breast_firmness"),
];
const PHENOTYPE_FIELDS: [(&str, &str); 3] = [
    ("macrodetails/African", "african"),
    ("macrodetails/Asian", "asian"),
    ("macrodetails/Caucasian", "caucasian"),
];
const SLOTS: [&str; 7] = [
    "clothes",
    "eyebrows",
    "eyelashes",
    "eyes",
    "hair",
    "teeth",
    "tongue",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MhmEquipment {
    pub line: usize,
    /// One of the attachment slots, or `proxy`.
    pub kind: String,
    pub name: String,
    pub uuid: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MhmMaterial {
    pub line: usize,
    pub name: String,
    pub uuid: String,
    pub path: String,
}

/// The lines of a model file, without interpretation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MhmFile {
    pub version: Option<String>,
    pub name: Option<String>,
    pub uuid: Option<String>,
    pub author: Option<String>,
    pub tags: Vec<String>,
    pub modifiers: Vec<(usize, String, f64)>,
    pub skin_material: Option<(usize, String)>,
    pub skeleton: Option<(usize, String)>,
    pub equipment: Vec<MhmEquipment>,
    pub materials: Vec<MhmMaterial>,
    /// Lines that this reader does not know: line number and keyword.
    pub unknown: Vec<(usize, String)>,
}

fn malformed(line: usize, message: &str) -> AssetError {
    AssetError::data(format!("MHM line {line}"), message)
}

/// Read the text of a model file. A line with too few fields is an error.
pub fn parse_mhm(text: &str) -> AssetResult<MhmFile> {
    let mut file = MhmFile::default();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let words: Vec<&str> = raw.split_whitespace().collect();
        let Some(key) = words.first().copied().filter(|key| !key.starts_with('#')) else {
            continue;
        };
        let field = |at: usize| {
            words
                .get(at)
                .map(|word| (*word).to_owned())
                .ok_or_else(|| malformed(line, "a field is missing"))
        };
        let rest = || words[1..].join(" ");
        match key {
            "version" => file.version = Some(field(1)?),
            "uuid" => file.uuid = Some(field(1)?),
            "name" => file.name = Some(rest()),
            "author" => file.author = Some(rest()),
            "tags" => {
                file.tags = rest()
                    .split(';')
                    .map(str::trim)
                    .filter(|tag| !tag.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            "modifier" => {
                let value: f64 = field(2)?
                    .parse()
                    .ok()
                    .filter(|value: &f64| value.is_finite())
                    .ok_or_else(|| malformed(line, "the modifier value is not a finite number"))?;
                file.modifiers.push((line, field(1)?, value));
            }
            "skinMaterial" => file.skin_material = Some((line, field(1)?)),
            "skeleton" => file.skeleton = Some((line, field(1)?)),
            // An asset name can contain spaces. The UUID and the path are the last words.
            "material" if words.len() >= 4 => file.materials.push(MhmMaterial {
                line,
                name: words[1..words.len() - 2].join(" "),
                uuid: field(words.len() - 2)?,
                path: field(words.len() - 1)?,
            }),
            "material" => return Err(malformed(line, "a field is missing")),
            kind if kind == "proxy" || SLOTS.contains(&kind) => {
                if words.len() < 3 {
                    return Err(malformed(line, "a field is missing"));
                }
                file.equipment.push(MhmEquipment {
                    line,
                    kind: kind.to_owned(),
                    name: words[1..words.len() - 1].join(" "),
                    uuid: field(words.len() - 1)?,
                });
            }
            other => file.unknown.push((line, other.to_owned())),
        }
    }
    Ok(file)
}

/// Exact source-path identities from the import manifests that made the selected packages.
#[derive(Clone, Debug, Default)]
pub struct SourceIndex {
    /// Model-file material path to native material ID.
    materials: BTreeMap<String, AssetId>,
}

/// A model file names a material without the `data/` directory and the base name.
/// `data/skins/hm08/default.mhmat` and `skins/default.mhmat` are the same file.
fn model_file_path(path: &str, base: Option<&str>) -> String {
    let path = path.strip_prefix("data/").unwrap_or(path);
    let mut parts: Vec<&str> = path.split('/').collect();
    if parts.len() > 2 && Some(parts[1]) == base {
        parts.remove(1);
    }
    parts.join("/")
}

impl SourceIndex {
    /// Add the material entries of one import manifest. Only materials of `catalog` are kept.
    pub fn add_manifest(&mut self, manifest: &Value, catalog: &HumanCatalog) -> AssetResult<()> {
        let base = manifest["base"].as_str();
        let path = |value: &Value| {
            value["input"]["path"]
                .as_str()
                .map(|p| model_file_path(p, base))
        };
        let mut add = |path: String, id: &str| -> AssetResult<()> {
            let id: AssetId = id
                .parse()
                .map_err(|_| AssetError::data(id, "invalid material ID"))?;
            if catalog.materials.contains(&id)
                && self
                    .materials
                    .insert(path.clone(), id.clone())
                    .is_some_and(|old| old != id)
            {
                return Err(AssetError::data(
                    path,
                    "two materials have the same source path",
                ));
            }
            Ok(())
        };
        for entry in manifest["materials"].as_array().into_iter().flatten() {
            if let (Some(path), Some(id)) = (path(entry), entry["id"].as_str()) {
                add(path, id)?;
            }
        }
        if let (Some(skin), Some(package)) = (
            manifest["skin_material"]["path"].as_str(),
            manifest["package_id"].as_str(),
        ) {
            // The base import makes the model default material from this input.
            let owned: Vec<_> = catalog
                .models
                .values()
                .map(|model| &model.default_material)
                .filter(|id| id.package() == package)
                .collect();
            if let [id] = owned[..] {
                add(model_file_path(skin, base), id.as_str())?;
            }
        }
        Ok(())
    }
}

/// What happened to each entry of the model file.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MhmReport {
    /// True when no supported entry stayed unresolved.
    pub complete: bool,
    pub source_version: Option<String>,
    pub counts: BTreeMap<String, usize>,
    /// Entries that the recipe contains.
    pub mapped: Vec<String>,
    /// Values that `--normalize` changed.
    pub normalized: Vec<String>,
    /// Entries of a supported kind that have no exact match in the selected packages.
    pub unresolved: Vec<String>,
    /// Entries that have no native equivalent.
    pub unsupported: Vec<String>,
    pub notes: Vec<String>,
}

pub struct MhmConversion {
    /// The recipe as written: only the fields that the model file sets.
    pub document: Value,
    pub recipe: ValidatedRecipe,
    pub report: MhmReport,
}

/// Convert a parsed model file for one model of the selected packages.
/// With `normalize`, a value outside its range is limited to the range and reported.
pub fn convert_mhm(
    file: &MhmFile,
    packages: &[ValidatedPackage],
    catalog: &HumanCatalog,
    model: Option<&AssetId>,
    sources: &SourceIndex,
    normalize: bool,
) -> AssetResult<MhmConversion> {
    if let Some(version) = &file.version
        && !version.trim_start_matches('v').starts_with("2.")
    {
        return Err(AssetError::data(
            version,
            "only MakeHuman II model files (version 2) are supported",
        ));
    }
    let model_id = match model {
        Some(id) => id.clone(),
        None => match catalog.models.keys().collect::<Vec<_>>()[..] {
            [id] => id.clone(),
            _ => {
                return Err(AssetError::data(
                    "model",
                    "select one model of the packages",
                ));
            }
        },
    };
    let entry = catalog
        .models
        .get(&model_id)
        .ok_or_else(|| AssetError::data(&model_id, "the model is not in the selected packages"))?;
    let mut report = MhmReport {
        source_version: file.version.clone(),
        notes: vec![
            "The recipe uses native generation rules. It does not reproduce the MakeHuman appearance or geometry.".into(),
        ],
        ..Default::default()
    };
    let limit = |report: &mut MhmReport, label: &str, value: f64, range: NumericRange| {
        if range.contains(value) {
            return Some(value);
        }
        if normalize {
            let limited = value.clamp(range.min, range.max);
            report
                .normalized
                .push(format!("{label}: {value} changed to {limited}"));
            return Some(limited);
        }
        report.unresolved.push(format!(
            "{label}: {value} is outside {}..{}",
            range.min, range.max
        ));
        None
    };
    let unit = NumericRange {
        min: 0.0,
        max: 1.0,
        default: 0.5,
    };
    let mut body = Map::new();
    let mut phenotype: BTreeMap<&str, f64> = BTreeMap::new();
    let mut modifiers = Map::new();
    let mut phenotype_lines = Vec::new();
    for (line, name, value) in &file.modifiers {
        let label = format!("line {line}: modifier {name}");
        if let Some((_, field)) = BODY_FIELDS.iter().find(|(pattern, _)| pattern == name) {
            if !entry.body_controls.contains(*field) {
                report
                    .unresolved
                    .push(format!("{label}: the model has no {field} control"));
            } else if let Some(value) = limit(&mut report, &label, *value, unit) {
                body.insert((*field).into(), json!(value));
                report.mapped.push(format!("{label} -> body.{field}"));
            }
        } else if let Some((_, field)) =
            PHENOTYPE_FIELDS.iter().find(|(pattern, _)| pattern == name)
        {
            if !entry.body_controls.contains("phenotype") {
                report
                    .unresolved
                    .push(format!("{label}: the model has no phenotype control"));
            } else if let Some(value) = limit(&mut report, &label, *value, unit) {
                phenotype.insert(field, value);
                phenotype_lines.push(format!("{label} -> body.phenotype.{field}"));
            }
        } else if let Some(control) = entry.controls.get(name) {
            if let Some(value) = limit(&mut report, &label, *value, control.range) {
                modifiers.insert(name.clone(), json!(value));
                report.mapped.push(format!("{label} -> modifiers"));
            }
        } else if name.starts_with("custom/") {
            report
                .unresolved
                .push(format!("{label}: user targets are not in a native package"));
        } else {
            report
                .unresolved
                .push(format!("{label}: the model catalog has no such control"));
        }
    }
    let mut phenotype_lines = std::mem::take(&mut phenotype_lines);
    if !phenotype.is_empty() {
        // The file omits a channel that has its default value of one third.
        let mut values: Vec<(&str, f64)> = PHENOTYPE_FIELDS
            .iter()
            .map(|(_, field)| (*field, phenotype.get(field).copied().unwrap_or(1.0 / 3.0)))
            .collect();
        let sum: f64 = values.iter().map(|(_, value)| value).sum();
        if (sum - 1.0).abs() > 1e-6 {
            if normalize && sum > 0.0 {
                for (_, value) in &mut values {
                    *value /= sum;
                }
                report
                    .normalized
                    .push(format!("phenotype sum {sum} changed to 1"));
            } else {
                report
                    .unresolved
                    .push(format!("phenotype values sum to {sum}, not to 1"));
                values.clear();
                phenotype_lines.clear();
            }
        }
        report.mapped.append(&mut phenotype_lines);
        if !values.is_empty() {
            body.insert(
                "phenotype".into(),
                Value::Object(
                    values
                        .into_iter()
                        .map(|(k, v)| (k.to_owned(), json!(v)))
                        .collect(),
                ),
            );
        }
    }

    let mut recipe = Map::new();
    recipe.insert("format".into(), json!("bevy-human"));
    if let Some(name) = file.name.as_deref().filter(|name| !name.is_empty()) {
        let id: String = name.chars().take(128).collect();
        report.mapped.push(format!("name -> id {id:?}"));
        recipe.insert("id".into(), json!(id));
    }
    recipe.insert(
        "packages".into(),
        packages
            .iter()
            .map(|p| json!({ "id": p.manifest.id.as_str(), "revision": p.manifest.revision }))
            .collect(),
    );
    recipe.insert("model".into(), json!(model_id.as_str()));
    if !body.is_empty() {
        recipe.insert("body".into(), Value::Object(body));
    }
    if !modifiers.is_empty() {
        recipe.insert("modifiers".into(), Value::Object(modifiers));
    }
    if let Some((line, path)) = &file.skin_material {
        let label = format!("line {line}: skinMaterial {path}");
        match sources.materials.get(path) {
            Some(id) => {
                recipe.insert("surface".into(), json!({ "material": id.as_str() }));
                report.mapped.push(format!("{label} -> surface.material {id}"));
            }
            None => report.unresolved.push(format!(
                "{label}: no import manifest names this source path; the model default material is used"
            )),
        }
    }

    // Attachments match on the source UUID only. A display name is not an identity.
    let owner = packages
        .iter()
        .find(|package| package.catalog.models.contains_key(&model_id))
        .ok_or_else(|| AssetError::data(&model_id, "no package has the model data"))?;
    let base = owner.load_model(&model_id)?.base;
    let mut by_uuid: BTreeMap<String, AssetId> = BTreeMap::new();
    let mut ambiguous = std::collections::BTreeSet::new();
    for package in packages {
        let ids = package
            .catalog
            .attachments
            .keys()
            .chain(package.catalog.proxies.keys());
        for id in ids {
            // An asset of another model cannot be in this recipe.
            let compatible = package
                .catalog
                .attachments
                .get(id)
                .map(|a| &a.compatibility)
                .or_else(|| package.catalog.proxies.get(id))
                .is_some_and(|c| c.models.contains(&base.digest));
            if !compatible {
                continue;
            }
            let asset = package.load_attachment(id, base.digest, base.logical_positions.len())?;
            let uuid = asset.source_uuid.to_lowercase();
            if by_uuid.insert(uuid.clone(), id.clone()).is_some() {
                ambiguous.insert(uuid);
            }
        }
    }
    let mut attachments: Vec<Value> = Vec::new();
    let mut attached: BTreeMap<String, usize> = BTreeMap::new();
    let mut proxy = None;
    // Parts that the recipe builds itself, by UUID.
    let mut built_in = std::collections::BTreeSet::new();
    for item in &file.equipment {
        let label = format!(
            "line {}: {} {} {}",
            item.line, item.kind, item.name, item.uuid
        );
        // The recipe builds these parts itself (`face`). A source mesh is not used.
        if ["eyes", "eyebrows", "eyelashes"].contains(&item.kind.as_str()) {
            built_in.insert(item.uuid.to_lowercase());
            report.unsupported.push(format!(
                "{label}: the recipe builds this part itself (the `face` section); the source mesh is not used"
            ));
            continue;
        }
        if ambiguous.contains(&item.uuid.to_lowercase()) {
            report
                .unresolved
                .push(format!("{label}: more than one asset has this UUID"));
            continue;
        }
        let Some(id) = by_uuid.get(&item.uuid.to_lowercase()) else {
            report
                .unresolved
                .push(format!("{label}: no selected package has this UUID"));
            continue;
        };
        if item.kind == "proxy" {
            if catalog.proxies.contains_key(id) {
                report
                    .mapped
                    .push(format!("{label} -> geometry.proxy {id}"));
                proxy = Some(id.clone());
            } else {
                report
                    .unresolved
                    .push(format!("{label}: {id} is not a proxy"));
            }
            continue;
        }
        let slot: AttachmentSlot = serde_json::from_value(json!(item.kind))?;
        if !catalog
            .attachments
            .get(id)
            .is_some_and(|a| a.slots.contains(&slot))
        {
            report
                .unresolved
                .push(format!("{label}: {id} does not fit the slot"));
            continue;
        }
        // MakeHuman keeps one asset in each slot other than clothes: the last line is used.
        // The same asset two times is one attachment.
        let replaced = attachments.iter().position(|a: &Value| {
            a["asset"] == json!(id.as_str())
                || (item.kind != "clothes" && a["slot"] == json!(item.kind))
        });
        let value = json!({ "slot": item.kind, "asset": id.as_str() });
        let index = match replaced {
            Some(index) => {
                report.notes.push(format!(
                    "{label}: replaces the earlier entry {}",
                    attachments[index]["asset"]
                ));
                attached.retain(|_, at| *at != index);
                attachments[index] = value;
                index
            }
            None => {
                attachments.push(value);
                attachments.len() - 1
            }
        };
        attached.insert(item.uuid.to_lowercase(), index);
        report.mapped.push(format!("{label} -> attachments {id}"));
    }
    for item in &file.materials {
        let label = format!("line {}: material {} {}", item.line, item.name, item.path);
        if built_in.contains(&item.uuid.to_lowercase()) {
            report.unsupported.push(format!(
                "{label}: the recipe paints this part itself (the `face` section); the source material is not used"
            ));
            continue;
        }
        match (attached.get(&item.uuid.to_lowercase()), sources.materials.get(&item.path)) {
            (Some(index), Some(id)) => {
                attachments[*index]["material"] = json!(id.as_str());
                report.mapped.push(format!("{label} -> attachment material {id}"));
            }
            (None, _) => report.unresolved.push(format!("{label}: its attachment is not resolved")),
            (_, None) => report.unresolved.push(format!(
                "{label}: no import manifest names this source path; the attachment default material is used"
            )),
        }
    }
    if !attachments.is_empty() {
        recipe.insert("attachments".into(), Value::Array(attachments));
    }
    if let Some(id) = proxy {
        recipe.insert("geometry".into(), json!({ "proxy": id.as_str() }));
    }
    if let Some((line, name)) = &file.skeleton {
        report.unsupported.push(format!(
            "line {line}: skeleton {name}: MakeHuman rigs are not used; add the rig ual.core/rigs/ual1 to the recipe"
        ));
    }
    for (line, keyword) in &file.unknown {
        report
            .unsupported
            .push(format!("line {line}: unknown keyword {keyword}"));
    }
    let mut source = Map::new();
    for (key, value) in [
        ("uuid", &file.uuid),
        ("author", &file.author),
        ("version", &file.version),
    ] {
        if let Some(value) = value {
            source.insert(key.into(), json!(value));
        }
    }
    if !file.tags.is_empty() {
        source.insert("tags".into(), json!(file.tags));
    }
    if !source.is_empty() {
        recipe.insert("metadata".into(), json!({ "mhm": source }));
    }
    let document = Value::Object(recipe);
    let recipe = HumanRecipe::from_json(&document.to_string())?;
    recipe.validate_catalog(catalog, &human_core::Capabilities::rigged_generation())?;
    report.complete = report.unresolved.is_empty();
    report.counts = BTreeMap::from([
        ("mapped".into(), report.mapped.len()),
        ("normalized".into(), report.normalized.len()),
        ("unresolved".into(), report.unresolved.len()),
        ("unsupported".into(), report.unsupported.len()),
    ]);
    Ok(MhmConversion {
        document,
        recipe,
        report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_keyword_is_read_and_unknown_lines_are_kept() {
        let file = parse_mhm(
            "# MakeHuman2 Model File\nversion v2.0.1\nname My  Model\nuuid abc\nauthor A B\n\
             tags one; two;\nmodifier macrodetails/Age 0.25\nmodifier head/head-oval -0.5\n\
             skinMaterial skins/default.mhmat\nskeleton default.mhskel\n\
             eyes HighPolyEyes 2c12\nproxy male df01\nmaterial HighPolyEyes 2c12 eyes/materials/brown.mhmat\n\
             subdivide 1\n",
        )
        .unwrap();
        assert_eq!(file.version.as_deref(), Some("v2.0.1"));
        assert_eq!(file.name.as_deref(), Some("My Model"));
        assert_eq!(file.author.as_deref(), Some("A B"));
        assert_eq!(file.tags, ["one", "two"]);
        assert_eq!(file.modifiers[1], (8, "head/head-oval".into(), -0.5));
        assert_eq!(file.skin_material, Some((9, "skins/default.mhmat".into())));
        assert_eq!(file.skeleton, Some((10, "default.mhskel".into())));
        assert_eq!(file.equipment.len(), 2);
        assert_eq!(file.equipment[1].kind, "proxy");
        assert_eq!(file.materials[0].path, "eyes/materials/brown.mhmat");
        assert_eq!(file.unknown, [(14, "subdivide".to_owned())]);
    }

    #[test]
    fn a_line_with_a_missing_or_invalid_field_is_an_error() {
        for text in [
            "modifier head/head-oval",
            "modifier a/b x",
            "modifier a/b NaN",
            "eyes Name",
            "material A b",
        ] {
            assert!(parse_mhm(text).is_err(), "{text}");
        }
    }

    #[test]
    fn source_paths_drop_the_data_directory_and_the_base_name() {
        assert_eq!(
            model_file_path("data/skins/hm08/default.mhmat", Some("hm08")),
            "skins/default.mhmat"
        );
        assert_eq!(
            model_file_path("eyes/materials/brown.mhmat", None),
            "eyes/materials/brown.mhmat"
        );
        assert_eq!(model_file_path("skins/hm08", Some("hm08")), "skins/hm08");
    }
}

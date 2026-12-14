use super::{
    context::{ImportManifest, InputPath, SourceContext},
    remove::VertexMap,
};
use crate::{AssetError, AssetResult, PackageLimits, data::*};
use human_core::{
    ContentDigest, Vec3,
    catalog::{ControlKind, ControlSpec, NumericRange},
    geometry::{SparseDelta, TargetSet},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Metres in one source unit (decimetre).
const SOURCE_SCALE: f32 = 0.1;

pub fn parse_target(
    bytes: &[u8],
    vertices: usize,
    scale: f32,
    limits: &PackageLimits,
) -> AssetResult<Vec<SparseDelta>> {
    let text = std::str::from_utf8(bytes).map_err(|e| AssetError::data("target", e))?;
    let mut result = Vec::new();
    let mut ids = BTreeSet::new();
    for (line_index, line) in text.lines().enumerate() {
        let tokens: Vec<_> = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        if tokens.is_empty() {
            continue;
        }
        let fail = || {
            AssetError::data(
                format!("target line {}", line_index + 1),
                "expected a unique logical vertex and three finite deltas",
            )
        };
        if tokens.len() != 4 {
            return Err(fail());
        }
        let vertex = tokens[0].parse::<u32>().map_err(|_| fail())?;
        let mut delta = [0.0; 3];
        for i in 0..3 {
            delta[i] = tokens[i + 1].parse::<f32>().map_err(|_| fail())? * scale;
        }
        let delta = Vec3::from_array(delta);
        if vertex as usize >= vertices || !ids.insert(vertex) || !delta.is_finite() {
            return Err(fail());
        }
        result.push(SparseDelta { vertex, delta });
        if result.len() > limits.target_deltas {
            return Err(AssetError::limit("target deltas"));
        }
    }
    Ok(result)
}

fn string<'a>(value: &'a Value, key: &str) -> AssetResult<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| AssetError::data(key, "expected a string"))
}
fn paired_id(negative: &str, positive: &str) -> String {
    let prefix = negative.rsplit_once('-').map(|(p, _)| p);
    if let Some(prefix) = prefix.and_then(|p| positive.strip_prefix(&format!("{p}-"))) {
        format!("{negative}|{prefix}")
    } else {
        format!("{negative}|{positive}")
    }
}

pub(super) fn import_targets(
    context: &mut SourceContext,
    manifest: &ImportManifest,
    digest: ContentDigest,
    map: &VertexMap,
    report: &mut ImportReport,
) -> AssetResult<(
    ImportedTargets,
    BTreeMap<String, ControlSpec>,
    BTreeSet<String>,
)> {
    let mut targets = BTreeMap::new();
    let mut modelling = BTreeMap::new();
    let mut macro_data = None;
    let mut total = 0usize;
    for directory in &manifest.target_roots {
        for input in context.directory_files(directory, "target")? {
            let id = input
                .path
                .strip_prefix(&format!("{}/", directory.path.trim_end_matches('/')))
                .and_then(|p| p.strip_suffix(".target"))
                .ok_or_else(|| {
                    AssetError::data(&input.path, "target lies outside selected directory")
                })?
                .to_string();
            crate::path::relative_path(&id)?;
            let source = parse_target(
                &context.read(&input)?,
                map.source_vertices(),
                SOURCE_SCALE,
                &context.limits,
            )?;
            // The deltas of a removed helper group go with the group.
            let mut data = Vec::with_capacity(source.len());
            for delta in source {
                if let Some(vertex) = map.get(delta.vertex)? {
                    data.push(SparseDelta { vertex, ..delta });
                }
            }
            total = total
                .checked_add(data.len())
                .ok_or_else(|| AssetError::limit("target deltas"))?;
            if total > context.limits.target_deltas {
                return Err(AssetError::limit("target deltas"));
            }
            if targets.insert(id.clone(), data).is_some() {
                report.diagnostics.push(format!(
                    "Target {id} overridden by {}:{}",
                    input.root, input.path
                ));
            }
        }
        for name in ["modelling.json", "macro.json"] {
            let input = InputPath {
                root: directory.root.clone(),
                path: format!("{}/{name}", directory.path.trim_end_matches('/')),
            };
            if !context.optional_file(&input)? {
                continue;
            }
            let data: Value = context.json(&input)?;
            if name == "macro.json" {
                if macro_data.replace(data).is_some() {
                    report.diagnostics.push(format!(
                        "Macro program overridden by {}:{}",
                        input.root, input.path
                    ));
                }
            } else {
                for (name, value) in data
                    .as_object()
                    .ok_or_else(|| AssetError::data("modelling.json", "expected an object"))?
                {
                    if modelling.insert(name.clone(), value.clone()).is_some() {
                        report.diagnostics.push(format!(
                            "Modelling entry {name} overridden by {}:{}",
                            input.root, input.path
                        ));
                    }
                }
            }
        }
    }
    if targets.len() > context.limits.targets {
        return Err(AssetError::limit("target files"));
    }
    let macro_data =
        macro_data.ok_or_else(|| AssetError::data("targets", "no selected macro.json"))?;
    let mut components = BTreeMap::new();
    let body_names = BTreeMap::from([
        ("gender", "gender"),
        ("age", "age"),
        ("muscle", "muscle"),
        ("weight", "weight"),
        ("height", "height"),
        ("proportion", "proportions"),
        ("cupsize", "breast_size"),
        ("firmness", "breast_firmness"),
        ("phenotype", "phenotype"),
    ]);
    for (name, data) in macro_data["components"]
        .as_object()
        .ok_or_else(|| AssetError::data("macro components", "expected object"))?
    {
        let body_field = body_names
            .get(name.as_str())
            .ok_or_else(|| AssetError::data(name, "unsupported native macro component"))?
            .to_string();
        let values = data["values"]
            .as_array()
            .ok_or_else(|| AssetError::data(name, "missing values"))?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| AssetError::data(name, "invalid value label"))
            })
            .collect::<AssetResult<Vec<_>>>()?;
        let knots = if let Some(values) = data.get("steps") {
            serde_json::from_value(values.clone())?
        } else {
            Vec::new()
        };
        components.insert(
            name.clone(),
            MacroComponent {
                body_field,
                values,
                knots,
            },
        );
    }
    let mut groups = Vec::new();
    let mut aliases = 0;
    let mut explicit_nulls = 0;
    let mut referenced = BTreeSet::new();
    for group in macro_data["macrodef"]
        .as_array()
        .ok_or_else(|| AssetError::data("macrodef", "expected groups"))?
    {
        let name = string(group, "name")?.to_string();
        let names: Vec<String> = serde_json::from_value(group["comp"].clone())?;
        let folder = string(group, "folder")?;
        crate::path::relative_path(folder)?;
        let mut combinations = vec![(String::new(), Vec::new())];
        for component in &names {
            let definition = components
                .get(component)
                .ok_or_else(|| AssetError::data(component, "undefined component"))?;
            let mut next = Vec::new();
            if combinations
                .len()
                .checked_mul(definition.values.len())
                .is_none_or(|n| n > 16384)
            {
                return Err(AssetError::limit("macro combinations"));
            }
            for (prefix, indices) in combinations {
                for (i, label) in definition.values.iter().enumerate() {
                    let mut path = indices.clone();
                    path.push(i as u32);
                    next.push((
                        if prefix.is_empty() {
                            label.clone()
                        } else {
                            format!("{prefix}-{label}")
                        },
                        path,
                    ));
                }
            }
            combinations = next;
        }
        let lookup: BTreeMap<_, _> = combinations.into_iter().collect();
        let mut entries = Vec::new();
        for entry in group["targets"]
            .as_array()
            .ok_or_else(|| AssetError::data(&name, "missing entries"))?
        {
            let label = string(entry, "name")?.to_string();
            let indices = lookup
                .get(&label)
                .ok_or_else(|| {
                    AssetError::data(&label, "entry is not a native component combination")
                })?
                .clone();
            let target = match entry.get("t") {
                Some(Value::Null) => {
                    explicit_nulls += 1;
                    None
                }
                Some(Value::String(target)) => {
                    if target != &label {
                        aliases += 1;
                    }
                    let id = format!("{folder}/{target}");
                    crate::path::relative_path(&id)?;
                    referenced.insert(id.clone());
                    Some(id)
                }
                _ => return Err(AssetError::data(&label, "missing explicit target or null")),
            };
            entries.push(MacroEntry {
                label,
                components: indices,
                target,
            });
        }
        let implicit_zero_combinations = lookup
            .len()
            .checked_sub(entries.len())
            .ok_or_else(|| AssetError::data(&name, "duplicate combinations"))?;
        groups.push(MacroGroup {
            name,
            components: names,
            entries,
            implicit_zero_combinations,
        });
    }
    let mut details = BTreeMap::new();
    let mut controls = BTreeMap::new();
    let mut body_controls = BTreeSet::new();
    let mut paired = 0;
    let mut singles = 0;
    for (name, data) in &modelling {
        if let Some(pattern) = data.get("macro").and_then(Value::as_str) {
            let component = macro_data["components"]
                .as_object()
                .unwrap()
                .iter()
                .find(|(_, v)| v.get("pattern").and_then(Value::as_str) == Some(pattern))
                .map(|(k, _)| k)
                .ok_or_else(|| AssetError::data(name, "macro has no native component"))?;
            body_controls.insert(components[component].body_field.clone());
            continue;
        }
        if data.get("barycentric").is_some() {
            body_controls.insert("phenotype".into());
            continue;
        }
        let positive = string(data, "incr")?.to_string();
        let negative = data.get("decr").and_then(Value::as_str).map(str::to_string);
        let id = negative
            .as_ref()
            .map(|n| paired_id(n, &positive))
            .unwrap_or_else(|| positive.clone());
        referenced.insert(positive.clone());
        if let Some(n) = &negative {
            referenced.insert(n.clone());
            paired += 1;
        } else {
            singles += 1;
        }
        let kind = if negative.is_some() {
            ControlKind::Paired
        } else {
            ControlKind::Single
        };
        let range = NumericRange {
            min: if negative.is_some() { -1.0 } else { 0.0 },
            max: 1.0,
            default: 0.0,
        };
        if details
            .insert(
                id.clone(),
                DetailControl {
                    id: id.clone(),
                    source_name: name.clone(),
                    negative,
                    positive,
                },
            )
            .is_some()
        {
            return Err(AssetError::data(id, "duplicate canonical detail ID"));
        }
        controls.insert(id, ControlSpec { kind, range });
    }
    let controls_native = NativeControls {
        details,
        components,
        groups,
    };
    crate::codec::targets::validate_controls(&controls_native, &targets)?;
    report.counts.extend([
        ("target_files".into(), targets.len()),
        ("target_deltas".into(), total),
        ("source_modelling_entries".into(), modelling.len()),
        ("detail_controls".into(), controls.len()),
        ("paired_controls".into(), paired),
        ("single_controls".into(), singles),
        ("macro_aliases".into(), aliases),
        ("explicit_null_links".into(), explicit_nulls),
        (
            "unreferenced_targets".into(),
            targets.keys().filter(|k| !referenced.contains(*k)).count(),
        ),
    ]);
    report.unsupported.push("Modelling UI fields, icons, formulas, randomizer expressions, symmetry UI, and source application defaults are not executable native data.".into());
    Ok((
        ImportedTargets {
            base_digest: digest,
            targets: TargetSet { targets },
            controls: controls_native,
            // Source values have at most three decimals.
            grid: Some(TargetGrid {
                divisor: 1000,
                scale: SOURCE_SCALE,
            }),
        },
        controls,
        body_controls,
    ))
}

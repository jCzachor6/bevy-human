use super::*;
use crate::{
    AssetError, AssetResult, PackageLimits,
    data::{ImportedTargets, NativeControls},
};
use human_core::{
    ContentDigest, Vec3,
    geometry::{SparseDelta, TargetSet},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
struct TargetRange {
    id: String,
    start: usize,
    count: usize,
}
#[derive(Serialize, Deserialize)]
struct Metadata {
    base_digest: ContentDigest,
    targets: Vec<TargetRange>,
    controls: NativeControls,
}

pub fn encode_targets(data: &ImportedTargets) -> AssetResult<Vec<u8>> {
    let mut ranges = Vec::new();
    let mut bytes = Vec::new();
    for (id, values) in &data.targets.targets {
        ranges.push(TargetRange {
            id: id.clone(),
            start: bytes.len() / 16,
            count: values.len(),
        });
        for delta in values {
            bytes.extend(delta.vertex.to_le_bytes());
            for v in delta.delta.to_array() {
                bytes.extend(v.to_le_bytes());
            }
        }
    }
    encode(vec![
        json_section(
            *b"META",
            &Metadata {
                base_digest: data.base_digest,
                targets: ranges,
                controls: data.controls.clone(),
            },
        )?,
        Section {
            tag: *b"DELT",
            format: DELTA,
            count: (bytes.len() / 16) as u64,
            bytes,
            required: true,
        },
    ])
}

pub fn decode_targets(
    bytes: &[u8],
    base_digest: ContentDigest,
    vertices: usize,
    limits: &PackageLimits,
) -> AssetResult<ImportedTargets> {
    let container = Container::decode(bytes, &[*b"META", *b"DELT"], limits)?;
    let meta: Metadata = json_from(&container, *b"META", limits)?;
    let section = container.get(*b"DELT", DELTA)?;
    if meta.base_digest != base_digest
        || meta.targets.len() > limits.targets
        || section.count > limits.target_deltas
    {
        return Err(AssetError::data(
            "targets",
            "wrong base digest or target limit exceeded",
        ));
    }
    let mut targets = BTreeMap::new();
    let mut seen = vec![0u32; vertices];
    let mut mark = 0u32;
    let mut expected = 0;
    for range in meta.targets {
        if range.start != expected
            || range.count > limits.target_deltas
            || range
                .start
                .checked_add(range.count)
                .is_none_or(|end| end > section.count)
        {
            return Err(AssetError::data("targets", "invalid delta range"));
        }
        let mut values = Vec::new();
        // A vertex can occur one time in a target. The mark is the number of the target.
        mark += 1;
        for record in section.bytes[range.start * 16..(range.start + range.count) * 16]
            .as_chunks::<16>()
            .0
            .iter()
        {
            let vertex = u32::from_le_bytes(record[..4].try_into().unwrap());
            let delta = Vec3::new(
                f32::from_le_bytes(record[4..8].try_into().unwrap()),
                f32::from_le_bytes(record[8..12].try_into().unwrap()),
                f32::from_le_bytes(record[12..16].try_into().unwrap()),
            );
            if vertex as usize >= vertices
                || !delta.is_finite()
                || std::mem::replace(&mut seen[vertex as usize], mark) == mark
            {
                return Err(AssetError::data(
                    &range.id,
                    "invalid or duplicate sparse vertex",
                ));
            }
            values.push(SparseDelta { vertex, delta });
        }
        expected += range.count;
        if targets.insert(range.id, values).is_some() {
            return Err(AssetError::data("targets", "duplicate target ID"));
        }
    }
    if expected != section.count {
        return Err(AssetError::data("targets", "unclaimed delta records"));
    }
    validate_controls(&meta.controls, &targets)?;
    Ok(ImportedTargets {
        base_digest,
        targets: TargetSet { targets },
        controls: meta.controls,
    })
}

pub fn validate_controls(
    controls: &NativeControls,
    targets: &BTreeMap<String, Vec<SparseDelta>>,
) -> AssetResult<()> {
    if controls.details.len() > 4096 || controls.components.len() > 32 || controls.groups.len() > 32
    {
        return Err(AssetError::limit("control programs"));
    }
    for (id, control) in &controls.details {
        if id != &control.id
            || !targets.contains_key(&control.positive)
            || control
                .negative
                .as_ref()
                .is_some_and(|t| !targets.contains_key(t))
        {
            return Err(AssetError::data(id, "unresolved detail branch"));
        }
    }
    for (name, component) in &controls.components {
        if component.values.is_empty()
            || component.values.len() > 32
            || component.values.iter().collect::<BTreeSet<_>>().len() != component.values.len()
            || (!component.knots.is_empty()
                && (component.knots.len() != component.values.len()
                    || component.knots.iter().any(|k| !k.is_finite())
                    || component.knots.windows(2).any(|p| p[0] >= p[1])))
        {
            return Err(AssetError::data(name, "invalid macro component"));
        }
    }
    for group in &controls.groups {
        let mut combinations = BTreeSet::new();
        if group.components.is_empty() || group.components.len() > 16 || group.entries.len() > 16384
        {
            return Err(AssetError::limit("macro group"));
        }
        for entry in &group.entries {
            if entry.components.len() != group.components.len()
                || !combinations.insert(&entry.components)
                || entry
                    .target
                    .as_ref()
                    .is_some_and(|t| !targets.contains_key(t))
            {
                return Err(AssetError::data(
                    &group.name,
                    "invalid macro target or duplicate combination",
                ));
            }
            for (component, index) in group.components.iter().zip(&entry.components) {
                if controls
                    .components
                    .get(component)
                    .is_none_or(|c| *index as usize >= c.values.len())
                {
                    return Err(AssetError::data(
                        &group.name,
                        "invalid macro component index",
                    ));
                }
            }
        }
    }
    Ok(())
}

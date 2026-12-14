use super::*;
use crate::{
    AssetError, AssetResult, PackageLimits,
    data::{ImportedTargets, NativeControls, TargetGrid},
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
    /// With a grid, the records are in `VSTP` and `QDLT`. Without one, they are in `DELT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grid: Option<TargetGrid>,
}

/// Writes the targets. When `data.grid` gives every component again bit for bit, the
/// records are a vertex step (`VSTP`) and three 16-bit counts (`QDLT`: all x, then all
/// y, then all z). Otherwise the records are `DELT` vertex and `f32` delta records.
pub fn encode_targets(data: &ImportedTargets) -> AssetResult<Vec<u8>> {
    let mut ranges = Vec::new();
    let mut records = 0;
    for (id, values) in &data.targets.targets {
        ranges.push(TargetRange {
            id: id.clone(),
            start: records,
            count: values.len(),
        });
        records += values.len();
    }
    let compact = data.grid.filter(|grid| grid.is_valid()).and_then(|grid| {
        let mut steps = Vec::with_capacity(records);
        let mut counts = vec![0i16; records * 3];
        let mut index = 0;
        for values in data.targets.targets.values() {
            let mut previous = None;
            for delta in values {
                steps.push(match previous {
                    None => delta.vertex,
                    Some(previous) => delta.vertex.wrapping_sub(previous),
                });
                previous = Some(delta.vertex);
                for (axis, value) in delta.delta.to_array().into_iter().enumerate() {
                    counts[axis * records + index] = grid.count(value)?;
                }
                index += 1;
            }
        }
        Some((grid, steps, counts))
    });
    let metadata = |grid| Metadata {
        base_digest: data.base_digest,
        targets: ranges,
        controls: data.controls.clone(),
        grid,
    };
    if let Some((grid, steps, counts)) = compact {
        return encode(vec![
            json_section(*b"META", &metadata(Some(grid)))?,
            u32_section(*b"VSTP", &steps),
            i16_section(*b"QDLT", &counts),
        ]);
    }
    let mut bytes = Vec::with_capacity(records * 16);
    for delta in data.targets.targets.values().flatten() {
        bytes.extend(delta.vertex.to_le_bytes());
        for v in delta.delta.to_array() {
            bytes.extend(v.to_le_bytes());
        }
    }
    encode(vec![
        json_section(*b"META", &metadata(None))?,
        Section {
            tag: *b"DELT",
            format: DELTA,
            count: records as u64,
            bytes,
            required: true,
        },
    ])
}

/// The records of one target: the vertex and the delta of each record.
enum Records<'a> {
    Floats(&'a [u8]),
    Grid {
        grid: TargetGrid,
        steps: &'a [u32],
        counts: &'a [i16],
        records: usize,
    },
}
impl Records<'_> {
    fn get(&self, index: usize, previous: Option<u32>) -> (u32, Vec3) {
        match self {
            Self::Floats(bytes) => {
                let record = &bytes[index * 16..index * 16 + 16];
                let float = |i: usize| f32::from_le_bytes(record[i..i + 4].try_into().unwrap());
                (
                    u32::from_le_bytes(record[..4].try_into().unwrap()),
                    Vec3::new(float(4), float(8), float(12)),
                )
            }
            Self::Grid {
                grid,
                steps,
                counts,
                records,
            } => (
                previous.map_or(steps[index], |p| p.wrapping_add(steps[index])),
                Vec3::new(
                    grid.value(counts[index]),
                    grid.value(counts[records + index]),
                    grid.value(counts[2 * records + index]),
                ),
            ),
        }
    }
}

pub fn decode_targets(
    bytes: &[u8],
    base_digest: ContentDigest,
    vertices: usize,
    limits: &PackageLimits,
) -> AssetResult<ImportedTargets> {
    let bytes = unpack(bytes, limits)?;
    let container = Container::decode(&bytes, &[*b"META", *b"DELT", *b"VSTP", *b"QDLT"], limits)?;
    let meta: Metadata = json_from(&container, *b"META", limits)?;
    let steps;
    let counts;
    let (records, total) = match meta.grid {
        None => {
            let section = container.get(*b"DELT", DELTA)?;
            (Records::Floats(section.bytes), section.count)
        }
        Some(grid) => {
            if !grid.is_valid() {
                return Err(AssetError::data("targets", "invalid delta grid"));
            }
            steps = read_u32(container.get(*b"VSTP", U32)?, limits.target_deltas)?;
            counts = read_i16(
                container.get(*b"QDLT", I16)?,
                limits.target_deltas.saturating_mul(3),
            )?;
            if counts.len() != steps.len() * 3 {
                return Err(AssetError::data(
                    "targets",
                    "delta counts differ from vertex steps",
                ));
            }
            let records = steps.len();
            (
                Records::Grid {
                    grid,
                    steps: &steps,
                    counts: &counts,
                    records,
                },
                records,
            )
        }
    };
    if meta.base_digest != base_digest
        || meta.targets.len() > limits.targets
        || total > limits.target_deltas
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
                .is_none_or(|end| end > total)
        {
            return Err(AssetError::data("targets", "invalid delta range"));
        }
        let mut values = Vec::with_capacity(range.count);
        // A vertex can occur one time in a target. The mark is the number of the target.
        mark += 1;
        let mut previous = None;
        for index in range.start..range.start + range.count {
            let (vertex, delta) = records.get(index, previous);
            previous = Some(vertex);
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
    if expected != total {
        return Err(AssetError::data("targets", "unclaimed delta records"));
    }
    validate_controls(&meta.controls, &targets)?;
    Ok(ImportedTargets {
        base_digest,
        targets: TargetSet { targets },
        controls: meta.controls,
        grid: meta.grid,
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

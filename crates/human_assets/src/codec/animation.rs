use super::*;
use crate::{AssetError, AssetResult, PackageLimits, data::*};
use human_core::{AssetId, ContentDigest, Quat, reach::Hold};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A clip for two humans has a hold for each time their hands meet.
const MAX_HOLDS: usize = 256;

#[derive(Serialize, Deserialize)]
struct TrackRange {
    node: u32,
    property: TrackProperty,
    time_start: usize,
    value_start: usize,
    count: usize,
}
#[derive(Serialize, Deserialize)]
struct Metadata {
    id: AssetId,
    source_name: String,
    variant: String,
    source_digest: ContentDigest,
    duration: f32,
    tracks: Vec<TrackRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    holds: Vec<Hold>,
}
pub fn encode_clip(clip: &ImportedClip) -> AssetResult<Vec<u8>> {
    let mut tracks = Vec::new();
    let mut times = Vec::new();
    let mut values = Vec::new();
    for track in &clip.tracks {
        tracks.push(TrackRange {
            node: track.node,
            property: track.property,
            time_start: times.len(),
            value_start: values.len(),
            count: track.times.len(),
        });
        times.extend(&track.times);
        values.extend(&track.values);
    }
    encode(vec![
        json_section(
            *b"META",
            &Metadata {
                id: clip.id.clone(),
                source_name: clip.source_name.clone(),
                variant: clip.variant.clone(),
                source_digest: clip.source_digest,
                duration: clip.duration,
                tracks,
                holds: clip.holds.clone(),
            },
        )?,
        floats_section(*b"TIME", F32, times),
        floats_section(*b"VALU", F32, values),
    ])
}
/// Decode a clip and check it. A package can have clips for the rig of another package: without
/// that rig the joints of the tracks are not checked.
pub fn decode_clip(
    bytes: &[u8],
    rig: Option<&UalRig>,
    limits: &PackageLimits,
) -> AssetResult<ImportedClip> {
    let bytes = unpack(bytes, limits)?;
    let c = Container::decode(&bytes, &[*b"META", *b"TIME", *b"VALU"], limits)?;
    let m: Metadata = json_from(&c, *b"META", limits)?;
    if m.tracks.len() > limits.channels {
        return Err(AssetError::limit("animation channels"));
    }
    let times = read_f32(c.get(*b"TIME", F32)?, limits.samples)?;
    let values = read_f32(c.get(*b"VALU", F32)?, limits.samples * 4)?;
    let mut tracks = Vec::new();
    let mut next_time = 0;
    let mut next_value = 0;
    for range in m.tracks {
        let time_end = range
            .time_start
            .checked_add(range.count)
            .ok_or_else(|| AssetError::limit("track times"))?;
        let value_end = range
            .count
            .checked_mul(range.property.width())
            .and_then(|n| range.value_start.checked_add(n))
            .ok_or_else(|| AssetError::limit("track values"))?;
        if range.time_start != next_time
            || range.value_start != next_value
            || time_end > times.len()
            || value_end > values.len()
        {
            return Err(AssetError::data("animation", "invalid track offsets"));
        }
        tracks.push(AnimationTrack {
            node: range.node,
            property: range.property,
            times: times[range.time_start..time_end].to_vec(),
            values: values[range.value_start..value_end].to_vec(),
        });
        next_time = time_end;
        next_value = value_end;
    }
    if next_time != times.len() || next_value != values.len() {
        return Err(AssetError::data("animation", "unclaimed sample values"));
    }
    let clip = ImportedClip {
        id: m.id,
        source_name: m.source_name,
        variant: m.variant,
        source_digest: m.source_digest,
        duration: m.duration,
        tracks,
        holds: m.holds,
    };
    validate_clip(&clip, rig, limits)?;
    Ok(clip)
}
pub fn validate_clip(
    clip: &ImportedClip,
    rig: Option<&UalRig>,
    limits: &PackageLimits,
) -> AssetResult<()> {
    if rig.is_some_and(|rig| clip.source_digest != rig.source_digest)
        || clip.tracks.len() != 195
        || !clip.duration.is_finite()
        || clip.duration < 0.0
        || clip.duration > limits.clip_seconds
        || clip.holds.len() > MAX_HOLDS
        || !clip.holds.iter().all(|hold| hold.is_valid(clip.duration))
        || !matches!(clip.variant.as_str(), "in_place" | "root_motion")
    {
        return Err(AssetError::data(
            &clip.id,
            "invalid UAL clip identity, duration, or channel count",
        ));
    }
    let joints: Option<BTreeSet<_>> = rig.map(|rig| rig.joint_nodes.iter().copied().collect());
    let mut channels = BTreeSet::new();
    let mut max_time = 0.0f32;
    let mut total = 0usize;
    for track in &clip.tracks {
        total = total
            .checked_add(track.times.len())
            .ok_or_else(|| AssetError::limit("clip samples"))?;
        if total > limits.samples
            || joints
                .as_ref()
                .is_some_and(|joints| !joints.contains(&track.node))
            || !channels.insert((track.node, track.property))
            || track.times.is_empty()
            || track.values.len() != track.times.len() * track.property.width()
            || track.times.iter().any(|t| !t.is_finite() || *t < 0.0)
            || track.times.windows(2).any(|p| p[0] >= p[1])
            || track.values.iter().any(|v| !v.is_finite())
        {
            return Err(AssetError::data(
                &clip.id,
                "invalid target, samples, or time order",
            ));
        }
        max_time = max_time.max(*track.times.last().unwrap());
        if track.property == TrackProperty::Rotation
            && track
                .values
                .as_chunks::<4>()
                .0
                .iter()
                .any(|v| (Quat::from_array(*v).length_squared() - 1.0).abs() > 1e-3)
        {
            return Err(AssetError::data(&clip.id, "invalid rotation sample"));
        }
        if track.property == TrackProperty::Scale && track.values.iter().any(|v| v.abs() < 1e-8) {
            return Err(AssetError::data(&clip.id, "singular animated scale"));
        }
    }
    if (clip.duration - max_time).abs() > 1e-5 {
        return Err(AssetError::data(
            &clip.id,
            "duration differs from sample range",
        ));
    }
    Ok(())
}

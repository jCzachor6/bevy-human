//! Explicit little-endian wire format. No casts of byte slices to Rust structs.
use crate::{AssetError, AssetResult, PackageLimits};
use std::collections::{BTreeMap, BTreeSet};

pub mod animation;
pub mod attachment;
pub mod baked;
pub mod model;
pub mod rig;
pub mod targets;

pub const MAGIC: &[u8; 8] = b"HUMANPK\0";
pub const UTF8: u16 = 1;
pub const U32: u16 = 2;
pub const F32: u16 = 3;
pub const VEC2: u16 = 4;
pub const VEC3: u16 = 5;
pub const MAT4: u16 = 6;
pub const DELTA: u16 = 7;
pub const PAIR: u16 = 8;
pub const BYTES: u16 = 9;
pub const REQUIRED: u16 = 1;

pub struct Section {
    pub tag: [u8; 4],
    pub format: u16,
    pub count: u64,
    pub bytes: Vec<u8>,
    pub required: bool,
}

#[derive(Clone, Copy)]
pub struct SectionRef<'a> {
    pub format: u16,
    pub count: usize,
    pub bytes: &'a [u8],
}

pub struct Container<'a> {
    sections: BTreeMap<[u8; 4], SectionRef<'a>>,
}

fn width(format: u16) -> Option<usize> {
    match format {
        UTF8 | BYTES => Some(1),
        U32 | F32 => Some(4),
        VEC2 | PAIR => Some(8),
        VEC3 => Some(12),
        MAT4 => Some(64),
        DELTA => Some(16),
        _ => None,
    }
}

pub fn encode(sections: Vec<Section>) -> AssetResult<Vec<u8>> {
    let mut tags = BTreeSet::new();
    let header = 32usize
        .checked_add(
            sections
                .len()
                .checked_mul(32)
                .ok_or_else(|| AssetError::limit("section table"))?,
        )
        .ok_or_else(|| AssetError::limit("header"))?;
    let mut bytes = vec![0; header];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[12..16].copy_from_slice(
        &u32::try_from(header)
            .map_err(|_| AssetError::limit("header"))?
            .to_le_bytes(),
    );
    bytes[16..20].copy_from_slice(
        &u32::try_from(sections.len())
            .map_err(|_| AssetError::limit("sections"))?
            .to_le_bytes(),
    );
    for (index, section) in sections.into_iter().enumerate() {
        if !tags.insert(section.tag) {
            return Err(AssetError::data("sections", "duplicate section tag"));
        }
        let expected = section
            .count
            .checked_mul(
                width(section.format)
                    .ok_or_else(|| AssetError::data("sections", "unknown record format"))?
                    as u64,
            )
            .ok_or_else(|| AssetError::limit("section size"))?;
        if expected != section.bytes.len() as u64 {
            return Err(AssetError::data(
                "sections",
                "record count does not match byte length",
            ));
        }
        while bytes.len() % 4 != 0 {
            bytes.push(0);
        }
        let offset = bytes.len() as u64;
        let start = 32 + index * 32;
        bytes[start..start + 4].copy_from_slice(&section.tag);
        bytes[start + 4..start + 6].copy_from_slice(&section.format.to_le_bytes());
        bytes[start + 6..start + 8]
            .copy_from_slice(&(if section.required { REQUIRED } else { 0u16 }).to_le_bytes());
        bytes[start + 8..start + 16].copy_from_slice(&offset.to_le_bytes());
        bytes[start + 16..start + 24].copy_from_slice(&(section.bytes.len() as u64).to_le_bytes());
        bytes[start + 24..start + 32].copy_from_slice(&section.count.to_le_bytes());
        bytes.extend(section.bytes);
    }
    let length = bytes.len() as u64;
    bytes[24..32].copy_from_slice(&length.to_le_bytes());
    Ok(bytes)
}

impl<'a> Container<'a> {
    pub fn decode(
        bytes: &'a [u8],
        allowed: &[[u8; 4]],
        limits: &PackageLimits,
    ) -> AssetResult<Self> {
        limits.validate()?;
        let fail = || {
            AssetError::new(
                "HUMAN_PACKAGE_BINARY",
                "container",
                "invalid header, section table, range, flags, overlap, or record size",
            )
        };
        if bytes.len() < 32
            || bytes.len() as u64 > limits.file_bytes
            || bytes.get(..8) != Some(MAGIC.as_slice())
        {
            return Err(fail());
        }
        let u16_at = |i| u16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
        let u32_at = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let u64_at = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        if u16_at(8) != 1 || u16_at(10) != 0 || u32_at(20) != 0 || u64_at(24) != bytes.len() as u64
        {
            return Err(fail());
        }
        let count = u32_at(16) as usize;
        if count > limits.sections {
            return Err(AssetError::limit("sections"));
        }
        let header = 32usize
            .checked_add(count.checked_mul(32).ok_or_else(fail)?)
            .ok_or_else(fail)?;
        if u32_at(12) as usize != header || header > bytes.len() {
            return Err(fail());
        }
        let mut sections = BTreeMap::new();
        let mut tags = BTreeSet::new();
        let mut ranges = Vec::new();
        for i in 0..count {
            let start = 32 + i * 32;
            let tag: [u8; 4] = bytes[start..start + 4].try_into().unwrap();
            let format = u16_at(start + 4);
            let flags = u16_at(start + 6);
            let offset = usize::try_from(u64_at(start + 8)).map_err(|_| fail())?;
            let length = usize::try_from(u64_at(start + 16)).map_err(|_| fail())?;
            let count = usize::try_from(u64_at(start + 24)).map_err(|_| fail())?;
            let end = offset.checked_add(length).ok_or_else(fail)?;
            if flags & !REQUIRED != 0
                || !tags.insert(tag)
                || offset < header
                || offset % 4 != 0
                || end > bytes.len()
            {
                return Err(fail());
            }
            ranges.push((offset, end));
            if !allowed.contains(&tag) {
                if flags & REQUIRED != 0 {
                    return Err(AssetError::new(
                        "HUMAN_PACKAGE_BINARY",
                        String::from_utf8_lossy(&tag),
                        "unknown required section",
                    ));
                }
                continue;
            }
            let width = width(format).ok_or_else(fail)?;
            if count.checked_mul(width) != Some(length) {
                return Err(fail());
            }
            sections.insert(
                tag,
                SectionRef {
                    format,
                    count,
                    bytes: &bytes[offset..end],
                },
            );
        }
        ranges.sort();
        if ranges.windows(2).any(|p| p[0].1 > p[1].0) {
            return Err(fail());
        }
        Ok(Self { sections })
    }

    pub fn get(&self, tag: [u8; 4], format: u16) -> AssetResult<SectionRef<'a>> {
        self.sections
            .get(&tag)
            .filter(|s| s.format == format)
            .copied()
            .ok_or_else(|| {
                AssetError::new(
                    "HUMAN_PACKAGE_BINARY",
                    String::from_utf8_lossy(&tag),
                    "missing section or wrong record format",
                )
            })
    }
}

pub fn json_section(tag: [u8; 4], value: &impl serde::Serialize) -> AssetResult<Section> {
    let bytes = serde_json::to_vec(value)?;
    Ok(Section {
        tag,
        format: UTF8,
        count: bytes.len() as u64,
        bytes,
        required: true,
    })
}
pub fn json_from<T: serde::de::DeserializeOwned>(
    container: &Container<'_>,
    tag: [u8; 4],
    limits: &PackageLimits,
) -> AssetResult<T> {
    let section = container.get(tag, UTF8)?;
    if section.bytes.len() as u64 > limits.json_bytes {
        return Err(AssetError::limit("JSON section"));
    }
    Ok(serde_json::from_slice(section.bytes)?)
}
pub fn u32_section(tag: [u8; 4], values: &[u32]) -> Section {
    Section {
        tag,
        format: U32,
        count: values.len() as u64,
        bytes: values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        required: true,
    }
}
pub fn floats_section(tag: [u8; 4], format: u16, values: impl IntoIterator<Item = f32>) -> Section {
    let bytes: Vec<_> = values.into_iter().flat_map(f32::to_le_bytes).collect();
    Section {
        tag,
        format,
        count: (bytes.len() / width(format).expect("fixed float format")) as u64,
        bytes,
        required: true,
    }
}
pub fn read_u32(section: SectionRef<'_>, limit: usize) -> AssetResult<Vec<u32>> {
    if section.count > limit {
        return Err(AssetError::limit("u32 array"));
    }
    Ok(section
        .bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_le_bytes(*v))
        .collect())
}
pub fn read_f32(section: SectionRef<'_>, limit: usize) -> AssetResult<Vec<f32>> {
    if section.bytes.len() / 4 > limit {
        return Err(AssetError::limit("float array"));
    }
    let values: Vec<_> = section
        .bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| f32::from_le_bytes(*v))
        .collect();
    if values.iter().any(|v| !v.is_finite()) {
        return Err(AssetError::data("float array", "non-finite value"));
    }
    Ok(values)
}

//! Typed package catalogs. Data import and package loading start in S2.
use crate::{AssetId, ContentDigest, PackageId, recipe::AttachmentSlot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HumanCatalog {
    pub packages: BTreeMap<PackageId, PackageEntry>,
    pub models: BTreeMap<AssetId, ModelEntry>,
    pub materials: BTreeSet<AssetId>,
    pub attachments: BTreeMap<AssetId, AttachmentEntry>,
    pub proxies: BTreeMap<AssetId, CompatibleAsset>,
    pub rigs: BTreeMap<AssetId, RigEntry>,
    pub expressions: BTreeMap<AssetId, PoseAssetEntry>,
    pub animations: BTreeMap<AssetId, PoseAssetEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackageEntry {
    pub revision: String,
    pub digest: ContentDigest,
    pub dependencies: BTreeMap<PackageId, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelEntry {
    pub digest: ContentDigest,
    pub profiles: BTreeSet<String>,
    pub default_material: AssetId,
    pub body_controls: BTreeSet<String>,
    pub controls: BTreeMap<String, ControlSpec>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct NumericRange {
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

impl NumericRange {
    pub fn contains(self, value: f64) -> bool {
        value.is_finite()
            && self.min.is_finite()
            && self.max.is_finite()
            && self.min <= value
            && value <= self.max
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlKind {
    Paired,
    Single,
    BodyMacro,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlSpec {
    pub kind: ControlKind,
    pub range: NumericRange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompatibleAsset {
    pub models: BTreeSet<ContentDigest>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AttachmentEntry {
    pub compatibility: CompatibleAsset,
    pub slots: BTreeSet<AttachmentSlot>,
    pub default_material: AssetId,
    pub z_depth: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RigEntry {
    pub compatibility: CompatibleAsset,
    pub joint_count: usize,
    pub body_units: BTreeMap<String, NumericRange>,
    pub face_units: BTreeMap<String, NumericRange>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoseAssetEntry {
    pub rigs: BTreeSet<AssetId>,
}

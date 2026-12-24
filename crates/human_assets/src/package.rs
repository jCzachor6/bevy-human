use crate::{
    AssetError, AssetResult, codec,
    data::*,
    path::{PackageSource, relative_path},
};
use human_core::{
    AssetId, ContentDigest, PackageId,
    catalog::{HumanCatalog, NumericRange, PackageEntry},
    geometry::BaseModel,
    profile::hm08::{figure, sculpt},
};
use serde::{Deserialize, Serialize};
#[cfg(feature = "source-import")]
use std::fs;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PackageLimits {
    pub file_bytes: u64,
    pub json_bytes: u64,
    pub package_bytes: u64,
    pub decoded_bytes: u64,
    pub files: usize,
    pub sections: usize,
    pub vertices: usize,
    pub polygons: usize,
    pub targets: usize,
    pub target_deltas: usize,
    pub joints: usize,
    pub influences: usize,
    pub clips: usize,
    pub channels: usize,
    pub samples: usize,
    pub clip_seconds: f32,
    pub image_dimension: u32,
}
impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            file_bytes: 128 * 1024 * 1024,
            json_bytes: 16 * 1024 * 1024,
            package_bytes: 512 * 1024 * 1024,
            decoded_bytes: 1024 * 1024 * 1024,
            files: 4096,
            sections: 64,
            vertices: 500_000,
            polygons: 500_000,
            targets: 4096,
            target_deltas: 8_000_000,
            joints: 1024,
            influences: 4_000_000,
            clips: 512,
            channels: 4096,
            samples: 4_000_000,
            clip_seconds: 3600.0,
            image_dimension: 16_384,
        }
    }
}

impl PackageLimits {
    pub fn validate(&self) -> AssetResult<()> {
        let counts = [
            self.files,
            self.sections,
            self.vertices,
            self.polygons,
            self.targets,
            self.target_deltas,
            self.joints,
            self.influences,
            self.clips,
            self.channels,
            self.samples,
        ];
        if counts.iter().any(|n| *n == 0 || *n > usize::MAX / 128)
            || self.file_bytes == 0
            || self.json_bytes > self.file_bytes
            || self.decoded_bytes == 0
            || !self.clip_seconds.is_finite()
            || self.clip_seconds <= 0.0
        {
            return Err(AssetError::data(
                "limits",
                "invalid or overflow-prone package limits",
            ));
        }
        Ok(())
    }
}

/// The package format that this release writes. It reads formats 1 and 2.
/// Format 2 puts each binary payload in a Zstandard frame, can keep target deltas as
/// 16-bit counts, and leaves out the render topology of a model.
pub const FORMAT_MAJOR: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadKind {
    Geometry,
    Targets,
    Landmarks,
    Attachment,
    Material,
    UalRig,
    Animation,
    PoseSet,
    PoseExpression,
    Texture,
    Catalog,
    Provenance,
    Report,
    Notice,
    Compatibility,
}
impl PayloadKind {
    /// A payload in the binary container: a model, targets, landmarks and weights, an
    /// attachment, a rig, or a clip.
    pub fn is_binary(self) -> bool {
        matches!(
            self,
            Self::Geometry
                | Self::Targets
                | Self::Landmarks
                | Self::Attachment
                | Self::UalRig
                | Self::Animation
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayloadEntry {
    pub path: String,
    pub bytes: u64,
    pub digest: ContentDigest,
    pub required: bool,
    pub kind: PayloadKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Model,
    Attachment,
    Proxy,
    Material,
    Rig,
    Animation,
    PoseSet,
    Expression,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetLocation {
    pub kind: AssetKind,
    pub payloads: Vec<String>,
    pub dependencies: Vec<AssetId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    pub id: PackageId,
    pub revision: String,
    pub format_major: u16,
    pub generation_profile: String,
    pub content_digest: ContentDigest,
    pub dependencies: BTreeMap<PackageId, String>,
    pub model_digests: BTreeMap<AssetId, ContentDigest>,
    pub assets: BTreeMap<AssetId, AssetLocation>,
    pub payloads: Vec<PayloadEntry>,
}
impl PackageManifest {
    pub fn calculate_digest(&self) -> AssetResult<ContentDigest> {
        Ok(ContentDigest::of(&serde_json::to_vec(&(
            &self.id,
            &self.revision,
            self.format_major,
            &self.generation_profile,
            &self.dependencies,
            &self.model_digests,
            &self.assets,
            &self.payloads,
        ))?))
    }
}

/// The identity of a clip inside a package. See [`ValidatedPackage::clip_identity`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipIdentity {
    /// The digest of the source file of the clip.
    pub source: ContentDigest,
    /// The digest of the stored bytes that give the clip.
    pub payload: ContentDigest,
}

/// A checked manifest and catalog. Payloads are read on demand and their hashes are checked again.
#[derive(Clone, Debug)]
pub struct ValidatedPackage {
    pub manifest: PackageManifest,
    pub catalog: HumanCatalog,
    root: PathBuf,
    source: PackageSource,
    limits: PackageLimits,
}
impl ValidatedPackage {
    pub fn open(manifest_path: &Path, limits: &PackageLimits) -> AssetResult<Self> {
        let manifest = manifest_path.canonicalize()?;
        let root = manifest
            .parent()
            .ok_or_else(|| AssetError::data("manifest", "missing package root"))?;
        let name = manifest
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AssetError::data("manifest", "invalid manifest name"))?;
        Self::open_from(&PackageSource::disk(root)?, name, limits)
    }

    /// Open a manifest relative to a disk or host root. Use the same source and
    /// validation for initial inspection and all later reads.
    pub fn open_from(
        source: &PackageSource,
        path: &str,
        limits: &PackageLimits,
    ) -> AssetResult<Self> {
        limits.validate()?;
        let (source, root, name) = source.at_manifest(path)?;
        let manifest: PackageManifest =
            serde_json::from_slice(&source.read(&name, limits.json_bytes)?)
                .map_err(|error| AssetError::data(path, error))?;
        if !(1..=FORMAT_MAJOR).contains(&manifest.format_major)
            || manifest.generation_profile != "human-default"
            || manifest.revision.is_empty()
            || manifest.revision.len() > 128
            || manifest
                .revision
                .bytes()
                .any(|b| !b.is_ascii_alphanumeric() && !b"._-".contains(&b))
            || matches!(manifest.revision.as_str(), "." | "..")
        {
            return Err(AssetError::data(
                "manifest",
                "unsupported package format, profile, or revision",
            ));
        }
        if manifest.payloads.len() > limits.files || manifest.assets.len() > limits.files {
            return Err(AssetError::limit("manifest entries"));
        }
        if manifest.calculate_digest()? != manifest.content_digest {
            return Err(AssetError::new(
                "HUMAN_PACKAGE_CHECKSUM",
                "manifest",
                "package content digest mismatch",
            ));
        }
        let mut paths = BTreeSet::new();
        let mut total = 0u64;
        for entry in &manifest.payloads {
            relative_path(&entry.path)?;
            total = total
                .checked_add(entry.bytes)
                .ok_or_else(|| AssetError::limit("payload bytes"))?;
            if !paths.insert(&entry.path)
                || entry.bytes > limits.file_bytes
                || (matches!(
                    entry.kind,
                    PayloadKind::Material
                        | PayloadKind::Compatibility
                        | PayloadKind::Catalog
                        | PayloadKind::Provenance
                        | PayloadKind::Report
                ) && entry.bytes > limits.json_bytes)
                || entry
                    .bytes
                    .checked_mul(16)
                    .is_none_or(|n| n > limits.decoded_bytes)
                || total > limits.package_bytes
            {
                return Err(AssetError::limit(&entry.path));
            }
        }
        let read = |relative: &str| -> AssetResult<Vec<u8>> {
            let entry = manifest
                .payloads
                .iter()
                .find(|e| e.path == relative)
                .ok_or_else(|| AssetError::data(relative, "payload is not in the manifest"))?;
            let bytes = source.read(relative, limits.file_bytes)?;
            if bytes.len() as u64 != entry.bytes || ContentDigest::of(&bytes) != entry.digest {
                return Err(AssetError::new(
                    "HUMAN_PACKAGE_CHECKSUM",
                    relative,
                    "payload length or checksum mismatch",
                ));
            }
            Ok(bytes)
        };
        // A package of an earlier release can have a catalog that this release cannot
        // read. The message names the file, because a package root can hold many packages.
        let mut catalog: HumanCatalog =
            serde_json::from_slice(&read("catalog.json")?).map_err(|error| {
                AssetError::data(
                    root.join("catalog.json").display(),
                    format!("the catalog is not of this release of the tools: {error}"),
                )
            })?;
        if !catalog.packages.is_empty() {
            return Err(AssetError::data(
                "catalog",
                "on-disk catalogs must not redefine package identities",
            ));
        }
        let mut assigned = BTreeSet::new();
        for (id, location) in &manifest.assets {
            if id.package() != manifest.id.as_str()
                || location.payloads.is_empty()
                || location.payloads.iter().any(|p| !paths.contains(p))
            {
                return Err(AssetError::data(
                    id,
                    "invalid asset namespace or unresolved payload",
                ));
            }
            let expected: &[PayloadKind] = match location.kind {
                AssetKind::Model => &[
                    PayloadKind::Geometry,
                    PayloadKind::Targets,
                    PayloadKind::Landmarks,
                ],
                AssetKind::Attachment | AssetKind::Proxy => &[PayloadKind::Attachment],
                AssetKind::Material => &[PayloadKind::Material],
                AssetKind::Rig => &[PayloadKind::UalRig, PayloadKind::UalRig],
                AssetKind::Animation => &[PayloadKind::Animation],
                AssetKind::PoseSet => &[PayloadKind::PoseSet],
                AssetKind::Expression => &[PayloadKind::PoseExpression],
            };
            if location.payloads.len() != expected.len() {
                return Err(AssetError::data(
                    id,
                    "asset payload count differs from its type",
                ));
            }
            for (path, kind) in location.payloads.iter().zip(expected) {
                if !assigned.insert(path.clone())
                    || manifest
                        .payloads
                        .iter()
                        .find(|p| &p.path == path)
                        .is_none_or(|p| p.kind != *kind || !p.required)
                {
                    return Err(AssetError::data(
                        id,
                        "duplicate, optional, or mistyped asset payload",
                    ));
                }
            }
            for dependency in &location.dependencies {
                if dependency.package() == manifest.id.as_str() {
                    if !manifest.assets.contains_key(dependency) {
                        return Err(AssetError::data(id, "unresolved local asset dependency"));
                    }
                } else if !manifest
                    .dependencies
                    .keys()
                    .any(|p| p.as_str() == dependency.package())
                {
                    return Err(AssetError::data(id, "asset dependency has no package lock"));
                }
            }
            let exists = match location.kind {
                AssetKind::Model => catalog.models.contains_key(id),
                AssetKind::Attachment => catalog.attachments.contains_key(id),
                AssetKind::Proxy => catalog.proxies.contains_key(id),
                AssetKind::Material => catalog.materials.contains(id),
                AssetKind::Rig => catalog.rigs.contains_key(id),
                AssetKind::Animation => catalog.animations.contains_key(id),
                AssetKind::PoseSet => catalog.pose_sets.contains_key(id),
                AssetKind::Expression => catalog.expressions.contains_key(id),
            };
            if !exists {
                return Err(AssetError::data(id, "asset is absent from catalog"));
            }
        }
        for entry in &manifest.payloads {
            if matches!(
                entry.kind,
                PayloadKind::Geometry
                    | PayloadKind::Targets
                    | PayloadKind::Landmarks
                    | PayloadKind::Attachment
                    | PayloadKind::Material
                    | PayloadKind::UalRig
                    | PayloadKind::Animation
                    | PayloadKind::PoseSet
                    | PayloadKind::PoseExpression
            ) && !assigned.contains(&entry.path)
            {
                return Err(AssetError::data(
                    &entry.path,
                    "unclaimed native asset payload",
                ));
            }
        }
        for id in catalog
            .models
            .keys()
            .chain(catalog.attachments.keys())
            .chain(catalog.proxies.keys())
            .chain(catalog.materials.iter())
            .chain(catalog.rigs.keys())
            .chain(catalog.animations.keys())
            .chain(catalog.pose_sets.keys())
            .chain(catalog.expressions.keys())
        {
            if !manifest.assets.contains_key(id) {
                return Err(AssetError::data(id, "catalog entry has no asset payload"));
            }
        }
        catalog.packages.insert(
            manifest.id.clone(),
            PackageEntry {
                revision: manifest.revision.clone(),
                digest: manifest.content_digest,
                dependencies: manifest.dependencies.clone(),
            },
        );
        let package = Self {
            manifest,
            catalog,
            root,
            source,
            limits: limits.clone(),
        };
        package.validate_payloads()?;
        Ok(package)
    }

    /// The manifest directory. For a host source this is a virtual prefix.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn read_payload(&self, path: &str) -> AssetResult<Vec<u8>> {
        let entry = self
            .manifest
            .payloads
            .iter()
            .find(|e| e.path == path)
            .ok_or_else(|| AssetError::data(path, "unlisted payload"))?;
        let bytes = self.source.read(path, self.limits.file_bytes)?;
        if bytes.len() as u64 != entry.bytes || ContentDigest::of(&bytes) != entry.digest {
            return Err(AssetError::new(
                "HUMAN_PACKAGE_CHECKSUM",
                path,
                "payload checksum mismatch",
            ));
        }
        Ok(bytes)
    }
    fn model_location(&self, id: &AssetId) -> AssetResult<&AssetLocation> {
        let location = self.manifest.assets.get(id);
        location
            .filter(|a| a.kind == AssetKind::Model)
            .ok_or_else(|| AssetError::data(id, "unknown model"))
    }
    pub fn load_model(&self, id: &AssetId) -> AssetResult<ImportedModel> {
        let location = self.model_location(id)?;
        let mut model =
            codec::model::decode_model(&self.read_payload(&location.payloads[0])?, &self.limits)?;
        // Parts of the head of `hm08` get texture islands of their own.
        if human_core::skin::remap(&mut model.base) {
            model.render = crate::geometry::build_topology(&model)?;
        }
        Ok(model)
    }
    /// The targets and the control program of a model: those of the package, and the modifiers
    /// that the generator sculpts itself on a model that it knows.
    pub fn load_targets(&self, id: &AssetId) -> AssetResult<ImportedTargets> {
        self.targets_of(&self.load_model(id)?.base)
    }
    /// [`Self::load_targets`] for a model that the caller has already.
    pub fn targets_of(&self, base: &BaseModel) -> AssetResult<ImportedTargets> {
        let mut targets = self.packaged_targets(base)?;
        if sculpt::supports(&base.id)
            && let Some(face) = sculpt::targets(base)
        {
            let face = sculpt::CONTROLS.iter().zip(face);
            let face = face.map(|(c, deltas)| (c.id, sculpt::target_names(c), deltas));
            let figure = figure::CONTROLS.iter().zip(figure::targets(base));
            let figure = figure.map(|(c, deltas)| (c.id, figure::target_names(c), deltas));
            for (id, names, deltas) in face.chain(figure) {
                let [negative, positive] = names.clone();
                targets.controls.details.insert(
                    id.into(),
                    DetailControl {
                        id: id.into(),
                        source_name: id.into(),
                        negative: Some(negative),
                        positive,
                    },
                );
                targets
                    .targets
                    .targets
                    .extend(names.into_iter().zip(deltas));
            }
        }
        Ok(targets)
    }
    fn packaged_targets(&self, base: &BaseModel) -> AssetResult<ImportedTargets> {
        let id = &base.id;
        let location = self.model_location(id)?;
        let path = location
            .payloads
            .iter()
            .find(|p| self.kind(p) == Some(PayloadKind::Targets))
            .ok_or_else(|| AssetError::data(id, "missing target payload"))?;
        codec::targets::decode_targets(
            &self.read_payload(path)?,
            base.digest,
            base.logical_positions.len(),
            &self.limits,
        )
    }
    pub fn load_landmarks(&self, id: &AssetId) -> AssetResult<LandmarksAndWeights> {
        self.landmarks_of(&self.load_model(id)?.base)
    }
    /// [`Self::load_landmarks`] for a model that the caller has already.
    pub fn landmarks_of(&self, base: &BaseModel) -> AssetResult<LandmarksAndWeights> {
        let id = &base.id;
        let location = self.model_location(id)?;
        let path = location
            .payloads
            .iter()
            .find(|p| self.kind(p) == Some(PayloadKind::Landmarks))
            .ok_or_else(|| AssetError::data(id, "missing landmark payload"))?;
        codec::rig::decode_landmarks(
            &self.read_payload(path)?,
            base.digest,
            base.logical_positions.len(),
            &self.limits,
        )
    }
    /// True when the package has the source rigs that its clips move. A package of clips for the
    /// rig of another package has none.
    pub fn has_source_rigs(&self) -> bool {
        self.kind("rigs/in_place.hbin") == Some(PayloadKind::UalRig)
    }
    pub fn load_ual_rig(&self, variant: &str) -> AssetResult<UalRig> {
        if !matches!(variant, "in_place" | "root_motion") {
            return Err(AssetError::data(variant, "unknown UAL variant"));
        }
        codec::rig::decode_ual_rig(
            &self.read_payload(&format!("rigs/{variant}.hbin"))?,
            &self.limits,
        )
    }
    pub fn load_pose_set(&self, id: &AssetId) -> AssetResult<ImportedPoseSet> {
        let location = self
            .manifest
            .assets
            .get(id)
            .filter(|asset| asset.kind == AssetKind::PoseSet)
            .ok_or_else(|| AssetError::data(id, "required pose set is absent"))?;
        let set: ImportedPoseSet =
            serde_json::from_slice(&self.read_payload(&location.payloads[0])?)?;
        let entry = self
            .catalog
            .pose_sets
            .get(id)
            .ok_or_else(|| AssetError::data(id, "pose set is absent from the catalog"))?;
        check_pose_set(entry, &set).map_err(|message| AssetError::data(id, message))?;
        if !self.catalog.models.contains_key(&set.model) {
            return Err(AssetError::data(
                id,
                "pose set does not match the catalog rig or model",
            ));
        }
        Ok(set)
    }
    pub fn load_expression(&self, id: &AssetId) -> AssetResult<ImportedExpression> {
        let location = self
            .manifest
            .assets
            .get(id)
            .filter(|asset| asset.kind == AssetKind::Expression)
            .ok_or_else(|| AssetError::data(id, "required expression is absent"))?;
        let expression: ImportedExpression =
            serde_json::from_slice(&self.read_payload(&location.payloads[0])?)?;
        if expression.id != *id || !self.catalog.expressions.contains_key(id) {
            return Err(AssetError::data(
                id,
                "expression identity differs from its manifest",
            ));
        }
        Ok(expression)
    }
    fn clip_location(&self, id: &AssetId) -> AssetResult<(&str, &'static str)> {
        let location = self
            .manifest
            .assets
            .get(id)
            .filter(|asset| asset.kind == AssetKind::Animation)
            .ok_or_else(|| AssetError::data(id, "required animation clip is absent"))?;
        let path = location
            .payloads
            .first()
            .ok_or_else(|| AssetError::data(id, "animation clip has no payload"))?;
        let variant = if path.starts_with("animations/in_place/") {
            "in_place"
        } else if path.starts_with("animations/root_motion/") {
            "root_motion"
        } else {
            return Err(AssetError::data(path, "missing clip namespace"));
        };
        Ok((path, variant))
    }
    /// The namespace of a clip: `in_place` or `root_motion`. It selects the source rig.
    pub fn clip_variant(&self, id: &AssetId) -> AssetResult<&'static str> {
        Ok(self.clip_location(id)?.1)
    }
    /// The digest that the manifest gives to a payload. Reading the payload checks it again.
    pub fn payload_digest(&self, path: &str) -> AssetResult<ContentDigest> {
        self.manifest
            .payloads
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| entry.digest)
            .ok_or_else(|| AssetError::data(path, "unlisted payload"))
    }
    /// The namespace of a clip (`in_place` or `root_motion`) and the digest of the bytes that a
    /// read of the clip decodes: the payload of the clip, and the payload of the source rig that
    /// gives its joints when this package has it. The digest changes when the clip data of a
    /// revision changes, even if the clip keeps the digest of its source file. This reads the
    /// manifest only.
    pub fn clip_payload(&self, id: &AssetId) -> AssetResult<(&'static str, ContentDigest)> {
        let (path, variant) = self.clip_location(id)?;
        let mut bytes = self.payload_digest(path)?.0.to_vec();
        if self.has_source_rigs() {
            bytes.extend(self.payload_digest(&format!("rigs/{variant}.hbin"))?.0);
        }
        Ok((variant, ContentDigest::of(&bytes)))
    }
    /// What identifies a clip of this package: the digest of the source file that the clip
    /// came from, and the digest of its stored bytes ([`Self::clip_payload`]). This reads the
    /// source rig of the clip, not the clip.
    pub fn clip_identity(&self, id: &AssetId) -> AssetResult<ClipIdentity> {
        let (variant, payload) = self.clip_payload(id)?;
        Ok(ClipIdentity {
            source: self.load_ual_rig(variant)?.source_digest,
            payload,
        })
    }
    /// Identifies the bytes of the source rest profile of the UAL rigs of this package (see
    /// `generate::rig_profile`). It changes when either source rig changes.
    pub fn profile_digest(&self) -> AssetResult<ContentDigest> {
        let in_place = self.payload_digest("rigs/in_place.hbin")?;
        let root_motion = self.payload_digest("rigs/root_motion.hbin")?;
        Ok(ContentDigest::of(&[in_place.0, root_motion.0].concat()))
    }
    pub fn load_clip(&self, id: &AssetId) -> AssetResult<(String, ImportedClip)> {
        let variant = self.clip_variant(id)?;
        let rig = self.load_ual_rig(variant)?;
        Ok((variant.into(), self.load_clip_with_rig(id, &rig)?))
    }
    /// Decode a clip with a source rig that the caller already loaded.
    /// `rig` must be the rig of the clip namespace ([`Self::clip_variant`]).
    /// Use this function to decode many clips without a rig decode for each one.
    pub fn load_clip_with_rig(&self, id: &AssetId, rig: &UalRig) -> AssetResult<ImportedClip> {
        let (path, variant) = self.clip_location(id)?;
        let bytes = self.read_payload(path)?;
        let clip = codec::animation::decode_clip(&bytes, Some(rig), &self.limits)?;
        if clip.id != *id {
            return Err(AssetError::data(
                id,
                "animation identity differs from its manifest",
            ));
        }
        if clip.variant != variant {
            return Err(AssetError::data(
                id,
                "animation namespace differs from its payload path",
            ));
        }
        Ok(clip)
    }
    pub fn load_attachment(
        &self,
        id: &AssetId,
        digest: ContentDigest,
        vertices: usize,
    ) -> AssetResult<ImportedAttachment> {
        let location = self
            .manifest
            .assets
            .get(id)
            .filter(|a| matches!(a.kind, AssetKind::Attachment | AssetKind::Proxy))
            .ok_or_else(|| AssetError::data(id, "required fitting payload is absent"))?;
        let asset = codec::attachment::decode_attachment(
            &self.read_payload(&location.payloads[0])?,
            digest,
            vertices,
            &self.limits,
        )?;
        if asset.id != *id {
            return Err(AssetError::data(
                id,
                "fitting identity differs from its manifest",
            ));
        }
        Ok(asset)
    }
    pub fn load_material(&self, id: &AssetId) -> AssetResult<NativeMaterial> {
        let location = self
            .manifest
            .assets
            .get(id)
            .filter(|a| a.kind == AssetKind::Material)
            .ok_or_else(|| AssetError::data(id, "required material is absent"))?;
        let material: NativeMaterial =
            serde_json::from_slice(&self.read_payload(&location.payloads[0])?)?;
        if material.id != *id {
            return Err(AssetError::data(
                id,
                "material identity differs from its manifest",
            ));
        }
        Ok(material)
    }
    pub fn model_compatibility(&self) -> AssetResult<Vec<ModelCompatibility>> {
        if self.kind("compatibility.json") == Some(PayloadKind::Compatibility) {
            Ok(serde_json::from_slice(
                &self.read_payload("compatibility.json")?,
            )?)
        } else {
            Ok(Vec::new())
        }
    }
    fn kind(&self, path: &str) -> Option<PayloadKind> {
        self.manifest
            .payloads
            .iter()
            .find(|e| e.path == path)
            .map(|p| p.kind)
    }

    fn validate_payloads(&self) -> AssetResult<()> {
        let mut models = BTreeMap::new();
        let mut rigs = BTreeMap::new();
        let mut foreign_ids = BTreeSet::new();
        for model in self.model_compatibility()? {
            if model.id.package() == self.manifest.id.as_str()
                || !self
                    .manifest
                    .dependencies
                    .keys()
                    .any(|id| id.as_str() == model.id.package())
                || self.manifest.model_digests.get(&model.id) != Some(&model.digest)
                || model.logical_vertices == 0
                || model.logical_vertices > self.limits.vertices
                || model.decision.trim().is_empty()
                || !foreign_ids.insert(model.id.clone())
            {
                return Err(AssetError::data(
                    model.id,
                    "invalid foreign model compatibility declaration",
                ));
            }
            models.insert(model.digest, model.logical_vertices);
        }
        for (id, location) in self
            .manifest
            .assets
            .iter()
            .filter(|(_, l)| l.kind == AssetKind::Model)
        {
            let model = self.load_model(id)?;
            if model.base.id != *id
                || self.manifest.model_digests.get(id) != Some(&model.base.digest)
                || self.catalog.models[id].digest != model.base.digest
            {
                return Err(AssetError::data(id, "model digest mismatch"));
            }
            let targets = self.packaged_targets(&model.base)?;
            let catalog = &self.catalog.models[id];
            if catalog.controls.len() != targets.controls.details.len()
                || catalog
                    .controls
                    .keys()
                    .any(|k| !targets.controls.details.contains_key(k))
            {
                return Err(AssetError::data(
                    id,
                    "control catalog and target program differ",
                ));
            }
            if !self.catalog.materials.contains(&catalog.default_material) {
                return Err(AssetError::data(id, "unresolved default material"));
            }
            if location
                .payloads
                .iter()
                .any(|p| self.kind(p) == Some(PayloadKind::Landmarks))
            {
                let path = location
                    .payloads
                    .iter()
                    .find(|p| self.kind(p) == Some(PayloadKind::Landmarks))
                    .unwrap();
                codec::rig::decode_landmarks(
                    &self.read_payload(path)?,
                    model.base.digest,
                    model.base.logical_positions.len(),
                    &self.limits,
                )?;
            }
            models.insert(model.base.digest, model.base.logical_positions.len());
        }
        for variant in ["in_place", "root_motion"] {
            let path = format!("rigs/{variant}.hbin");
            if self.kind(&path) == Some(PayloadKind::UalRig) {
                rigs.insert(variant, self.load_ual_rig(variant)?);
            }
        }
        let mut animation_ids = BTreeSet::new();
        for entry in &self.manifest.payloads {
            let bytes = self.read_payload(&entry.path)?;
            match entry.kind {
                PayloadKind::Geometry
                | PayloadKind::Targets
                | PayloadKind::Landmarks
                | PayloadKind::UalRig => {}
                PayloadKind::Attachment => {
                    let mut decoded = None;
                    let mut reason = "there is no model".to_string();
                    for (digest, vertices) in &models {
                        match codec::attachment::decode_attachment(
                            &bytes,
                            *digest,
                            *vertices,
                            &self.limits,
                        ) {
                            Ok(asset) => {
                                decoded = Some(asset);
                                break;
                            }
                            Err(error) => reason = error.message,
                        }
                    }
                    let attachment = decoded.ok_or_else(|| {
                        AssetError::data(
                            &entry.path,
                            format!("attachment is corrupt or has no compatible model: {reason}"),
                        )
                    })?;
                    let location = self.manifest.assets.get(&attachment.id).ok_or_else(|| {
                        AssetError::data(&attachment.id, "fitting identity is absent")
                    })?;
                    let valid = match location.kind {
                        AssetKind::Attachment => self
                            .catalog
                            .attachments
                            .get(&attachment.id)
                            .is_some_and(|data| {
                                data.compatibility.models.contains(&attachment.base_digest)
                                    && data.default_material == attachment.material
                                    && data.z_depth == attachment.z_depth
                            }),
                        AssetKind::Proxy => self
                            .catalog
                            .proxies
                            .get(&attachment.id)
                            .is_some_and(|data| data.models.contains(&attachment.base_digest)),
                        _ => false,
                    };
                    if !valid
                        || !location.payloads.contains(&entry.path)
                        || !location.dependencies.contains(&attachment.material)
                    {
                        return Err(AssetError::data(
                            &attachment.id,
                            "inconsistent attachment identity or material",
                        ));
                    }
                }
                PayloadKind::Animation => {
                    let variant = if entry.path.starts_with("animations/in_place/") {
                        "in_place"
                    } else if entry.path.starts_with("animations/root_motion/") {
                        "root_motion"
                    } else {
                        return Err(AssetError::data(&entry.path, "missing clip namespace"));
                    };
                    // The clips of a package without rigs meet their rig when they are used.
                    let rig = rigs.get(variant);
                    if rig.is_none() && !rigs.is_empty() {
                        return Err(AssetError::data(&entry.path, "missing source rig"));
                    }
                    let clip = codec::animation::decode_clip(&bytes, rig, &self.limits)?;
                    if clip.variant != variant
                        || !self.catalog.animations.contains_key(&clip.id)
                        || !animation_ids.insert(clip.id)
                    {
                        return Err(AssetError::data(
                            &entry.path,
                            "unknown, duplicate, or misnamespaced clip identity",
                        ));
                    }
                }
                PayloadKind::PoseSet => {
                    let set: ImportedPoseSet = serde_json::from_slice(&bytes)?;
                    let owner = self
                        .manifest
                        .assets
                        .iter()
                        .find(|(_, location)| {
                            location.kind == AssetKind::PoseSet
                                && location.payloads.contains(&entry.path)
                        })
                        .and_then(|(id, _)| self.catalog.pose_sets.get(id))
                        .ok_or_else(|| {
                            AssetError::data(&entry.path, "pose set has no catalog entry")
                        })?;
                    check_pose_set(owner, &set)
                        .map_err(|message| AssetError::data(&entry.path, message))?;
                }
                PayloadKind::PoseExpression => {
                    let expression: ImportedExpression = serde_json::from_slice(&bytes)?;
                    let valid = self
                        .manifest
                        .assets
                        .get(&expression.id)
                        .is_some_and(|location| {
                            location.kind == AssetKind::Expression
                                && location.payloads.contains(&entry.path)
                        });
                    if !valid || !self.catalog.expressions.contains_key(&expression.id) {
                        return Err(AssetError::data(
                            &entry.path,
                            "expression identity differs from the catalog",
                        ));
                    }
                }
                PayloadKind::Material => {
                    let material: NativeMaterial = serde_json::from_slice(&bytes)?;
                    if !self.catalog.materials.contains(&material.id)
                        || material
                            .color_srgba
                            .iter()
                            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                        || !material.roughness.is_finite()
                        || !(0.0..=1.0).contains(&material.roughness)
                        || !material.metallic.is_finite()
                        || !(0.0..=1.0).contains(&material.metallic)
                    {
                        return Err(AssetError::data(&entry.path, "invalid material"));
                    }
                    if material
                        .alpha_cutoff
                        .is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
                    {
                        return Err(AssetError::data(&entry.path, "invalid alpha cutoff"));
                    }
                    if material.garment.as_ref().is_some_and(|garment| {
                        !garment.is_valid()
                            || material.color_texture.is_none()
                            || material.normal_texture.is_none()
                    }) {
                        return Err(AssetError::data(&entry.path, "invalid garment material"));
                    }
                    for texture in material.textures() {
                        if self.kind(texture) != Some(PayloadKind::Texture) {
                            return Err(AssetError::data(&entry.path, "unresolved texture"));
                        }
                    }
                }
                PayloadKind::Texture => validate_png(&bytes, &self.limits)?,
                PayloadKind::Catalog => {}
                PayloadKind::Provenance => {
                    let p: Provenance = serde_json::from_slice(&bytes)?;
                    if p.inputs.is_empty()
                        || p.inputs.iter().any(|f| {
                            f.license.is_empty()
                                || f.license_evidence.is_empty()
                                || relative_path(&f.path).is_err()
                                || self.kind(&f.license_evidence) != Some(PayloadKind::Notice)
                        })
                    {
                        return Err(AssetError::data(
                            &entry.path,
                            "invalid or missing provenance/license evidence",
                        ));
                    }
                }
                PayloadKind::Report => {
                    let report: ImportReport = serde_json::from_slice(&bytes)?;
                    if !report.complete {
                        return Err(AssetError::data(&entry.path, "incomplete required import"));
                    }
                }
                PayloadKind::Notice => {
                    std::str::from_utf8(&bytes).map_err(|e| AssetError::data(&entry.path, e))?;
                }
                PayloadKind::Compatibility => {
                    if entry.path != "compatibility.json" {
                        return Err(AssetError::data(
                            &entry.path,
                            "compatibility payload must use its canonical path",
                        ));
                    }
                }
            }
        }
        if animation_ids.len() != self.catalog.animations.len()
            || animation_ids.len() > self.limits.clips
        {
            return Err(AssetError::data("animations", "clip coverage mismatch"));
        }
        if let (Some(a), Some(b)) = (rigs.get("in_place"), rigs.get("root_motion"))
            && a.joint_nodes
                .iter()
                .map(|i| &a.nodes[*i as usize].name)
                .collect::<Vec<_>>()
                != b.joint_nodes
                    .iter()
                    .map(|i| &b.nodes[*i as usize].name)
                    .collect::<Vec<_>>()
        {
            return Err(AssetError::data(
                "UAL rigs",
                "variants have different joint order",
            ));
        }
        for kind in [
            PayloadKind::Catalog,
            PayloadKind::Provenance,
            PayloadKind::Report,
            PayloadKind::Notice,
        ] {
            if !self
                .manifest
                .payloads
                .iter()
                .any(|p| p.kind == kind && p.required)
            {
                return Err(AssetError::data(
                    "manifest",
                    "missing required catalog, provenance, report, or notice",
                ));
            }
        }
        Ok(())
    }
}

/// Compare one pose-set payload with the catalog entry that owns it.
fn check_pose_set(
    entry: &human_core::catalog::PoseSetEntry,
    set: &ImportedPoseSet,
) -> Result<(), &'static str> {
    if set.basis != crate::data::POSE_BASIS_MODEL_DELTA {
        return Err("pose set rotation basis is not `model_delta`; import the package again");
    }
    if entry.rig != set.rig
        || !pose_ranges_match(&entry.body_units, &set.body)
        || !pose_ranges_match(&entry.face_units, &set.face)
    {
        return Err("pose set identity or ranges differ from the catalog");
    }
    let valid = |channel: &crate::data::ImportedPoseChannel| {
        let length = channel
            .rotation
            .iter()
            .map(|value| value * value)
            .sum::<f32>();
        !channel.bone.is_empty() && length.is_finite() && (length - 1.0).abs() <= 1e-3
    };
    if !set
        .body
        .iter()
        .chain(&set.face)
        .all(|unit| unit.positive.iter().chain(&unit.reverse).all(valid))
    {
        return Err("pose channel has no bone name or no unit rotation");
    }
    let channels = |units: &[ImportedPoseUnit], allowed: fn(&ImportedPoseChannel) -> bool| {
        units
            .iter()
            .all(|unit| unit.positive.iter().chain(&unit.reverse).all(allowed))
    };
    if !channels(&set.body, |channel| {
        channel.translation == [0.0; 3] && channel.scale == [1.0; 3]
    }) {
        return Err("a body unit moves or stretches a bone");
    }
    if !channels(&set.face, |channel| {
        channel.translation.iter().all(|way| way.abs() < 0.05)
            && channel.scale.iter().all(|size| (0.2..5.0).contains(size))
    }) {
        return Err("a face unit moves or stretches a bone too far");
    }
    Ok(())
}

fn pose_ranges_match(ranges: &BTreeMap<String, NumericRange>, units: &[ImportedPoseUnit]) -> bool {
    ranges.len() == units.len()
        && units.iter().all(|unit| {
            ranges.get(&unit.id).is_some_and(|range| {
                (range.min - unit.min as f64).abs() < 1e-6
                    && (range.max - unit.max as f64).abs() < 1e-6
                    && range.default == 0.0
            })
        })
}

/// CRC-32 of each byte value, as PNG defines it. One table step replaces eight bit steps.
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut value = 0;
    while value < 256 {
        let mut crc = value as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0xedb8_8320u32 & (0u32.wrapping_sub(crc & 1)));
            bit += 1;
        }
        table[value] = crc;
        value += 1;
    }
    table
};

pub fn validate_png(bytes: &[u8], limits: &PackageLimits) -> AssetResult<()> {
    if bytes.len() < 33
        || bytes.len() as u64 > limits.file_bytes
        || &bytes[..8] != b"\x89PNG\r\n\x1a\n"
        || &bytes[12..16] != b"IHDR"
    {
        return Err(AssetError::data(
            "texture",
            "expected bounded PNG with IHDR",
        ));
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    let channels = match bytes[25] {
        0 => 1u64,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(AssetError::data("PNG", "invalid color type")),
    };
    let depth = bytes[24];
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return Err(AssetError::data("PNG", "invalid bit depth"));
    }
    let pixel_bytes = (channels * u64::from(depth)).div_ceil(8).max(4);
    let decoded = u64::from(w)
        .checked_mul(u64::from(h))
        .and_then(|n| n.checked_mul(pixel_bytes));
    if w == 0
        || h == 0
        || w > limits.image_dimension
        || h > limits.image_dimension
        || decoded.is_none_or(|n| n > limits.decoded_bytes)
    {
        return Err(AssetError::limit("texture dimensions"));
    }
    let mut offset = 8usize;
    let mut image_data = false;
    let mut end = false;
    while offset < bytes.len() {
        if bytes.len() - offset < 12 {
            return Err(AssetError::data("PNG", "truncated chunk"));
        }
        let length = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let next = offset
            .checked_add(12)
            .and_then(|n| n.checked_add(length))
            .filter(|n| *n <= bytes.len())
            .ok_or_else(|| AssetError::data("PNG", "chunk exceeds file"))?;
        let tag = &bytes[offset + 4..offset + 8];
        let mut crc = 0xffff_ffffu32;
        for byte in &bytes[offset + 4..next - 4] {
            crc = (crc >> 8) ^ CRC_TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize];
        }
        if !crc != u32::from_be_bytes(bytes[next - 4..next].try_into().unwrap()) {
            return Err(AssetError::data("PNG", "chunk checksum mismatch"));
        }
        if offset == 8 && (tag != b"IHDR" || length != 13) {
            return Err(AssetError::data("PNG", "invalid first IHDR"));
        }
        if tag == b"IDAT" {
            image_data = true;
        }
        if tag == b"IEND" {
            if length != 0 || next != bytes.len() {
                return Err(AssetError::data("PNG", "invalid end chunk"));
            }
            end = true;
        }
        offset = next;
    }
    if !image_data || !end {
        return Err(AssetError::data("PNG", "missing image data or end"));
    }
    Ok(())
}

/// One catalog of all packages, with the sculpted modifiers of the models that the generator knows.
pub fn merge_catalogs(packages: &[ValidatedPackage]) -> AssetResult<HumanCatalog> {
    let mut result = HumanCatalog::default();
    macro_rules! merge {
        ($field:ident,$source:expr) => {
            for (id, value) in &$source.$field {
                if result.$field.insert(id.clone(), value.clone()).is_some() {
                    return Err(AssetError::data(id, "duplicate public catalog identity"));
                }
            }
        };
    }
    for package in packages {
        let source = &package.catalog;
        merge!(packages, source);
        merge!(models, source);
        merge!(attachments, source);
        merge!(proxies, source);
        merge!(rigs, source);
        merge!(pose_sets, source);
        merge!(expressions, source);
        merge!(animations, source);
        for id in &source.materials {
            if !result.materials.insert(id.clone()) {
                return Err(AssetError::data(id, "duplicate material identity"));
            }
        }
    }
    for (id, model) in &mut result.models {
        if sculpt::supports(id) {
            let face = sculpt::CONTROLS.iter().map(|c| (c.id, sculpt::spec()));
            let figure = figure::CONTROLS.iter().map(|c| (c.id, figure::spec()));
            let controls = face.chain(figure);
            model
                .controls
                .extend(controls.map(|(id, spec)| (id.to_owned(), spec)));
        }
    }
    for (id, entry) in &result.packages {
        for (dependency, revision) in &entry.dependencies {
            if result
                .packages
                .get(dependency)
                .is_none_or(|p| &p.revision != revision)
            {
                return Err(AssetError::data(
                    id,
                    format!("required package {dependency}@{revision} unavailable"),
                ));
            }
        }
    }
    for package in packages {
        for expected in package.model_compatibility()? {
            let owner = packages
                .iter()
                .find(|p| p.catalog.models.contains_key(&expected.id))
                .ok_or_else(|| {
                    AssetError::data(&expected.id, "compatible model dependency is absent")
                })?;
            let actual = owner.load_model(&expected.id)?;
            if actual.base.digest != expected.digest
                || actual.base.logical_positions.len() != expected.logical_vertices
            {
                return Err(AssetError::data(
                    &expected.id,
                    "foreign model compatibility differs from the selected base",
                ));
            }
        }
    }
    Ok(result)
}

/// Read a clip with the source rig that it moves. The rig is in the package of the clip, or in
/// the package of a rig that the catalog names for the clip.
pub fn load_clip_and_rig(
    packages: &[ValidatedPackage],
    id: &AssetId,
) -> AssetResult<(UalRig, ImportedClip)> {
    let owner = packages
        .iter()
        .find(|package| package.catalog.animations.contains_key(id))
        .ok_or_else(|| AssetError::data(id, "required animation package is absent"))?;
    let rigs = &owner.catalog.animations[id].rigs;
    let source = std::iter::once(owner)
        .chain(packages.iter().filter(|package| {
            rigs.iter()
                .any(|rig| package.catalog.rigs.contains_key(rig))
        }))
        .find(|package| package.has_source_rigs())
        .ok_or_else(|| AssetError::data(id, "no selected package has the rig of this clip"))?;
    let rig = source.load_ual_rig(owner.clip_variant(id)?)?;
    let clip = owner.load_clip_with_rig(id, &rig)?;
    Ok((rig, clip))
}

pub fn packages_for_recipe(
    root: &Path,
    recipe: &human_core::recipe::ValidatedRecipe,
    limits: &PackageLimits,
) -> AssetResult<Vec<ValidatedPackage>> {
    packages_from_source(&PackageSource::disk(root)?, recipe, limits)
}

/// Load exactly the revisions in the recipe. A host need not enumerate a directory.
pub fn packages_from_source(
    source: &PackageSource,
    recipe: &human_core::recipe::ValidatedRecipe,
    limits: &PackageLimits,
) -> AssetResult<Vec<ValidatedPackage>> {
    recipe
        .recipe()
        .packages
        .iter()
        .map(|pin| {
            let relative = format!("{}/{}/manifest.human.pack.json", pin.id, pin.revision);
            let package = ValidatedPackage::open_from(source, &relative, limits)?;
            if package.manifest.id != pin.id || package.manifest.revision != pin.revision {
                return Err(AssetError::data(
                    &relative,
                    "package identity differs from recipe lock",
                ));
            }
            Ok(package)
        })
        .collect()
}

#[cfg(feature = "source-import")]
pub(crate) struct PackageWriter {
    pub manifest: PackageManifest,
    root: PathBuf,
    output: PathBuf,
    limits: PackageLimits,
    done: bool,
}
#[cfg(feature = "source-import")]
impl PackageWriter {
    pub fn new(
        output: &Path,
        mut manifest: PackageManifest,
        limits: &PackageLimits,
        source_roots: &[PathBuf],
    ) -> AssetResult<Self> {
        if output.exists() {
            return Err(AssetError::data(
                output.display(),
                "immutable output already exists; choose a new revision or output directory",
            ));
        }
        let output = std::path::absolute(output)?;
        let mut ancestor = output.as_path();
        while !ancestor.exists() {
            ancestor = ancestor
                .parent()
                .ok_or_else(|| AssetError::data("output", "no existing parent"))?;
        }
        let mut canonical = ancestor.canonicalize()?;
        for component in output
            .strip_prefix(ancestor)
            .map_err(|e| AssetError::data("output", e))?
            .components()
        {
            match component {
                std::path::Component::Normal(part) => canonical.push(part),
                std::path::Component::ParentDir => {
                    canonical.pop();
                }
                std::path::Component::CurDir => {}
                _ => return Err(AssetError::data("output", "invalid destination")),
            }
        }
        if source_roots
            .iter()
            .any(|r| r.canonicalize().is_ok_and(|r| canonical.starts_with(r)))
        {
            return Err(AssetError::data(
                output.display(),
                "package output must be outside all source roots",
            ));
        }
        let parent = output
            .parent()
            .ok_or_else(|| AssetError::data("output", "missing output parent"))?;
        fs::create_dir_all(parent)?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| AssetError::data("clock", e))?
            .as_nanos();
        let root = parent.join(format!(".human-import-{}-{nonce}", std::process::id()));
        fs::create_dir(&root)?;
        manifest.format_major = FORMAT_MAJOR;
        manifest.payloads.clear();
        Ok(Self {
            manifest,
            root,
            output,
            limits: limits.clone(),
            done: false,
        })
    }
    /// Writes a payload. A binary payload goes in a Zstandard frame.
    pub fn write(&mut self, path: &str, kind: PayloadKind, bytes: &[u8]) -> AssetResult<()> {
        let packed;
        let bytes = if kind.is_binary() {
            packed = codec::pack(bytes)?;
            packed.as_slice()
        } else {
            bytes
        };
        let relative = relative_path(path)?;
        if bytes.len() as u64 > self.limits.file_bytes
            || self.manifest.payloads.len() >= self.limits.files
            || self.manifest.payloads.iter().any(|p| p.path == path)
        {
            return Err(AssetError::limit(path));
        }
        let destination = self.root.join(relative);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::write(&destination, bytes)?;
        self.manifest.payloads.push(PayloadEntry {
            path: path.into(),
            kind,
            bytes: bytes.len() as u64,
            digest: ContentDigest::of(bytes),
            required: true,
        });
        Ok(())
    }
    pub fn write_json(
        &mut self,
        path: &str,
        kind: PayloadKind,
        value: &impl Serialize,
    ) -> AssetResult<()> {
        self.write(path, kind, &serde_json::to_vec_pretty(value)?)
    }
    pub fn finish(
        mut self,
        catalog: &HumanCatalog,
        provenance: &Provenance,
        report: &ImportReport,
    ) -> AssetResult<ValidatedPackage> {
        self.write_json("catalog.json", PayloadKind::Catalog, catalog)?;
        self.write_json("provenance.json", PayloadKind::Provenance, provenance)?;
        self.write_json("import-report.json", PayloadKind::Report, report)?;
        self.manifest.payloads.sort_by(|a, b| a.path.cmp(&b.path));
        self.manifest.content_digest = self.manifest.calculate_digest()?;
        fs::write(
            self.root.join("manifest.human.pack.json"),
            serde_json::to_vec_pretty(&self.manifest)?,
        )?;
        ValidatedPackage::open(&self.root.join("manifest.human.pack.json"), &self.limits)?;
        if self.output.exists() {
            return Err(AssetError::data(
                self.output.display(),
                "output appeared during import",
            ));
        }
        fs::rename(&self.root, &self.output)?;
        self.done = true;
        ValidatedPackage::open(&self.output.join("manifest.human.pack.json"), &self.limits)
    }
}
#[cfg(feature = "source-import")]
impl Drop for PackageWriter {
    fn drop(&mut self) {
        if !self.done {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{ImportedPoseChannel, POSE_BASIS_MODEL_DELTA};
    use human_core::catalog::PoseSetEntry;

    /// One gray pixel. The chunk checksums come from the bit-by-bit definition.
    fn small_png() -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |tag: &[u8; 4], data: &[u8]| {
            bytes.extend((data.len() as u32).to_be_bytes());
            let start = bytes.len();
            bytes.extend(tag);
            bytes.extend(data);
            let mut crc = 0xffff_ffffu32;
            for byte in &bytes[start..] {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = if crc & 1 == 1 {
                        (crc >> 1) ^ 0xedb8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            bytes.extend((!crc).to_be_bytes());
        };
        chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
        chunk(
            b"IDAT",
            &[
                0x78, 0x01, 0x63, 0x60, 0x60, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01,
            ],
        );
        chunk(b"IEND", &[]);
        bytes
    }

    #[test]
    fn png_validation_accepts_correct_checksums_and_finds_each_changed_byte() {
        let limits = PackageLimits::default();
        let png = small_png();
        validate_png(&png, &limits).unwrap();
        // Every byte after the signature is in a length, a tag, data, or a checksum.
        for index in 8..png.len() {
            let mut damaged = png.clone();
            damaged[index] ^= 0x10;
            assert!(validate_png(&damaged, &limits).is_err(), "byte {index}");
        }
    }

    fn range() -> NumericRange {
        NumericRange {
            min: -1.0,
            max: 1.0,
            default: 0.0,
        }
    }

    fn unit(id: &str, rotation: [f32; 4]) -> ImportedPoseUnit {
        ImportedPoseUnit {
            id: id.into(),
            group: "test".into(),
            min: -1.0,
            max: 1.0,
            positive: vec![ImportedPoseChannel {
                bone: "jaw".into(),
                rotation,
                translation: [0.0; 3],
                scale: [1.0; 3],
            }],
            reverse: Vec::new(),
            translation: None,
        }
    }

    fn entry(rig: &str, body: &str) -> PoseSetEntry {
        PoseSetEntry {
            rig: rig.parse().unwrap(),
            models: Default::default(),
            body_units: BTreeMap::from([(body.to_string(), range())]),
            face_units: BTreeMap::new(),
        }
    }

    fn set(rig: &str, body: &str) -> ImportedPoseSet {
        ImportedPoseSet {
            rig: rig.parse().unwrap(),
            model: "test.core/models/base".parse().unwrap(),
            basis: POSE_BASIS_MODEL_DELTA.into(),
            body: vec![unit(body, [0.0, 0.0, 0.0, 1.0])],
            face: Vec::new(),
        }
    }

    #[test]
    fn a_pose_set_must_match_its_own_catalog_entry() {
        let rig = "test.core/rigs/a";
        assert!(check_pose_set(&entry(rig, "Bend"), &set(rig, "Bend")).is_ok());
        // Another entry of the same package is not sufficient.
        assert!(check_pose_set(&entry("test.core/rigs/b", "Bend"), &set(rig, "Bend")).is_err());
        assert!(check_pose_set(&entry(rig, "Turn"), &set(rig, "Bend")).is_err());
    }

    #[test]
    fn a_pose_set_from_an_older_importer_is_rejected() {
        let rig = "test.core/rigs/a";
        let mut old = set(rig, "Bend");
        old.basis = String::new();
        let message = check_pose_set(&entry(rig, "Bend"), &old).unwrap_err();
        assert!(message.contains("import the package again"));
        // The payload field is optional in JSON, so an old file reaches this check.
        let parsed: ImportedPoseSet = serde_json::from_str(
            r#"{"rig":"test.core/rigs/a","model":"test.core/models/base","body":[],"face":[]}"#,
        )
        .unwrap();
        assert_eq!(parsed.basis, "");
    }

    #[test]
    fn a_pose_channel_needs_a_bone_name_and_a_unit_rotation() {
        let rig = "test.core/rigs/a";
        let mut zero = set(rig, "Bend");
        zero.body[0].positive[0].rotation = [0.0; 4];
        assert!(check_pose_set(&entry(rig, "Bend"), &zero).is_err());
        let mut unnamed = set(rig, "Bend");
        unnamed.body[0].positive[0].bone.clear();
        assert!(check_pose_set(&entry(rig, "Bend"), &unnamed).is_err());
        let mut invalid = set(rig, "Bend");
        invalid.body[0].positive[0].rotation[0] = f32::NAN;
        assert!(check_pose_set(&entry(rig, "Bend"), &invalid).is_err());
    }

    #[test]
    fn only_a_face_unit_moves_a_bone_and_not_out_of_the_face() {
        let rig = "test.core/rigs/a";
        let mut moved = set(rig, "Bend");
        moved.body[0].positive[0].translation = [0.0, 0.002, 0.0];
        assert!(check_pose_set(&entry(rig, "Bend"), &moved).is_err());
        let mut entry = entry(rig, "Bend");
        entry.face_units = BTreeMap::from([("Lift".to_string(), range())]);
        let mut set = set(rig, "Bend");
        set.face = vec![unit("Lift", [0.0, 0.0, 0.0, 1.0])];
        for (way, size, valid) in [
            (0.002, 1.1, true),
            (0.2, 1.0, false),
            (f32::NAN, 1.0, false),
            (0.0, 0.0, false),
        ] {
            set.face[0].positive[0].translation = [0.0, way, 0.0];
            set.face[0].positive[0].scale = [1.0, size, 1.0];
            assert_eq!(check_pose_set(&entry, &set).is_ok(), valid, "{way} {size}");
        }
    }
}

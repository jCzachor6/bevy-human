use crate::{
    AssetError, AssetResult, PackageLimits,
    data::{Provenance, SourceFile},
    path::{inside, read_bounded, relative_path},
};
use human_core::{AssetId, ContentDigest, PackageId};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputPath {
    pub root: String,
    pub path: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRoot {
    pub id: String,
    pub path: PathBuf,
    pub license: String,
    pub license_evidence: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentSelection {
    pub input: InputPath,
    pub material_id: AssetId,
    #[serde(default)]
    pub asset_id: Option<AssetId>,
    #[serde(default)]
    pub slot: Option<human_core::recipe::AttachmentSlot>,
    #[serde(default)]
    pub proxy: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoseSetSelection {
    pub asset_id: AssetId,
    pub rig: AssetId,
    pub body: InputPath,
    pub face: InputPath,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeExpressionSelection {
    pub asset_id: AssetId,
    pub name: String,
    pub description: String,
    pub units: BTreeMap<String, f32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportManifest {
    pub package_id: PackageId,
    pub package_revision: String,
    pub source_revision: Option<String>,
    pub base: String,
    pub roots: Vec<ImportRoot>,
    pub base_obj: InputPath,
    pub base_metadata: InputPath,
    pub geometry_metadata: InputPath,
    pub target_roots: Vec<InputPath>,
    pub skeleton: InputPath,
    pub weights: InputPath,
    pub skin_material: InputPath,
    /// Helper groups that the import leaves out, with their polygons and vertices.
    #[serde(default)]
    pub remove_groups: Vec<String>,
    pub attachments: Vec<AttachmentSelection>,
    #[serde(default)]
    pub pose_set: Option<PoseSetSelection>,
    #[serde(default)]
    pub native_expressions: Vec<NativeExpressionSelection>,
    pub expected_hashes: BTreeMap<String, String>,
}
impl ImportManifest {
    /// Text of the hm08 selection that this crate contains.
    pub const HM08_JSON: &str = include_str!("../../import/makehuman-hm08.json");
    pub fn hm08() -> AssetResult<Self> {
        Ok(serde_json::from_str(Self::HM08_JSON)?)
    }
}

pub(super) struct SourceContext {
    pub roots: BTreeMap<String, (PathBuf, ImportRoot)>,
    pub limits: PackageLimits,
    pub provenance: Provenance,
    pub notices: BTreeMap<String, Vec<u8>>,
    expected: BTreeMap<String, String>,
}
impl SourceContext {
    pub fn new(
        source: &Path,
        manifest: &ImportManifest,
        limits: &PackageLimits,
    ) -> AssetResult<Self> {
        if manifest.roots.is_empty() || manifest.roots.len() > 16 {
            return Err(AssetError::limit("source roots"));
        }
        let mut roots = BTreeMap::new();
        for root in &manifest.roots {
            PackageId::new(&root.id)?;
            if root.license.is_empty() {
                return Err(AssetError::data(&root.id, "missing license selection"));
            }
            let path = if root.path.is_absolute() {
                root.path.clone()
            } else {
                source.join(&root.path)
            }
            .canonicalize()?;
            if !path.is_dir()
                || roots
                    .insert(root.id.clone(), (path, root.clone()))
                    .is_some()
            {
                return Err(AssetError::data(
                    &root.id,
                    "invalid or duplicate source root",
                ));
            }
        }
        let mut context = Self {
            roots,
            limits: limits.clone(),
            provenance: Provenance {
                importer: format!("human_assets {}", env!("CARGO_PKG_VERSION")),
                source_revision: manifest.source_revision.clone(),
                inputs: Vec::new(),
                coordinate_policy:
                    "meters, RH +Y up, +Z human forward; hm08 factor 0.1; OBJ UV v = 1-v once"
                        .into(),
            },
            notices: BTreeMap::new(),
            expected: manifest.expected_hashes.clone(),
        };
        for root in &manifest.roots {
            let bytes = context.read(&InputPath {
                root: root.id.clone(),
                path: root.license_evidence.clone(),
            })?;
            context
                .notices
                .insert(format!("notices/{}.txt", root.id), bytes);
        }
        Ok(context)
    }
    pub fn read(&mut self, input: &InputPath) -> AssetResult<Vec<u8>> {
        let (root, definition) = self
            .roots
            .get(&input.root)
            .ok_or_else(|| AssetError::data(&input.root, "unknown source root"))?;
        let bytes = read_bounded(&inside(root, &input.path)?, self.limits.file_bytes)?;
        let digest = ContentDigest::of(&bytes);
        let key = format!("{}/{}", input.root, input.path);
        if self
            .expected
            .get(&key)
            .is_some_and(|expected| expected != &digest.to_string())
        {
            return Err(AssetError::new(
                "HUMAN_SOURCE_IDENTITY",
                key,
                "source hash differs from the selected input manifest",
            ));
        }
        if let Some(previous) = self
            .provenance
            .inputs
            .iter()
            .find(|f| f.root == input.root && f.path == input.path)
        {
            if previous.digest != digest {
                return Err(AssetError::new(
                    "HUMAN_SOURCE_IDENTITY",
                    key,
                    "source changed during import",
                ));
            }
        } else {
            self.provenance.inputs.push(SourceFile {
                root: input.root.clone(),
                path: input.path.clone(),
                bytes: bytes.len() as u64,
                digest,
                license: definition.license.clone(),
                license_evidence: format!("notices/{}.txt", input.root),
            });
        }
        if self.provenance.inputs.len() > self.limits.files {
            return Err(AssetError::limit("source file manifest"));
        }
        Ok(bytes)
    }
    pub fn json<T: serde::de::DeserializeOwned>(&mut self, input: &InputPath) -> AssetResult<T> {
        let bytes = self.read(input)?;
        if bytes.len() as u64 > self.limits.json_bytes {
            return Err(AssetError::limit(&input.path));
        }
        serde_json::from_slice(&bytes).map_err(|e| AssetError::data(&input.path, e))
    }
    pub fn directory_files(
        &self,
        input: &InputPath,
        extension: &str,
    ) -> AssetResult<Vec<InputPath>> {
        let root = &self
            .roots
            .get(&input.root)
            .ok_or_else(|| AssetError::data(&input.root, "unknown source root"))?
            .0;
        relative_path(&input.path)?;
        let directory = root.join(&input.path).canonicalize()?;
        if !directory.starts_with(root) {
            return Err(AssetError::data(
                &input.path,
                "source directory leaves its root",
            ));
        }
        let mut pending = vec![directory];
        let mut files = Vec::new();
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory)? {
                let entry = entry?;
                let file_type = entry.file_type()?;
                if file_type.is_symlink() {
                    return Err(AssetError::data(
                        entry.path().display(),
                        "symlinks are not allowed in source target trees",
                    ));
                }
                if file_type.is_dir() {
                    pending.push(entry.path());
                } else if file_type.is_file()
                    && entry.path().extension().is_some_and(|s| s == extension)
                {
                    files.push(InputPath {
                        root: input.root.clone(),
                        path: entry
                            .path()
                            .strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    });
                }
                if files.len() + pending.len() > self.limits.files {
                    return Err(AssetError::limit("source inventory"));
                }
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }
    pub fn optional_file(&self, input: &InputPath) -> AssetResult<bool> {
        let root = &self
            .roots
            .get(&input.root)
            .ok_or_else(|| AssetError::data(&input.root, "unknown root"))?
            .0;
        relative_path(&input.path)?;
        Ok(root.join(&input.path).exists())
    }
    pub fn dependency(&self, input: &InputPath, path: &str) -> AssetResult<InputPath> {
        let root = &self
            .roots
            .get(&input.root)
            .ok_or_else(|| AssetError::data(&input.root, "unknown root"))?
            .0;
        Ok(InputPath {
            root: input.root.clone(),
            path: crate::path::source_dependency(root, &input.path, path)?,
        })
    }
}

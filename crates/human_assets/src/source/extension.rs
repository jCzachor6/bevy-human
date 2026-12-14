//! Explicit fitting assets for a pinned, separately imported logical base.
use super::{
    attachment,
    context::{AttachmentSelection, ImportManifest, ImportRoot, InputPath, SourceContext},
};
use crate::{AssetError, AssetResult, PackageLimits, ValidatedPackage, codec, data::*, package::*};
use human_core::{AssetId, ContentDigest, PackageId, catalog::*};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialSelection {
    pub input: InputPath,
    pub id: AssetId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionManifest {
    pub package_id: PackageId,
    pub package_revision: String,
    pub base_model: AssetId,
    pub base_digest: ContentDigest,
    pub compatibility_decision: String,
    pub source_revision: Option<String>,
    pub roots: Vec<ImportRoot>,
    pub expected_hashes: BTreeMap<String, String>,
    pub attachments: Vec<AttachmentSelection>,
    pub materials: Vec<MaterialSelection>,
}

impl ExtensionManifest {
    /// Text of the system wardrobe selection for hm08 that this crate contains.
    pub const SYSTEM_WARDROBE_JSON: &str = include_str!("../../import/wardrobe-hm08.json");
    pub fn system_wardrobe() -> crate::AssetResult<Self> {
        Ok(serde_json::from_str(Self::SYSTEM_WARDROBE_JSON)?)
    }
}

pub fn import_extension(
    source: &Path,
    output: &Path,
    selection: &ExtensionManifest,
    base_package: &ValidatedPackage,
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    let base = base_package.load_model(&selection.base_model)?;
    if base.base.digest != selection.base_digest
        || selection.compatibility_decision.trim().is_empty()
        || selection.attachments.len() + selection.materials.len() > limits.files
        || selection.package_id == base_package.manifest.id
    {
        return Err(AssetError::data(
            "extension manifest",
            "base identity or selection is invalid",
        ));
    }
    let mut manifest = ImportManifest::hm08()?;
    manifest.package_id = selection.package_id.clone();
    manifest.package_revision = selection.package_revision.clone();
    manifest.roots = selection.roots.clone();
    manifest.source_revision = selection.source_revision.clone();
    manifest.expected_hashes = selection.expected_hashes.clone();
    let mut context = SourceContext::new(source, &manifest, limits)?;
    let roots = context
        .roots
        .values()
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    let header = PackageManifest {
        id: selection.package_id.clone(),
        revision: selection.package_revision.clone(),
        format_major: crate::package::FORMAT_MAJOR,
        generation_profile: "human-default".into(),
        content_digest: ContentDigest([0; 32]),
        dependencies: BTreeMap::from([(
            base_package.manifest.id.clone(),
            base_package.manifest.revision.clone(),
        )]),
        model_digests: BTreeMap::from([(selection.base_model.clone(), base.base.digest)]),
        assets: BTreeMap::new(),
        payloads: Vec::new(),
    };
    let mut writer = PackageWriter::new(output, header, limits, &roots)?;
    // Fitting files use source vertex IDs. The base records the helper groups it left out.
    let map = super::remove::VertexMap::of_model(&base)?;
    let mut catalog = HumanCatalog::default();
    let mut report = ImportReport {
        complete: true,
        ..Default::default()
    };
    let mut materials = selection.materials.clone();
    for (index, selected) in selection.attachments.iter().enumerate() {
        if selected
            .asset_id
            .as_ref()
            .is_none_or(|id| id.package() != selection.package_id.as_str())
            || (!selected.proxy && selected.slot.is_none())
            || (selected.proxy && selected.slot.is_some())
        {
            return Err(AssetError::data(
                &selected.input.path,
                "extension needs an explicit ID and exactly one fitting role",
            ));
        }
        let (asset, material_input) = attachment::import_attachment(
            &mut context,
            selected,
            &manifest,
            base.base.digest,
            &map,
            &mut report,
        )?;
        let path = format!("attachments/{index}.hbin");
        writer.write(
            &path,
            PayloadKind::Attachment,
            &codec::attachment::encode_attachment(&asset)?,
        )?;
        if writer
            .manifest
            .assets
            .insert(
                asset.id.clone(),
                AssetLocation {
                    kind: if selected.proxy {
                        AssetKind::Proxy
                    } else {
                        AssetKind::Attachment
                    },
                    payloads: vec![path],
                    dependencies: vec![selection.base_model.clone(), asset.material.clone()],
                },
            )
            .is_some()
        {
            return Err(AssetError::data(&asset.id, "duplicate selected fitting ID"));
        }
        let compatibility = CompatibleAsset {
            models: BTreeSet::from([base.base.digest]),
        };
        if selected.proxy {
            catalog.proxies.insert(asset.id.clone(), compatibility);
        } else {
            catalog.attachments.insert(
                asset.id.clone(),
                AttachmentEntry {
                    compatibility,
                    slots: BTreeSet::from([selected.slot.expect("checked")]),
                    default_material: asset.material.clone(),
                    z_depth: asset.z_depth,
                },
            );
        }
        if let Some(input) = material_input {
            if asset.material.package() != selection.package_id.as_str() {
                return Err(AssetError::data(
                    asset.material,
                    "source material must use the extension namespace",
                ));
            }
            if !materials.iter().any(|m| m.id == asset.material) {
                materials.push(MaterialSelection {
                    input,
                    id: asset.material,
                });
            }
        } else if !base_package.catalog.materials.contains(&asset.material) {
            return Err(AssetError::data(
                &asset.material,
                "proxy default material is absent from the base package",
            ));
        }
        report
            .counts
            .insert(format!("{}_vertices", asset.id), asset.references.len());
    }
    for (index, selected) in materials.iter().enumerate() {
        if selected.id.package() != selection.package_id.as_str()
            || !catalog.materials.insert(selected.id.clone())
        {
            return Err(AssetError::data(
                &selected.id,
                "invalid or duplicate material ID",
            ));
        }
        let material = attachment::import_material(
            &mut context,
            &selected.input,
            selected.id.clone(),
            &mut writer,
            &mut report,
            attachment::MaterialProfile::Standard,
        )?;
        let path = format!("materials/{index}.json");
        writer.write_json(&path, PayloadKind::Material, &material)?;
        writer.manifest.assets.insert(
            selected.id.clone(),
            AssetLocation {
                kind: AssetKind::Material,
                payloads: vec![path],
                dependencies: Vec::new(),
            },
        );
    }
    writer.write_json(
        "compatibility.json",
        PayloadKind::Compatibility,
        &vec![ModelCompatibility {
            id: selection.base_model.clone(),
            digest: base.base.digest,
            logical_vertices: base.base.logical_positions.len(),
            decision: selection.compatibility_decision.clone(),
        }],
    )?;
    for (path, bytes) in &context.notices {
        writer.write(path, PayloadKind::Notice, bytes)?;
    }
    context
        .provenance
        .inputs
        .sort_by(|a, b| (&a.root, &a.path).cmp(&(&b.root, &b.path)));
    report.counts.extend([
        ("attachments".into(), catalog.attachments.len()),
        ("proxies".into(), catalog.proxies.len()),
        ("materials".into(), catalog.materials.len()),
        ("source_files".into(), context.provenance.inputs.len()),
    ]);
    report.imported.push("Explicit external fitting assets, full affine bindings, scale references, masks, materials, and checked PNG dependencies; original logical base remains in the pinned MakeHuman II package.".into());
    report.unsupported.push("Legacy shaders, subsurface models, displacement and implicit source runtime behavior are excluded. Material approximations are listed per asset. Skin weights and animation are S6/S7.".into());
    writer.finish(&catalog, &context.provenance, &report)
}

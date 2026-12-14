//! Rewrite of a checked package in the package format of this release, under a new revision.
//! A later change of the format uses this rewrite: it needs no source files.
use crate::{
    AssetError, AssetResult, PackageLimits, ValidatedPackage, codec,
    data::{ImportReport, Provenance, UalRig},
    package::{AssetKind, FORMAT_MAJOR, PackageWriter, PayloadKind},
};
use human_core::{ContentDigest, PackageId};
use std::{collections::BTreeMap, path::Path};

/// Decodes each binary payload of `package` and encodes it again with the encoders of this
/// release. The other payloads keep their bytes. The result is `revision` at `output`.
/// `locks` gives new revisions to locked packages, for example after a rewrite of a base.
pub fn repack(
    package: &ValidatedPackage,
    output: &Path,
    revision: &str,
    locks: &BTreeMap<PackageId, String>,
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    let mut header = package.manifest.clone();
    if header.revision == revision {
        return Err(AssetError::data(revision, "a rewrite needs a new revision"));
    }
    header.revision = revision.into();
    for (id, locked) in locks {
        let slot = header
            .dependencies
            .get_mut(id)
            .ok_or_else(|| AssetError::data(id, "the package does not lock this package"))?;
        *slot = locked.clone();
    }

    // The decode context of the binary payloads: the model that owns each target and
    // landmark payload, the bases of the attachments, and the rigs of the clips.
    let mut owners = BTreeMap::new();
    let mut bases: Vec<(ContentDigest, usize)> = package
        .model_compatibility()?
        .into_iter()
        .map(|model| (model.digest, model.logical_vertices))
        .collect();
    for (id, location) in &package.manifest.assets {
        if location.kind == AssetKind::Model {
            let model = package.load_model(id)?;
            let base = (model.base.digest, model.base.logical_positions.len());
            for path in &location.payloads[1..] {
                owners.insert(path.as_str(), base);
            }
            bases.push(base);
        }
    }
    let mut rigs: BTreeMap<&str, UalRig> = BTreeMap::new();
    for variant in ["in_place", "root_motion"] {
        if package
            .manifest
            .payloads
            .iter()
            .any(|entry| entry.path == format!("rigs/{variant}.hbin"))
        {
            rigs.insert(variant, package.load_ual_rig(variant)?);
        }
    }
    let owner = |path: &str| {
        owners
            .get(path)
            .copied()
            .ok_or_else(|| AssetError::data(path, "the payload has no model"))
    };

    let mut writer = PackageWriter::new(output, header, limits, &[package.root().to_path_buf()])?;
    for entry in &package.manifest.payloads {
        // The writer makes the catalog, the provenance, and the report itself.
        if matches!(
            entry.kind,
            PayloadKind::Catalog | PayloadKind::Provenance | PayloadKind::Report
        ) {
            continue;
        }
        let bytes = package.read_payload(&entry.path)?;
        let bytes = match entry.kind {
            PayloadKind::Geometry => {
                codec::model::encode_model(&codec::model::decode_model(&bytes, limits)?)?
            }
            PayloadKind::Targets => {
                let (digest, vertices) = owner(&entry.path)?;
                codec::targets::encode_targets(&codec::targets::decode_targets(
                    &bytes, digest, vertices, limits,
                )?)?
            }
            PayloadKind::Landmarks => {
                let (digest, vertices) = owner(&entry.path)?;
                codec::rig::encode_landmarks(&codec::rig::decode_landmarks(
                    &bytes, digest, vertices, limits,
                )?)?
            }
            PayloadKind::Attachment => {
                let asset = bases
                    .iter()
                    .find_map(|(digest, vertices)| {
                        codec::attachment::decode_attachment(&bytes, *digest, *vertices, limits)
                            .ok()
                    })
                    .ok_or_else(|| {
                        AssetError::data(&entry.path, "the attachment fits no known base")
                    })?;
                codec::attachment::encode_attachment(&asset)?
            }
            PayloadKind::UalRig => {
                codec::rig::encode_ual_rig(&codec::rig::decode_ual_rig(&bytes, limits)?)?
            }
            PayloadKind::Animation => {
                let variant = ["in_place", "root_motion"]
                    .into_iter()
                    .find(|variant| entry.path.starts_with(&format!("animations/{variant}/")))
                    .ok_or_else(|| AssetError::data(&entry.path, "missing clip namespace"))?;
                let rig = rigs
                    .get(variant)
                    .ok_or_else(|| AssetError::data(&entry.path, "the clip has no rig"))?;
                codec::animation::encode_clip(&codec::animation::decode_clip(&bytes, rig, limits)?)?
            }
            _ => bytes,
        };
        writer.write(&entry.path, entry.kind, &bytes)?;
    }
    let mut catalog = package.catalog.clone();
    catalog.packages.clear();
    let provenance: Provenance = serde_json::from_slice(&package.read_payload("provenance.json")?)?;
    let mut report: ImportReport =
        serde_json::from_slice(&package.read_payload("import-report.json")?)?;
    report.diagnostics.push(format!(
        "Rewritten from revision {} in package format {FORMAT_MAJOR}.",
        package.manifest.revision
    ));
    writer.finish(&catalog, &provenance, &report)
}

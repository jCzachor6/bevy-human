//! A package of clips for the rig of another package.
use crate::{
    AssetError, AssetResult, PackageLimits, ValidatedPackage, codec,
    data::{AnimationTrack, ImportReport, ImportedClip, Provenance, SourceFile, TrackProperty},
    package::{
        AssetKind, AssetLocation, FORMAT_MAJOR, PackageManifest, PackageWriter, PayloadKind,
    },
};
use human_core::{
    AssetId, ContentDigest, PackageId,
    animation::{SourceClip, SourceTrackProperty},
    catalog::{HumanCatalog, PoseAssetEntry},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The identity and the origin of a package of clips.
pub struct MotionHeader {
    pub id: PackageId,
    pub revision: String,
    /// The license of the clips, and its text for the notices of the package.
    pub license: String,
    pub notice: String,
    /// The files that the clips were written in: a path and the bytes.
    pub sources: Vec<(String, Vec<u8>)>,
}

/// Write clips that move the canonical joints of the one rig of `rig_package`. The package locks
/// that package and has no rig of its own.
pub fn write_motions(
    output: &Path,
    header: &MotionHeader,
    rig_package: &ValidatedPackage,
    clips: &[SourceClip],
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    let mut rigs = rig_package.catalog.rigs.keys();
    let (Some(rig_id), None) = (rigs.next(), rigs.next()) else {
        return Err(AssetError::data(
            &rig_package.manifest.id,
            "a package with one rig is needed",
        ));
    };
    let mut writer = PackageWriter::new(
        output,
        PackageManifest {
            id: header.id.clone(),
            revision: header.revision.clone(),
            format_major: FORMAT_MAJOR,
            generation_profile: "human-default".into(),
            content_digest: ContentDigest([0; 32]),
            dependencies: BTreeMap::from([(
                rig_package.manifest.id.clone(),
                rig_package.manifest.revision.clone(),
            )]),
            model_digests: rig_package.manifest.model_digests.clone(),
            assets: BTreeMap::new(),
            payloads: Vec::new(),
        },
        limits,
        &[rig_package.root().to_path_buf()],
    )?;
    let notice = "notices/license.txt";
    writer.write(notice, PayloadKind::Notice, header.notice.as_bytes())?;
    let mut catalog = HumanCatalog::default();
    let mut keys = 0;
    for clip in clips {
        let variant = clip.variant.as_str();
        let rig = rig_package.load_ual_rig(variant)?;
        let imported = ImportedClip {
            id: clip.id.clone(),
            source_name: clip.source_name.clone(),
            variant: variant.into(),
            source_digest: rig.source_digest,
            duration: clip.duration,
            tracks: clip
                .tracks
                .iter()
                .map(|track| AnimationTrack {
                    node: rig.joint_nodes[track.joint],
                    property: match track.property {
                        SourceTrackProperty::Translation => TrackProperty::Translation,
                        SourceTrackProperty::Rotation => TrackProperty::Rotation,
                        SourceTrackProperty::Scale => TrackProperty::Scale,
                    },
                    times: track.times.clone(),
                    values: track.values.clone(),
                })
                .collect(),
            holds: clip.holds.clone(),
        };
        codec::animation::validate_clip(&imported, Some(&rig), limits)?;
        let expected = format!("{}/animations/{variant}/{}", header.id, clip.source_name);
        if clip.id != AssetId::new(expected)? {
            return Err(AssetError::data(&clip.id, "the clip has another namespace"));
        }
        keys += imported.tracks.iter().map(|t| t.times.len()).sum::<usize>();
        let path = format!("animations/{variant}/{}.hbin", clip.source_name);
        writer.write(
            &path,
            PayloadKind::Animation,
            &codec::animation::encode_clip(&imported)?,
        )?;
        writer.manifest.assets.insert(
            clip.id.clone(),
            AssetLocation {
                kind: AssetKind::Animation,
                payloads: vec![path],
                dependencies: vec![rig_id.clone()],
            },
        );
        catalog.animations.insert(
            clip.id.clone(),
            PoseAssetEntry {
                rigs: BTreeSet::from([rig_id.clone()]),
            },
        );
    }
    let provenance = Provenance {
        importer: format!("human_assets {}", env!("CARGO_PKG_VERSION")),
        source_revision: None,
        coordinate_policy: "meters on the rest skeleton of the rig".into(),
        inputs: header
            .sources
            .iter()
            .map(|(path, bytes)| SourceFile {
                root: "generator".into(),
                path: path.clone(),
                bytes: bytes.len() as u64,
                digest: ContentDigest::of(bytes),
                license: header.license.clone(),
                license_evidence: notice.into(),
            })
            .collect(),
    };
    let report = ImportReport {
        complete: true,
        counts: BTreeMap::from([("clips".into(), clips.len()), ("sample_keys".into(), keys)]),
        imported: vec!["Clips that the generator of this project wrote as poses.".into()],
        ..ImportReport::default()
    };
    writer.finish(&catalog, &provenance, &report)
}

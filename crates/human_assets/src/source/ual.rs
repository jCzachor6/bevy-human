use crate::{
    AssetError, AssetResult, PackageLimits, ValidatedPackage, codec,
    data::*,
    package::{AssetKind, AssetLocation, PackageManifest, PackageWriter, PayloadKind},
    path::{inside, read_bounded},
};
use gltf::animation::{Interpolation, util::ReadOutputs};
use human_core::{
    AssetId, ContentDigest, PackageId,
    catalog::{CompatibleAsset, HumanCatalog, PoseAssetEntry, RigEntry},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UalInput {
    pub variant: String,
    pub path: String,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UalImportManifest {
    pub package_id: PackageId,
    pub package_revision: String,
    pub license: String,
    pub license_evidence: String,
    pub dependencies: BTreeMap<PackageId, String>,
    pub compatible_models: BTreeMap<AssetId, ContentDigest>,
    pub joint_names: Vec<String>,
    pub joint_parents: Vec<Option<String>>,
    pub inputs: Vec<UalInput>,
    pub clip_names: Vec<String>,
}
impl UalImportManifest {
    pub fn supplied() -> AssetResult<Self> {
        Ok(serde_json::from_str(include_str!(
            "../../import/ual1.json"
        ))?)
    }
}

/// Parse GLB without opening a URI, loading external resources, or converting FBX.
pub fn parse_ual(
    bytes: &[u8],
    package: &str,
    variant: &str,
    limits: &PackageLimits,
) -> AssetResult<(UalRig, Vec<ImportedClip>)> {
    let fail = |message: &str| AssetError::data("UAL GLB", message);
    if bytes.len() < 20
        || &bytes[..4] != b"glTF"
        || u32::from_le_bytes(bytes[4..8].try_into().unwrap()) != 2
        || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize != bytes.len()
    {
        return Err(fail("invalid GLB 2.0 header or length"));
    }
    if bytes.len() as u64 > limits.file_bytes
        || u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as u64 > limits.json_bytes
        || bytes.len() as u64 * 16 > limits.decoded_bytes
    {
        return Err(AssetError::limit("GLB bytes"));
    }
    let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| AssetError::data("GLB", e))?;
    let bin = gltf
        .blob
        .as_deref()
        .ok_or_else(|| fail("missing binary buffer"))?;
    if gltf.buffers().count() != 1 || gltf.extensions_required().next().is_some() {
        return Err(fail(
            "expected one embedded buffer and no required extensions",
        ));
    }
    for buffer in gltf.buffers() {
        if !matches!(buffer.source(), gltf::buffer::Source::Bin)
            || buffer.length() > bin.len()
            || bin.len() - buffer.length() > 3
        {
            return Err(fail("external or invalid binary buffer"));
        }
    }
    for view in gltf.views() {
        if view.buffer().index() != 0
            || view
                .offset()
                .checked_add(view.length())
                .is_none_or(|end| end > bin.len())
        {
            return Err(fail("buffer view exceeds the binary payload"));
        }
    }
    if gltf.accessors().count() > limits.channels * 32
        || gltf.nodes().count() > limits.joints * 4
        || gltf.animations().count() > limits.clips
    {
        return Err(AssetError::limit("GLB records"));
    }
    for accessor in gltf.accessors() {
        let view = accessor
            .view()
            .ok_or_else(|| fail("viewless accessors are not supported"))?;
        let stride = view.stride().unwrap_or(accessor.size());
        let end = accessor
            .count()
            .checked_sub(1)
            .and_then(|n| n.checked_mul(stride))
            .and_then(|n| n.checked_add(accessor.size()))
            .and_then(|n| n.checked_add(accessor.offset()));
        if accessor.sparse().is_some()
            || accessor.count() > limits.samples
            || stride < accessor.size()
            || stride % accessor.data_type().size() != 0
            || accessor.offset() % accessor.data_type().size() != 0
            || end.is_none_or(|end| end > view.length())
        {
            return Err(fail("invalid, sparse, or oversized accessor"));
        }
    }
    let mut parents = vec![None; gltf.nodes().count()];
    for node in gltf.nodes() {
        for child in node.children() {
            if parents[child.index()]
                .replace(node.index() as u32)
                .is_some()
            {
                return Err(fail("node has multiple parents"));
            }
        }
    }
    let mut nodes = Vec::new();
    for node in gltf.nodes() {
        if matches!(node.transform(), gltf::scene::Transform::Matrix { .. }) {
            return Err(fail(
                "matrix nodes require a separate supported transform adapter",
            ));
        }
        let (translation, rotation, scale) = node.transform().decomposed();
        nodes.push(UalNode {
            name: node
                .name()
                .ok_or_else(|| fail("all UAL nodes must have names"))?
                .into(),
            parent: parents[node.index()],
            translation,
            rotation,
            scale,
        });
    }
    if gltf.skins().count() != 1 {
        return Err(fail("expected one UAL skin"));
    }
    let skin = gltf.skins().next().unwrap();
    let inverse_binds = skin
        .reader(|buffer| if buffer.index() == 0 { Some(bin) } else { None })
        .read_inverse_bind_matrices()
        .ok_or_else(|| fail("missing inverse bind matrices"))?
        .map(|m| {
            m.into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        })
        .collect();
    let scene = gltf
        .default_scene()
        .ok_or_else(|| fail("missing default scene"))?;
    let rig = UalRig {
        source_digest: ContentDigest::of(bytes),
        nodes,
        scene_roots: scene.nodes().map(|n| n.index() as u32).collect(),
        joint_nodes: skin.joints().map(|n| n.index() as u32).collect(),
        inverse_binds,
    };
    codec::rig::validate_ual_rig(&rig, limits)?;
    let mut clips = Vec::new();
    let mut names = BTreeSet::new();
    for animation in gltf.animations() {
        let source_name = animation
            .name()
            .ok_or_else(|| fail("animation has no name"))?
            .to_string();
        if !names.insert(source_name.clone()) || animation.channels().count() > limits.channels {
            return Err(fail("duplicate animation name or oversized channel count"));
        }
        let id = AssetId::new(format!("{package}/animations/{variant}/{source_name}"))?;
        let mut tracks = Vec::new();
        let mut duration = 0.0f32;
        for channel in animation.channels() {
            if channel.sampler().interpolation() != Interpolation::Linear {
                return Err(fail("the UAL profile requires LINEAR animation tracks"));
            }
            let reader =
                channel.reader(|buffer| if buffer.index() == 0 { Some(bin) } else { None });
            let times: Vec<_> = reader
                .read_inputs()
                .ok_or_else(|| fail("invalid animation time accessor"))?
                .collect();
            let (property, values) = match reader
                .read_outputs()
                .ok_or_else(|| fail("invalid animation output accessor"))?
            {
                ReadOutputs::Translations(values) => {
                    (TrackProperty::Translation, values.flatten().collect())
                }
                ReadOutputs::Rotations(values) => (
                    TrackProperty::Rotation,
                    values.into_f32().flatten().collect(),
                ),
                ReadOutputs::Scales(values) => (TrackProperty::Scale, values.flatten().collect()),
                _ => return Err(fail("morph animation is outside the UAL1 TRS profile")),
            };
            duration = duration.max(*times.last().ok_or_else(|| fail("empty animation track"))?);
            tracks.push(AnimationTrack {
                node: channel.target().node().index() as u32,
                property,
                times,
                values,
            });
        }
        let clip = ImportedClip {
            id,
            source_name,
            variant: variant.into(),
            source_digest: rig.source_digest,
            duration,
            tracks,
            holds: Vec::new(),
        };
        codec::animation::validate_clip(&clip, Some(&rig), limits)?;
        clips.push(clip);
    }
    if clips.len() != 120 {
        return Err(fail("expected all 120 supplied UAL clips"));
    }
    Ok((rig, clips))
}

pub fn import_ual(
    source: &Path,
    output: &Path,
    manifest: &UalImportManifest,
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    let source = source.canonicalize()?;
    let license = read_bounded(
        &inside(&source, &manifest.license_evidence)?,
        limits.json_bytes,
    )?;
    if !std::str::from_utf8(&license)
        .map_err(|e| AssetError::data("license", e))?
        .contains("CC0 1.0")
    {
        return Err(AssetError::data(
            "UAL license",
            "the supplied profile requires the recorded CC0 notice",
        ));
    }
    let rig_id = AssetId::new(format!("{}/rigs/ual1", manifest.package_id))?;
    let mut writer = PackageWriter::new(
        output,
        PackageManifest {
            id: manifest.package_id.clone(),
            revision: manifest.package_revision.clone(),
            format_major: crate::package::FORMAT_MAJOR,
            generation_profile: "human-default".into(),
            content_digest: ContentDigest([0; 32]),
            dependencies: manifest.dependencies.clone(),
            model_digests: manifest.compatible_models.clone(),
            assets: BTreeMap::new(),
            payloads: Vec::new(),
        },
        limits,
        std::slice::from_ref(&source),
    )?;
    writer.write("notices/ual-license.txt", PayloadKind::Notice, &license)?;
    let mut provenance = Provenance {
        importer: format!("human_assets {}", env!("CARGO_PKG_VERSION")),
        source_revision: None,
        coordinate_policy:
            "glTF meters and source scene transforms retained; no hm08 scale is applied to UAL data"
                .into(),
        inputs: vec![SourceFile {
            root: "ual".into(),
            path: manifest.license_evidence.clone(),
            bytes: license.len() as u64,
            digest: ContentDigest::of(&license),
            license: manifest.license.clone(),
            license_evidence: "notices/ual-license.txt".into(),
        }],
    };
    let mut catalog = HumanCatalog::default();
    let mut report = ImportReport {
        complete: true,
        ..ImportReport::default()
    };
    let mut variants = BTreeSet::new();
    let mut rig_paths = Vec::new();
    let mut samples = 0;
    let mut channels = 0;
    for input in &manifest.inputs {
        if !matches!(input.variant.as_str(), "in_place" | "root_motion")
            || !variants.insert(input.variant.clone())
        {
            return Err(AssetError::data(
                &input.variant,
                "unknown or duplicate UAL variant",
            ));
        }
        let bytes = read_bounded(&inside(&source, &input.path)?, limits.file_bytes)?;
        if ContentDigest::of(&bytes).to_string() != input.sha256 {
            return Err(AssetError::new(
                "HUMAN_SOURCE_IDENTITY",
                &input.path,
                "supplied UAL GLB hash differs from the selected input manifest",
            ));
        }
        let (rig, clips) = parse_ual(&bytes, manifest.package_id.as_str(), &input.variant, limits)?;
        let names = rig
            .joint_nodes
            .iter()
            .map(|i| rig.nodes[*i as usize].name.clone())
            .collect::<Vec<_>>();
        let parents = rig
            .joint_nodes
            .iter()
            .map(|i| {
                rig.nodes[*i as usize]
                    .parent
                    .map(|p| rig.nodes[p as usize].name.clone())
            })
            .collect::<Vec<_>>();
        if names != manifest.joint_names || parents != manifest.joint_parents {
            return Err(AssetError::data(
                &input.path,
                "canonical UAL names, parents, or skin order differ from the selected profile",
            ));
        }
        let clip_names: BTreeSet<_> = clips.iter().map(|c| c.source_name.clone()).collect();
        if clip_names != manifest.clip_names.iter().cloned().collect() {
            return Err(AssetError::data(
                &input.path,
                "clip-name coverage differs from the selected profile",
            ));
        }
        let rig_path = format!("rigs/{}.hbin", input.variant);
        writer.write(
            &rig_path,
            PayloadKind::UalRig,
            &codec::rig::encode_ual_rig(&rig)?,
        )?;
        rig_paths.push(rig_path);
        for clip in clips {
            channels += clip.tracks.len();
            samples += clip.tracks.iter().map(|t| t.times.len()).sum::<usize>();
            let path = format!("animations/{}/{}.hbin", input.variant, clip.source_name);
            writer.write(
                &path,
                PayloadKind::Animation,
                &codec::animation::encode_clip(&clip)?,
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
                clip.id,
                PoseAssetEntry {
                    rigs: BTreeSet::from([rig_id.clone()]),
                },
            );
        }
        provenance.inputs.push(SourceFile {
            root: "ual".into(),
            path: input.path.clone(),
            bytes: bytes.len() as u64,
            digest: rig.source_digest,
            license: manifest.license.clone(),
            license_evidence: "notices/ual-license.txt".into(),
        });
    }
    if variants.len() != 2 {
        return Err(AssetError::data(
            "UAL inputs",
            "both ordinary and root-motion GLBs are required",
        ));
    }
    catalog.rigs.insert(
        rig_id.clone(),
        RigEntry {
            compatibility: CompatibleAsset {
                models: manifest.compatible_models.values().copied().collect(),
            },
            joint_count: 65,
            body_units: BTreeMap::new(),
            face_units: BTreeMap::new(),
        },
    );
    writer.manifest.assets.insert(
        rig_id,
        AssetLocation {
            kind: AssetKind::Rig,
            payloads: rig_paths,
            dependencies: manifest.compatible_models.keys().cloned().collect(),
        },
    );
    report.counts.extend([
        ("variants".into(), 2),
        ("canonical_joints".into(), 65),
        ("clips".into(), catalog.animations.len()),
        ("trs_channels".into(), channels),
        ("sample_keys".into(), samples),
    ]);
    report.imported.push("Both supplied GLBs: complete scene hierarchy, canonical skin order, rest TRS, inverse binds, clip names, timestamps, LINEAR interpolation, and every TRS sample.".into());
    report.unsupported.push("FBX, scene mannequin materials/meshes, and non-TRS animation are outside this source-data package. Fitted human retargeting and playback are implemented in S6/S7.".into());
    provenance.inputs.sort_by(|a, b| a.path.cmp(&b.path));
    writer.finish(&catalog, &provenance, &report)
}

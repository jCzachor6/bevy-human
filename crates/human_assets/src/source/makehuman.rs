use super::{
    attachment,
    context::{ImportManifest, SourceContext},
    obj, rig, targets,
};
use crate::{
    AssetError, AssetResult, PackageLimits, ValidatedPackage, codec,
    data::*,
    package::{AssetKind, AssetLocation, PackageManifest, PackageWriter, PayloadKind},
};
use human_core::{AssetId, ContentDigest, catalog::*, recipe::AttachmentSlot};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub fn import_makehuman(
    source: &Path,
    base: &str,
    output: &Path,
    manifest: &ImportManifest,
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    if base != "hm08" || manifest.base != base {
        return Err(AssetError::data(
            base,
            "this adapter imports the declared hm08 package only",
        ));
    }
    let mut context = SourceContext::new(source, manifest, limits)?;
    let id = AssetId::new(format!("{}/models/{base}", manifest.package_id))?;
    let mut model = obj::parse_obj(&context.read(&manifest.base_obj)?, id.clone(), 0.1, limits)?;
    model.metadata.normal_policy = NormalPolicy::SmoothLogical;
    model.render = crate::geometry::build_topology(&model)?;
    let base_metadata: Value = context.json(&manifest.base_metadata)?;
    let geometry: Value = context.json(&manifest.geometry_metadata)?;
    if base_metadata["numverts"].as_u64() != Some(model.base.logical_positions.len() as u64) {
        return Err(AssetError::data(
            "base.json",
            "logical vertex identity mismatch",
        ));
    }
    model.metadata.visible_groups =
        serde_json::from_value(base_metadata["visible groups"].clone())?;
    model.metadata.geometry_ranges = serde_json::from_value(geometry["geometry-ranges"].clone())?;
    for (name, value) in geometry["joint-ranges"]
        .as_object()
        .ok_or_else(|| AssetError::data("geometry.json", "missing joint ranges"))?
    {
        let values = value
            .as_array()
            .filter(|v| v.len() == 3)
            .ok_or_else(|| AssetError::data(name, "invalid joint range"))?;
        let index = |v: &Value| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| AssetError::data(name, "invalid joint index"))
        };
        model.metadata.joint_ranges.insert(
            name.clone(),
            JointRange {
                start: index(&values[0])?,
                end: index(&values[1])?,
                display_radius_meters: values[2]
                    .as_f64()
                    .ok_or_else(|| AssetError::data(name, "invalid radius"))?
                    as f32
                    * 0.1,
            },
        );
    }
    let mut visible = BTreeSet::new();
    for group in &model.metadata.visible_groups {
        let vertices = model
            .base
            .groups
            .get(group)
            .ok_or_else(|| AssetError::data(group, "visible group is absent"))?;
        visible.extend(vertices.iter().copied());
    }
    model.base.visible_body_vertices = visible.into_iter().collect();
    let mut report = ImportReport {
        complete: true,
        ..ImportReport::default()
    };
    let (target_data, controls, body_controls) = targets::import_targets(
        &mut context,
        manifest,
        model.base.digest,
        model.base.logical_positions.len(),
        &mut report,
    )?;
    let landmark_data = rig::import_landmarks(
        &mut context,
        manifest,
        model.base.digest,
        model.base.logical_positions.len(),
    )?;
    let skin_id = AssetId::new(format!("{}/materials/skin-default", manifest.package_id))?;
    let header = PackageManifest {
        id: manifest.package_id.clone(),
        revision: manifest.package_revision.clone(),
        format_major: 1,
        generation_profile: "human-default".into(),
        content_digest: ContentDigest([0; 32]),
        dependencies: BTreeMap::new(),
        model_digests: BTreeMap::from([(id.clone(), model.base.digest)]),
        assets: BTreeMap::new(),
        payloads: Vec::new(),
    };
    let roots = context
        .roots
        .values()
        .map(|(p, _)| p.clone())
        .collect::<Vec<_>>();
    let mut writer = PackageWriter::new(output, header, limits, &roots)?;
    writer.write(
        "model.hbin",
        PayloadKind::Geometry,
        &codec::model::encode_model(&model)?,
    )?;
    writer.write(
        "targets.hbin",
        PayloadKind::Targets,
        &codec::targets::encode_targets(&target_data)?,
    )?;
    writer.write(
        "landmarks-and-weights.hbin",
        PayloadKind::Landmarks,
        &codec::rig::encode_landmarks(&landmark_data)?,
    )?;
    let mut catalog = HumanCatalog::default();
    catalog.models.insert(
        id.clone(),
        ModelEntry {
            digest: model.base.digest,
            profiles: BTreeSet::from(["human-default".into()]),
            default_material: skin_id.clone(),
            body_controls,
            controls,
        },
    );
    writer.manifest.assets.insert(
        id.clone(),
        AssetLocation {
            kind: AssetKind::Model,
            payloads: vec![
                "model.hbin".into(),
                "targets.hbin".into(),
                "landmarks-and-weights.hbin".into(),
            ],
            dependencies: vec![skin_id.clone()],
        },
    );
    let skin = attachment::import_material(
        &mut context,
        &manifest.skin_material,
        skin_id.clone(),
        &mut writer,
        &mut report,
        attachment::MaterialProfile::S2,
    )?;
    writer.write_json("materials/skin-default.json", PayloadKind::Material, &skin)?;
    writer.manifest.assets.insert(
        skin_id.clone(),
        AssetLocation {
            kind: AssetKind::Material,
            payloads: vec!["materials/skin-default.json".into()],
            dependencies: vec![],
        },
    );
    catalog.materials.insert(skin_id);
    for selection in &manifest.attachments {
        let (asset, material_input) = attachment::import_attachment(
            &mut context,
            selection,
            manifest,
            model.base.digest,
            model.base.logical_positions.len(),
            &mut report,
        )?;
        let path = format!("attachments/{}.hbin", asset.source_uuid);
        writer.write(
            &path,
            PayloadKind::Attachment,
            &codec::attachment::encode_attachment(&asset)?,
        )?;
        writer.manifest.assets.insert(
            asset.id.clone(),
            AssetLocation {
                kind: AssetKind::Attachment,
                payloads: vec![path],
                dependencies: vec![asset.material.clone(), id.clone()],
            },
        );
        catalog.attachments.insert(
            asset.id.clone(),
            AttachmentEntry {
                compatibility: CompatibleAsset {
                    models: BTreeSet::from([model.base.digest]),
                },
                slots: BTreeSet::from([AttachmentSlot::Eyes]),
                default_material: asset.material.clone(),
                z_depth: asset.z_depth,
            },
        );
        if !catalog.materials.contains(&asset.material) {
            let material = attachment::import_material(
                &mut context,
                &material_input
                    .ok_or_else(|| AssetError::data(&asset.id, "required material is absent"))?,
                asset.material.clone(),
                &mut writer,
                &mut report,
                attachment::MaterialProfile::S2,
            )?;
            let path = format!(
                "materials/{}.json",
                asset.material.as_str().rsplit('/').next().unwrap()
            );
            writer.write_json(&path, PayloadKind::Material, &material)?;
            writer.manifest.assets.insert(
                asset.material.clone(),
                AssetLocation {
                    kind: AssetKind::Material,
                    payloads: vec![path],
                    dependencies: vec![],
                },
            );
            catalog.materials.insert(asset.material);
        }
    }
    for (path, bytes) in &context.notices {
        writer.write(path, PayloadKind::Notice, bytes)?;
    }
    context
        .provenance
        .inputs
        .sort_by(|a, b| (&a.root, &a.path).cmp(&(&b.root, &b.path)));
    report.counts.extend([
        (
            "logical_vertices".into(),
            model.base.logical_positions.len(),
        ),
        ("source_polygons".into(), model.base.polygons.len()),
        ("uv_coordinates".into(), model.base.uvs.len()),
        (
            "render_vertices".into(),
            model.render.render_to_logical.len(),
        ),
        ("triangles".into(), model.render.indices.len() / 3),
        (
            "visible_triangles".into(),
            crate::geometry::visible_indices(&model).len() / 3,
        ),
        ("source_bones".into(), landmark_data.bones.len()),
        ("joint_definitions".into(), landmark_data.joints.len()),
        (
            "maximum_raw_influences".into(),
            landmark_data
                .weights
                .iter()
                .map(Vec::len)
                .max()
                .unwrap_or(0),
        ),
        ("attachments".into(), catalog.attachments.len()),
        ("source_files".into(), context.provenance.inputs.len()),
    ]);
    report.imported.extend(["hm08 logical geometry, UV seams, groups, helpers, deterministic triangles, adjacency and normals".into(),"all selected sparse targets and native detail/macro associations, including aliases and null links".into(),"source joint/plane definitions and complete raw skin influences (no source runtime rig reproduction)".into(),"selected eye fitting data, plain skin, and converted eye material/texture".into()]);
    report.unsupported.extend(["Qt GUI, OpenGL shaders, application scripts, downloads, and implicit user preferences are excluded.".into(),"BVH/pose import is implemented in S7. MHM conversion is implemented in S8. Source .npz/.mhbin caches are not required.".into(),"Clothing, hair, teeth, tongue and proxy examples require separate selected assets before S5.".into()]);
    writer.finish(&catalog, &context.provenance, &report)
}

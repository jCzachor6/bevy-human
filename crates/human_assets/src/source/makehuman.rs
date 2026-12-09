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
use human_core::{
    AssetId, ContentDigest, Mat4, Quat, Vec3,
    animation::{SourcePoseBone, fitted_pose_channels},
    catalog::*,
    recipe::AttachmentSlot,
};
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
    let pose_set = match &manifest.pose_set {
        Some(selection) => Some(import_pose_set(
            &mut context,
            selection,
            &model,
            &landmark_data,
        )?),
        None => None,
    };
    let native_expressions = manifest
        .native_expressions
        .iter()
        .map(|selection| {
            if selection.name.trim().is_empty()
                || selection.units.is_empty()
                || selection
                    .units
                    .iter()
                    .any(|(id, value)| id.is_empty() || !value.is_finite())
            {
                return Err(AssetError::data(
                    &selection.asset_id,
                    "invalid native expression definition",
                ));
            }
            let face = pose_set
                .as_ref()
                .ok_or_else(|| {
                    AssetError::data(&selection.asset_id, "expression requires a pose set")
                })?
                .face
                .iter()
                .map(|unit| unit.id.as_str())
                .collect::<BTreeSet<_>>();
            if selection.units.keys().any(|id| !face.contains(id.as_str())) {
                return Err(AssetError::data(
                    &selection.asset_id,
                    "expression references an absent face unit",
                ));
            }
            Ok(ImportedExpression {
                id: selection.asset_id.clone(),
                name: selection.name.clone(),
                description: selection.description.clone(),
                units: selection.units.clone(),
            })
        })
        .collect::<AssetResult<Vec<_>>>()?;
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
    if let Some(set) = &pose_set {
        let selection = manifest.pose_set.as_ref().expect("pose selection");
        writer.write_json("poses/hm08.json", PayloadKind::PoseSet, set)?;
        writer.manifest.assets.insert(
            selection.asset_id.clone(),
            AssetLocation {
                kind: AssetKind::PoseSet,
                payloads: vec!["poses/hm08.json".into()],
                dependencies: vec![id.clone()],
            },
        );
        catalog.pose_sets.insert(
            selection.asset_id.clone(),
            PoseSetEntry {
                rig: set.rig.clone(),
                models: BTreeSet::from([model.base.digest]),
                body_units: pose_ranges(&set.body),
                face_units: pose_ranges(&set.face),
            },
        );
        for expression in &native_expressions {
            let name = expression
                .id
                .as_str()
                .rsplit('/')
                .next()
                .expect("validated asset id");
            let path = format!("expressions/{name}.json");
            writer.write_json(&path, PayloadKind::PoseExpression, expression)?;
            writer.manifest.assets.insert(
                expression.id.clone(),
                AssetLocation {
                    kind: AssetKind::Expression,
                    payloads: vec![path],
                    dependencies: vec![selection.asset_id.clone()],
                },
            );
            catalog.expressions.insert(
                expression.id.clone(),
                PoseAssetEntry {
                    rigs: BTreeSet::from([set.rig.clone()]),
                },
            );
        }
    }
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

fn import_pose_set(
    context: &mut SourceContext,
    selection: &super::context::PoseSetSelection,
    model: &ImportedModel,
    landmarks: &LandmarksAndWeights,
) -> AssetResult<ImportedPoseSet> {
    let body: BTreeMap<String, Value> = context.json(&selection.body)?;
    let face: BTreeMap<String, Value> = context.json(&selection.face)?;
    let skeleton = landmarks
        .bones
        .iter()
        .map(|bone| SourcePoseBone {
            name: bone.name.clone(),
            parent: bone.parent,
        })
        .collect::<Vec<_>>();
    let body = pose_units(&body, &skeleton, "body")?;
    let face = pose_units(&face, &skeleton, "face")?;
    if body.is_empty() || face.is_empty() {
        return Err(AssetError::data(
            &selection.asset_id,
            "selected body or face pose data is empty",
        ));
    }
    Ok(ImportedPoseSet {
        rig: selection.rig.clone(),
        model: model.base.id.clone(),
        basis: crate::data::POSE_BASIS_MODEL_DELTA.into(),
        body,
        face,
    })
}

fn pose_ranges(units: &[ImportedPoseUnit]) -> BTreeMap<String, NumericRange> {
    units
        .iter()
        .map(|unit| {
            (
                unit.id.clone(),
                NumericRange {
                    min: unit.min as f64,
                    max: unit.max as f64,
                    default: 0.0,
                },
            )
        })
        .collect()
}

fn pose_units(
    source: &BTreeMap<String, Value>,
    skeleton: &[SourcePoseBone],
    group_default: &str,
) -> AssetResult<Vec<ImportedPoseUnit>> {
    let mut result = Vec::new();
    for (id, value) in source {
        if id == "Rest" {
            continue;
        }
        let object = value
            .as_object()
            .ok_or_else(|| AssetError::data(id, "pose unit is not an object"))?;
        let group = object
            .get("group")
            .and_then(Value::as_str)
            .unwrap_or(group_default)
            .to_string();
        let mut translation = None;
        if let Some(position) = object.get("position") {
            let direction = position
                .get("direction")
                .and_then(Value::as_str)
                .ok_or_else(|| AssetError::data(id, "position unit has no direction"))?;
            let boundaries = position
                .get("boundaries")
                .and_then(Value::as_array)
                .filter(|values| values.len() == 2)
                .ok_or_else(|| AssetError::data(id, "position unit has no boundaries"))?;
            let first = boundaries[0]
                .as_f64()
                .ok_or_else(|| AssetError::data(id, "invalid lower boundary"))?;
            let second = boundaries[1]
                .as_f64()
                .ok_or_else(|| AssetError::data(id, "invalid upper boundary"))?;
            let axis = match direction {
                "x" => Vec3::X,
                "y" => Vec3::Y,
                "z" => Vec3::Z,
                _ => return Err(AssetError::data(id, "unknown position axis")),
            };
            let meters = (first.abs().max(second.abs()) * 0.1) as f32;
            translation = Some((axis * meters).to_array());
        }
        let positive = pose_channels(object.get("bones"), skeleton)?;
        let reverse = pose_channels(object.get("reverse"), skeleton)?;
        if positive.is_empty() && reverse.is_empty() && translation.is_none() {
            continue;
        }
        result.push(ImportedPoseUnit {
            id: id.clone(),
            group,
            min: -1.0,
            max: 1.0,
            positive,
            reverse,
            translation,
        });
    }
    Ok(result)
}

/// Convert the source matrices of one pose to channels for the fitted rig.
///
/// A source matrix is the model-space rotation of one source bone. The fitted
/// rig has fewer bones, so `fitted_pose_channels` composes the rotations along
/// each source chain. The payload keeps model-space rotations: the runtime
/// converts them with the rest frame of each fitted bone.
fn pose_channels(
    source: Option<&Value>,
    skeleton: &[SourcePoseBone],
) -> AssetResult<Vec<ImportedPoseChannel>> {
    let Some(source) = source else {
        return Ok(Vec::new());
    };
    let object = source
        .as_object()
        .ok_or_else(|| AssetError::data("pose", "bone rotations are not an object"))?;
    let mut rotations = BTreeMap::new();
    for (bone, matrix) in object {
        let values = matrix
            .as_array()
            .filter(|values| values.len() == 9)
            .ok_or_else(|| AssetError::data(bone, "pose matrix is not 3x3"))?;
        let values = values
            .iter()
            .map(|value| value.as_f64().map(|value| value as f32))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| AssetError::data(bone, "pose matrix is not finite"))?;
        let pose = row_major_rotation(&values)
            .ok_or_else(|| AssetError::data(bone, "pose matrix is not a rotation"))?;
        rotations.insert(bone.clone(), pose);
    }
    let channels = fitted_pose_channels(skeleton, &rotations)
        .map_err(|error| AssetError::data("pose", error.message))?;
    Ok(channels
        .into_iter()
        .map(|channel| ImportedPoseChannel {
            bone: channel.bone,
            rotation: channel.rotation.to_array(),
        })
        .collect())
}

/// The supplied matrices are not exactly orthonormal (the largest deviation is
/// about 0.1), so the nearest rotation is used. A mirrored or flat matrix has
/// no nearest rotation and is an error.
fn row_major_rotation(values: &[f32]) -> Option<Quat> {
    let matrix = Mat4::from_cols(
        Vec3::new(values[0], values[3], values[6]).extend(0.0),
        Vec3::new(values[1], values[4], values[7]).extend(0.0),
        Vec3::new(values[2], values[5], values[8]).extend(0.0),
        Vec3::ZERO.extend(1.0),
    );
    // With this last row and column, the value is the determinant of the 3x3 part.
    let determinant = matrix.determinant();
    if !determinant.is_finite() || determinant < 0.5 {
        return None;
    }
    let rotation = Quat::from_mat4(&matrix).normalize();
    rotation.is_finite().then_some(rotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_matrix_must_have_a_nearest_rotation() {
        let turn = Quat::from_rotation_z(0.5);
        // Row-major: the first three values are the first row.
        let rows = Mat4::from_quat(turn).transpose().to_cols_array();
        let values = [
            rows[0], rows[1], rows[2], rows[4], rows[5], rows[6], rows[8], rows[9], rows[10],
        ];
        let rotation = row_major_rotation(&values).unwrap();
        assert!(rotation.dot(turn).abs() > 1.0 - 1e-6);

        // The supplied data are not exactly orthonormal. The nearest rotation is used.
        let mut loose = values;
        loose[0] *= 1.05;
        loose[4] *= 0.96;
        assert!(row_major_rotation(&loose).is_some());

        let mirrored = [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        assert!(row_major_rotation(&mirrored).is_none());
        assert!(row_major_rotation(&[0.0; 9]).is_none());
        let mut invalid = values;
        invalid[3] = f32::NAN;
        assert!(row_major_rotation(&invalid).is_none());
    }

    #[test]
    fn pose_channels_keep_model_space_rotations_and_compose_a_source_chain() {
        let skeleton = [
            ("root", None),
            ("wrist.L", Some(0)),
            ("metacarpal1.L", Some(1)),
            ("finger2-1.L", Some(2)),
        ]
        .map(|(name, parent)| SourcePoseBone {
            name: name.into(),
            parent,
        });
        let quarter = serde_json::json!([0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let source = serde_json::json!({"metacarpal1.L": quarter, "finger2-1.L": quarter});
        let channels = pose_channels(Some(&source), &skeleton).unwrap();
        // The two quarter turns about the model Z axis go to the finger. The hand has no channel.
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].bone, "index_01_l");
        let rotation = Quat::from_array(channels[0].rotation);
        assert!(
            rotation
                .dot(Quat::from_rotation_z(std::f32::consts::PI))
                .abs()
                > 1.0 - 1e-6
        );

        let absent = serde_json::json!({"absent": quarter});
        assert!(pose_channels(Some(&absent), &skeleton).is_err());
    }
}

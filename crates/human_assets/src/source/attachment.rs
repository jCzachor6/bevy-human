use super::{
    context::{AttachmentSelection, InputPath, SourceContext},
    obj::parse_obj,
    remove::VertexMap,
};
use crate::{
    AssetError, AssetResult,
    data::*,
    package::{PackageWriter, PayloadKind},
    path::relative_path,
};
use human_core::{AssetId, ContentDigest, Vec3};
use std::collections::BTreeMap;

pub(super) fn import_attachment(
    context: &mut SourceContext,
    selection: &AttachmentSelection,
    manifest: &super::context::ImportManifest,
    digest: ContentDigest,
    map: &VertexMap,
    report: &mut ImportReport,
) -> AssetResult<(ImportedAttachment, Option<InputPath>)> {
    let input = &selection.input;
    let package = manifest.package_id.as_str();
    let base_name = manifest.base.as_str();
    let bytes = context.read(input)?;
    let text = std::str::from_utf8(&bytes).map_err(|e| AssetError::data(&input.path, e))?;
    let mut header: BTreeMap<String, String> = BTreeMap::new();
    let mut references = Vec::new();
    let mut delete_vertices = Vec::new();
    let mut mode = "header";
    for (line_index, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let values: Vec<_> = line.split_whitespace().collect();
        let fail = || {
            AssetError::data(
                format!("{}:{}", input.path, line_index + 1),
                "invalid attachment record",
            )
        };
        if values[0] == "verts" {
            if values.get(1) != Some(&"0") {
                return Err(fail());
            }
            mode = "verts";
            continue;
        }
        if values[0] == "delete_verts" {
            mode = "delete";
            continue;
        }
        // Some MakeHuman hair files place the material immediately after
        // "verts 0". Only accept it before the first vertex record.
        let late_material = mode == "verts" && references.is_empty() && values[0] == "material";
        match if late_material { "header" } else { mode } {
            "header" => {
                let (key, value) = line.split_once(char::is_whitespace).ok_or_else(fail)?;
                if header.insert(key.into(), value.trim().into()).is_some() && key != "tag" {
                    return Err(fail());
                }
            }
            "verts" => {
                if values.len() == 1 {
                    let vertex = map.kept(values[0].parse().map_err(|_| fail())?, &input.path)?;
                    references.push(FitReference {
                        vertices: [vertex; 3],
                        weights: [1.0, 0.0, 0.0],
                        offset: Vec3::ZERO,
                    });
                } else if values.len() == 9 {
                    let mut indices = [0; 3];
                    let mut weights = [0.0; 3];
                    let mut offset = [0.0; 3];
                    for i in 0..3 {
                        indices[i] =
                            map.kept(values[i].parse().map_err(|_| fail())?, &input.path)?;
                        weights[i] = values[i + 3].parse().map_err(|_| fail())?;
                        offset[i] = values[i + 6].parse::<f32>().map_err(|_| fail())? * 0.1;
                    }
                    references.push(FitReference {
                        vertices: indices,
                        weights,
                        offset: Vec3::from_array(offset),
                    });
                } else {
                    return Err(fail());
                }
                if references.len() > context.limits.vertices {
                    return Err(AssetError::limit("fitting references"));
                }
            }
            "delete" => {
                let mut i = 0;
                while i < values.len() {
                    let start = values[i].parse::<u32>().map_err(|_| fail())?;
                    if values.get(i + 1) == Some(&"-") {
                        let end = values
                            .get(i + 2)
                            .ok_or_else(fail)?
                            .parse::<u32>()
                            .map_err(|_| fail())?;
                        if end < start || end as usize >= map.source_vertices() {
                            return Err(fail());
                        }
                        // A removed helper vertex needs no mask.
                        for source in start..=end {
                            delete_vertices.extend(map.get(source)?);
                        }
                        i += 3;
                    } else {
                        delete_vertices.extend(map.get(start).map_err(|_| fail())?);
                        i += 1;
                    }
                    if delete_vertices.len() > map.source_vertices() {
                        return Err(AssetError::limit("delete mask"));
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    let get = |key: &str| {
        header
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| AssetError::data(&input.path, format!("missing {key}")))
    };
    if get("basemesh")? != base_name {
        return Err(AssetError::data(
            &input.path,
            "attachment selects another base",
        ));
    }
    let uuid = get("uuid")?.to_string();
    let id = match &selection.asset_id {
        Some(id) => id.clone(),
        None => AssetId::new(format!("{package}/eyes/{uuid}"))?,
    };
    let mesh_input = context.dependency(input, get("obj_file")?)?;
    let material_input = if selection.proxy && !header.contains_key("material") {
        None
    } else {
        Some(context.dependency(input, get("material")?)?)
    };
    let mut mesh = parse_obj(
        &context.read(&mesh_input)?,
        id.clone(),
        0.1,
        &context.limits,
    )?;
    mesh.metadata.normal_policy = NormalPolicy::SmoothLogical;
    mesh.render = crate::geometry::build_topology(&mesh)?;
    let mut scale: [Option<ScaleReference>; 3] = [None, None, None];
    for (axis, name) in ["x_scale", "y_scale", "z_scale"].into_iter().enumerate() {
        if let Some(value) = header.get(name) {
            let parts: Vec<_> = value.split_whitespace().collect();
            if parts.len() != 3 {
                return Err(AssetError::data(name, "invalid scale reference"));
            }
            scale[axis] = Some(ScaleReference {
                vertices: [
                    map.kept(
                        parts[0]
                            .parse()
                            .map_err(|_| AssetError::data(name, "invalid index"))?,
                        name,
                    )?,
                    map.kept(
                        parts[1]
                            .parse()
                            .map_err(|_| AssetError::data(name, "invalid index"))?,
                        name,
                    )?,
                ],
                source_distance_meters: parts[2]
                    .parse::<f32>()
                    .map_err(|_| AssetError::data(name, "invalid distance"))?
                    * 0.1,
            });
        }
    }
    delete_vertices.sort_unstable();
    delete_vertices.dedup();
    let z_depth = header
        .get("z_depth")
        .map(|v| {
            v.parse::<i32>()
                .map_err(|_| AssetError::data("z_depth", "invalid integer"))
        })
        .transpose()?
        .unwrap_or(0);
    let result = ImportedAttachment {
        id,
        source_uuid: uuid,
        base_digest: digest,
        mesh,
        references,
        scale,
        delete_vertices,
        z_depth,
        material: selection.material_id.clone(),
        affine_sum_tolerance: 2e-5,
    };
    crate::codec::attachment::validate_attachment(&result, map.vertices())?;
    report.diagnostics.push(format!("{} uses the explicit {} asset-selection compatibility decision for base digest {}; visual fitting is qualified in S5.",result.id,base_name,digest));
    Ok((result, material_input))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MaterialProfile {
    S2,
    Standard,
}

pub(super) fn import_material(
    context: &mut SourceContext,
    input: &InputPath,
    id: AssetId,
    writer: &mut PackageWriter,
    report: &mut ImportReport,
    profile: MaterialProfile,
) -> AssetResult<NativeMaterial> {
    let bytes = context.read(input)?;
    let text = std::str::from_utf8(&bytes).map_err(|e| AssetError::data(&input.path, e))?;
    let mut material = NativeMaterial {
        id,
        color_srgba: [1.0; 4],
        roughness: 0.65,
        metallic: 0.0,
        double_sided: false,
        alpha_blend: false,
        color_texture: None,
        normal_texture: None,
        occlusion_texture: None,
        alpha_cutoff: None,
        flip_normal_y: false,
        diagnostics: Vec::new(),
    };
    let mut alpha_coverage = false;
    let mut shininess = None;
    let mut explicit_roughness = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let Some((key, value)) = line.split_once(char::is_whitespace) else {
            return Err(AssetError::data(&input.path, "invalid material line"));
        };
        let value = value.trim();
        // Keep the existing S2 data identity reproducible. Rich PBR conversion
        // belongs to the explicitly selected S5 extension, with its own revision.
        if profile == MaterialProfile::S2
            && matches!(
                key,
                "shininess" | "alphaToCoverage" | "normalmapTexture" | "aomapTexture"
            )
        {
            material.diagnostics.push(format!("Legacy field {key} is not a native PBR factor; it is omitted by the documented conversion profile."));
            continue;
        }
        let scalar = |value: &str| {
            value
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| AssetError::data(&input.path, "invalid material scalar"))
        };
        let boolean = |value: &str| match value {
            "True" | "true" | "1" => Ok(true),
            "False" | "false" | "0" => Ok(false),
            _ => Err(AssetError::data(&input.path, "invalid boolean")),
        };
        match key {
            "name" | "tag" => {},
            "diffuseColor" => {
                let parts: Vec<_> = value.split_whitespace().map(scalar).collect::<AssetResult<_>>()?;
                if parts.len() != 3 { return Err(AssetError::data(&input.path, "diffuseColor requires RGB")); }
                material.color_srgba[..3].copy_from_slice(&parts);
            },
            "roughness" => { material.roughness = scalar(value)?; explicit_roughness = true; },
            "shininess" => shininess = Some(scalar(value)?),
            "metallic" => material.metallic = scalar(value)?,
            "opacity" => material.color_srgba[3] = scalar(value)?,
            "transparent" => material.alpha_blend = boolean(value)?,
            "backfaceCull" => material.double_sided = !boolean(value)?,
            "alphaToCoverage" => alpha_coverage = boolean(value)?,
            "diffuseTexture" | "normalmapTexture" | "aomapTexture" => {
                let dependency = context.dependency(input, value)?;
                let bytes = context.read(&dependency)?;
                crate::package::validate_png(&bytes, &context.limits)?;
                let path = format!("textures/{}.png", ContentDigest::of(&bytes));
                relative_path(&path)?;
                if !writer.manifest.payloads.iter().any(|e| e.path == path) {
                    writer.write(&path, PayloadKind::Texture, &bytes)?;
                }
                match key {
                    "diffuseTexture" => material.color_texture = Some(path),
                    "normalmapTexture" => {
                        material.normal_texture = Some(path);
                        // OBJ V is inverted by this adapter. Invert the normal Y interpretation too.
                        material.flip_normal_y = true;
                    },
                    _ => material.occlusion_texture = Some(path),
                }
            },
            _ => material.diagnostics.push(format!("Legacy field {key} is not a native PBR factor; it is omitted by the documented conversion profile.")),
        }
    }
    if !explicit_roughness && let Some(shininess) = shininess {
        if !(0.0..=1.0).contains(&shininess) {
            return Err(AssetError::data(&input.path, "shininess must be in [0,1]"));
        }
        material.roughness = (1.0 - shininess).sqrt().clamp(0.04, 1.0);
        material.diagnostics.push("Approximate normalized legacy gloss: perceptual roughness = sqrt(1 - shininess), clamped to [0.04,1]; metallic = 0 unless explicit.".into());
    }
    if material.alpha_blend && alpha_coverage && material.color_srgba[3] == 1.0 {
        material.alpha_cutoff = Some(0.5);
        material.alpha_blend = false;
        material.diagnostics.push("Approximate alpha-to-coverage hair/cards with alpha mask at 0.5; no multisample coverage promise.".into());
    }
    for diagnostic in &material.diagnostics {
        report
            .diagnostics
            .push(format!("{}: {diagnostic}", material.id));
    }
    Ok(material)
}

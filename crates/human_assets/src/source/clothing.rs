//! Direct-to-pack writing for fitted clothing (plan etap 3.7 and etap 4).
//!
//! `fit_clothes_package` fits GLB clothing parts to the single model of a source
//! pack and writes a new revision of that pack with the new attachments.
//! `build_generated_wardrobe` generates the five garments with `human_clothes`,
//! fits them to the hm08 rest pose, paints their texture programs once, and
//! writes a fresh wardrobe pack. Neither function writes a `.mhclo` file.

use crate::{
    AssetError, AssetResult, PackageLimits, ValidatedPackage, codec,
    data::{
        FitReference, GeometryMetadata, ImportReport, ImportedAttachment, ImportedModel,
        ModelCompatibility, NativeMaterial, NormalPolicy, Provenance, RenderTopology,
        ScaleReference, SourceFile,
    },
    package::{
        AssetKind, AssetLocation, FORMAT_MAJOR, PackageManifest, PackageWriter, PayloadKind,
    },
};
use human_clothes::{ClothingMesh, FittedClothing};
use human_core::{
    AssetId, ContentDigest, HumanError, PackageId,
    catalog::{AttachmentEntry, CompatibleAsset, HumanCatalog},
    geometry::BaseModel,
    recipe::AttachmentSlot,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Converts a `human_core` or `human_clothes` error to an asset error, keeping the
/// error code, pointer, and message. A present asset name goes into the message,
/// because `AssetError` has no asset field.
fn from_human(error: HumanError) -> AssetError {
    let asset = error.asset.clone();
    let mut converted = AssetError::new(error.code.as_str(), error.pointer, error.message);
    if let Some(asset) = asset {
        converted.message = format!("{} (asset {asset})", converted.message);
    }
    converted
}

/// Returns the kind of one payload path in a manifest.
fn payload_kind(manifest: &PackageManifest, path: &str) -> AssetResult<PayloadKind> {
    manifest
        .payloads
        .iter()
        .find(|entry| entry.path == path)
        .map(|entry| entry.kind)
        .ok_or_else(|| AssetError::data(path, "payload is not in the manifest"))
}

/// Returns the only model asset of a package. A package with no model or with
/// more than one model is an error.
fn single_model_id(manifest: &PackageManifest) -> AssetResult<AssetId> {
    let mut models = manifest
        .assets
        .iter()
        .filter(|(_, location)| location.kind == AssetKind::Model)
        .map(|(id, _)| id.clone());
    let first = models
        .next()
        .ok_or_else(|| AssetError::data("model", "the package has no model asset"))?;
    if models.next().is_some() {
        return Err(AssetError::data(
            first.as_str(),
            "the package must contain exactly one model asset",
        ));
    }
    Ok(first)
}

/// Returns true when a GLB part name is a lowercase slug `[a-z0-9_-]+`.
fn valid_slug(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Builds the imported model of one clothing mesh.
///
/// The base digest is the SHA-256 of the canonical little-endian bytes of the
/// positions, the UV coordinates, and the polygon corners (with the polygon
/// group and corner count before each polygon's corners). The groups come from
/// the polygons: group name to sorted unique logical vertex ids. Every vertex
/// is visible, so the visible list is `0..n`.
fn imported_model(asset_id: &AssetId, mesh: &ClothingMesh) -> AssetResult<ImportedModel> {
    let mut group_sets: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for polygon in &mesh.polygons {
        let vertices = group_sets.entry(polygon.group.clone()).or_default();
        for corner in &polygon.corners {
            vertices.insert(corner.logical_vertex);
        }
    }
    let visible_groups: Vec<String> = group_sets.keys().cloned().collect();
    let groups: BTreeMap<String, Vec<u32>> = group_sets
        .into_iter()
        .map(|(name, vertices)| (name, vertices.into_iter().collect()))
        .collect();

    let mut bytes = Vec::new();
    for position in &mesh.positions {
        for value in position.to_array() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    for uv in &mesh.uvs {
        for value in uv.to_array() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    for polygon in &mesh.polygons {
        bytes.extend_from_slice(polygon.group.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&(polygon.corners.len() as u32).to_le_bytes());
        for corner in &polygon.corners {
            bytes.extend_from_slice(&corner.logical_vertex.to_le_bytes());
            bytes.extend_from_slice(&corner.uv.to_le_bytes());
        }
    }

    let base = BaseModel {
        id: asset_id.clone(),
        digest: ContentDigest::of(&bytes),
        logical_positions: mesh.positions.clone(),
        uvs: mesh.uvs.clone(),
        polygons: mesh.polygons.clone(),
        groups,
        visible_body_vertices: (0..mesh.positions.len()).map(|i| i as u32).collect(),
    };
    base.validate().map_err(from_human)?;
    Ok(ImportedModel {
        base,
        metadata: GeometryMetadata {
            normal_policy: NormalPolicy::SmoothLogical,
            source_units_to_meters: 1.0,
            uv_v_flipped: false,
            visible_groups,
            geometry_ranges: BTreeMap::new(),
            joint_ranges: BTreeMap::new(),
            smoothing: vec!["off".to_string(); mesh.polygons.len()],
            materials: vec!["default".to_string(); mesh.polygons.len()],
            removed_source_vertices: Vec::new(),
        },
        render: RenderTopology::default(),
    })
}

/// Builds the imported attachment of one fitted clothing mesh and validates it
/// against the reference body vertex count.
fn imported_attachment(
    asset_id: &AssetId,
    base: &BaseModel,
    mesh: &ClothingMesh,
    fitted: &FittedClothing,
    material: &AssetId,
    z_depth: i32,
) -> AssetResult<ImportedAttachment> {
    let references: Vec<FitReference> = fitted
        .bindings
        .iter()
        .map(|binding| FitReference {
            vertices: binding.vertices,
            weights: binding.weights,
            offset: binding.offset,
        })
        .collect();
    let scale = fitted.scale.clone().map(|axis| {
        axis.map(|axis_scale| ScaleReference {
            vertices: axis_scale.vertices,
            source_distance_meters: axis_scale.source_distance_meters,
        })
    });
    let mut uuid_bytes = asset_id.as_str().as_bytes().to_vec();
    for position in &mesh.positions {
        for value in position.to_array() {
            uuid_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let attachment = ImportedAttachment {
        id: asset_id.clone(),
        source_uuid: ContentDigest::of(&uuid_bytes).to_string(),
        base_digest: base.digest,
        mesh: imported_model(asset_id, mesh)?,
        references,
        scale,
        delete_vertices: fitted.delete_vertices.clone(),
        z_depth,
        material: material.clone(),
        affine_sum_tolerance: 2e-5,
    };
    codec::attachment::validate_attachment(&attachment, base.logical_positions.len())?;
    Ok(attachment)
}

/// Returns the default material of one generated garment. The trousers, shoes,
/// tunic, and belt are white with the given roughness and no metal; the buckle
/// is gray metal without textures.
fn default_materials(
    id: &AssetId,
    garment: &str,
    color_texture: Option<String>,
    normal_texture: Option<String>,
) -> NativeMaterial {
    let (color_srgba, roughness, metallic) = match garment {
        "shoes" => ([1.0, 1.0, 1.0, 1.0], 0.55, 0.0),
        "tunic" => ([1.0, 1.0, 1.0, 1.0], 0.85, 0.0),
        "belt" => ([1.0, 1.0, 1.0, 1.0], 0.6, 0.0),
        "buckle" => ([0.65, 0.66, 0.68, 1.0], 0.35, 1.0),
        _ => ([1.0, 1.0, 1.0, 1.0], 0.9, 0.0),
    };
    let (color_texture, normal_texture) = if garment == "buckle" {
        (None, None)
    } else {
        (color_texture, normal_texture)
    };
    NativeMaterial {
        id: id.clone(),
        color_srgba,
        roughness,
        metallic,
        double_sided: false,
        alpha_blend: false,
        color_texture,
        normal_texture,
        occlusion_texture: None,
        alpha_cutoff: None,
        flip_normal_y: false,
        diagnostics: Vec::new(),
    }
}

/// One GLB clothing part prepared for writing by [`fit_clothes_package`].
struct PreparedPart {
    asset_id: AssetId,
    material_id: AssetId,
    attachment: ImportedAttachment,
    material: NativeMaterial,
}

/// Fits every clothing part of a GLB to the single model of `source` and writes
/// the result as `revision` at `output`, with the source payloads copied raw.
/// Each part becomes an attachment under `{package}/clothes/{name}` with a
/// plain white material and layer depth 50. `locks` gives new revisions to
/// locked dependency packages, as in a package rewrite.
pub fn fit_clothes_package(
    source: &ValidatedPackage,
    base_package: &ValidatedPackage,
    glb: &[u8],
    output: &Path,
    revision: &str,
    locks: &BTreeMap<PackageId, String>,
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    let mut header = source.manifest.clone();
    if header.revision == revision {
        return Err(AssetError::data(revision, "a rewrite needs a new revision"));
    }
    header.revision = revision.to_string();
    for (id, locked) in locks {
        let slot = header
            .dependencies
            .get_mut(id)
            .ok_or_else(|| AssetError::data(id, "the package does not lock this package"))?;
        *slot = locked.clone();
    }

    let model_id = single_model_id(&base_package.manifest)?;
    let imported = base_package.load_model(&model_id)?;
    let base = &imported.base;
    if let Some(declared) = source.manifest.model_digests.get(&model_id)
        && *declared != base.digest
    {
        return Err(AssetError::data(
            &model_id,
            "the source pack declares a different digest for the base model",
        ));
    }
    let parts = human_clothes::glb_input::parse_clothing_glb(
        glb,
        &human_clothes::glb_input::GlbLimits {
            file_bytes: limits.file_bytes,
            max_vertices: limits.vertices,
            max_polygons: limits.polygons,
        },
    )
    .map_err(from_human)?;
    let package = source.manifest.id.as_str().to_string();

    let mut prepared: Vec<PreparedPart> = Vec::new();
    for (name, mesh) in &parts {
        if !valid_slug(name) {
            return Err(AssetError::data(
                name,
                "clothing part name must match [a-z0-9_-]+",
            ));
        }
        let asset_id = AssetId::new(format!("{package}/clothes/{name}")).map_err(from_human)?;
        if source.manifest.assets.contains_key(&asset_id) {
            return Err(AssetError::data(
                asset_id.as_str(),
                "asset already exists in source pack",
            ));
        }
        let material_id =
            AssetId::new(format!("{package}/materials/{name}")).map_err(from_human)?;
        if source.manifest.assets.contains_key(&material_id) {
            return Err(AssetError::data(
                material_id.as_str(),
                "asset already exists in source pack",
            ));
        }
        let fitted = human_clothes::fit_clothing(base, mesh, "Body").map_err(from_human)?;
        let attachment = imported_attachment(&asset_id, base, mesh, &fitted, &material_id, 50)?;
        let material = NativeMaterial {
            id: material_id.clone(),
            color_srgba: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.8,
            metallic: 0.0,
            double_sided: false,
            alpha_blend: false,
            color_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            alpha_cutoff: None,
            flip_normal_y: false,
            diagnostics: vec![
                "Fitted from GLB by fit-clothes; no textures in this build.".to_string(),
            ],
        };
        prepared.push(PreparedPart {
            asset_id,
            material_id,
            attachment,
            material,
        });
    }

    let mut writer = PackageWriter::new(output, header, limits, &[source.root().to_path_buf()])?;
    let mut copied: BTreeSet<String> = BTreeSet::new();
    for entry in &source.manifest.payloads {
        // The writer makes the catalog, the provenance, and the report itself.
        if matches!(
            entry.kind,
            PayloadKind::Catalog | PayloadKind::Provenance | PayloadKind::Report
        ) {
            continue;
        }
        let bytes = source.read_payload(&entry.path)?;
        // Binary payloads arrive packed; the writer packs them again, so copy the
        // unpacked container bytes (a format 1 payload is already unpacked).
        let bytes = if entry.kind.is_binary() {
            codec::unpack(&bytes, limits)?.into_owned()
        } else {
            bytes
        };
        writer.write(&entry.path, entry.kind, &bytes)?;
        copied.insert(entry.path.clone());
    }

    let mut catalog = source.catalog.clone();
    catalog.packages.clear();
    let count = prepared.len();
    for (index, part) in prepared.iter().enumerate() {
        let mut slot = index;
        while copied.contains(&format!("attachments/fit-{slot}.hbin"))
            || copied.contains(&format!("materials/fit-{slot}.json"))
        {
            slot += 1;
        }
        let attachment_path = format!("attachments/fit-{slot}.hbin");
        let material_path = format!("materials/fit-{slot}.json");
        writer.write(
            &attachment_path,
            PayloadKind::Attachment,
            &codec::attachment::encode_attachment(&part.attachment)?,
        )?;
        writer.write_json(&material_path, PayloadKind::Material, &part.material)?;
        copied.insert(attachment_path.clone());
        copied.insert(material_path.clone());
        writer.manifest.assets.insert(
            part.asset_id.clone(),
            AssetLocation {
                kind: AssetKind::Attachment,
                payloads: vec![attachment_path],
                dependencies: vec![model_id.clone(), part.material_id.clone()],
            },
        );
        writer.manifest.assets.insert(
            part.material_id.clone(),
            AssetLocation {
                kind: AssetKind::Material,
                payloads: vec![material_path],
                dependencies: Vec::new(),
            },
        );
        catalog.attachments.insert(
            part.asset_id.clone(),
            AttachmentEntry {
                compatibility: CompatibleAsset {
                    models: BTreeSet::from([base.digest]),
                },
                slots: BTreeSet::from([AttachmentSlot::Clothes]),
                default_material: part.material_id.clone(),
                z_depth: 50,
            },
        );
        catalog.materials.insert(part.material_id.clone());
    }

    let mut provenance: Provenance =
        serde_json::from_slice(&source.read_payload("provenance.json")?)?;
    let evidence = source
        .manifest
        .payloads
        .iter()
        .find(|entry| entry.kind == PayloadKind::Notice)
        .map(|entry| entry.path.clone())
        .ok_or_else(|| AssetError::data("provenance", "the source pack has no license notice"))?;
    provenance.inputs.push(SourceFile {
        root: "fit-clothes".to_string(),
        path: "clothing.glb".to_string(),
        bytes: glb.len() as u64,
        digest: ContentDigest::of(glb),
        license: "author asset supplied to fit-clothes".to_string(),
        license_evidence: evidence,
    });
    let mut report: ImportReport =
        serde_json::from_slice(&source.read_payload("import-report.json")?)?;
    *report.counts.entry("attachments".to_string()).or_insert(0) += count;
    *report.counts.entry("materials".to_string()).or_insert(0) += count;
    report.diagnostics.push(format!(
        "Fitted {count} clothing part(s) from GLB with human_clothes {revision}."
    ));
    writer.finish(&catalog, &provenance, &report)
}

/// One generated garment prepared for writing by [`build_generated_wardrobe`].
struct PreparedGarment {
    name: String,
    asset_id: AssetId,
    material_id: AssetId,
    attachment: ImportedAttachment,
    material: NativeMaterial,
    z_depth: i32,
}

/// Generates the trousers, shoes, tunic, belt, and buckle, fits them to the hm08
/// base of `core`, paints their texture programs, and writes a fresh wardrobe
/// pack at `output` and `revision`. When a previous wardrobe pack is given, its
/// short hair, afro, and male-generic proxy (with their materials and textures)
/// carry over; the casual suit and the outer coat do not.
/// Clones one hair material of a source pack with its color texture recolored to blonde.
///
/// Returns `None` when the source material has no color texture. The clone
/// keeps every other material field and gains a diagnostics note; the
/// provenance entry names the source texture payload it was derived from.
fn blonde_material_clone(
    source: &ValidatedPackage,
    source_material_id: &AssetId,
    package: &str,
    new_tail: &str,
) -> AssetResult<Option<(NativeMaterial, Vec<u8>, SourceFile)>> {
    let mut material = source.load_material(source_material_id)?;
    let Some(texture_path) = material.color_texture.clone() else {
        return Ok(None);
    };
    let source_png = source.read_payload(&texture_path)?;
    let blonde_png = recolor_hair_blonde(&source_png)?;
    let entry = source
        .manifest
        .payloads
        .iter()
        .find(|entry| entry.path == texture_path)
        .ok_or_else(|| AssetError::data(&texture_path, "payload is not in the manifest"))?;
    let provenance = SourceFile {
        root: source.manifest.id.as_str().to_string(),
        path: entry.path.clone(),
        bytes: entry.bytes,
        digest: entry.digest,
        license: "CC0-1.0".to_string(),
        license_evidence: "notices/generated.txt".to_string(),
    };
    material.id = AssetId::new(format!("{package}/materials/{new_tail}")).map_err(from_human)?;
    material.color_texture = Some(format!("textures/{}.png", ContentDigest::of(&blonde_png)));
    material.diagnostics.push(
        "Blonde variant: the color texture is recolored from the source hair texture, preserving its shading and alpha."
            .to_string(),
    );
    Ok(Some((material, blonde_png, provenance)))
}

/// Recolors a hair color texture to blonde, preserving shading and alpha.
///
/// Opaque pixels keep their luminance order: the darkest strand shading
/// maps to a dark blonde and the brightest highlight to a light blonde.
/// Fully transparent pixels stay unchanged, so card edges and cutouts are
/// untouched. The image must decode as 8-bit RGB or RGBA.
fn recolor_hair_blonde(png_bytes: &[u8]) -> AssetResult<Vec<u8>> {
    use std::io::Cursor;
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|error| {
        AssetError::data(
            "hair texture",
            format!("cannot decode the hair texture: {error}"),
        )
    })?;
    let mut buffer = vec![
        0u8;
        reader.output_buffer_size().ok_or_else(|| {
            AssetError::data("hair texture", "the hair texture has no output size")
        })?
    ];
    let frame = reader.next_frame(&mut buffer).map_err(|error| {
        AssetError::data(
            "hair texture",
            format!("cannot decode the hair texture: {error}"),
        )
    })?;
    if frame.bit_depth != png::BitDepth::Eight {
        return Err(AssetError::data(
            "hair texture",
            "the hair texture is not 8-bit",
        ));
    }
    let channels = match frame.color_type {
        png::ColorType::Grayscale | png::ColorType::Indexed => 1usize,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
    };
    let (width, height) = (frame.width, frame.height);
    let luminance = |pixel: &[u8]| -> f32 {
        (0.2126 * f32::from(pixel[0]) + 0.7152 * f32::from(pixel[1]) + 0.0722 * f32::from(pixel[2]))
            / 255.0
    };
    let mut luminances: Vec<f32> = Vec::new();
    for pixel in buffer.chunks_exact(channels) {
        if channels < 4 || pixel[3] > 0 {
            luminances.push(luminance(pixel));
        }
    }
    if luminances.is_empty() {
        return Err(AssetError::data(
            "hair texture",
            "the hair texture has no opaque pixels",
        ));
    }
    luminances.sort_by(f32::total_cmp);
    let reference = luminances[(luminances.len() * 95) / 100].max(1e-6);
    let dark = [0.38f32, 0.26, 0.10];
    let light = [0.93f32, 0.80, 0.55];
    for pixel in buffer.chunks_exact_mut(channels) {
        if channels == 4 && pixel[3] == 0 {
            continue;
        }
        let t = (luminance(pixel) / reference).clamp(0.0, 1.0);
        let shade = 0.45 + 0.55 * t;
        for channel in 0..3 {
            let base = dark[channel] + (light[channel] - dark[channel]) * t;
            pixel[channel] = (base * shade * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    let mut out: Vec<u8> = Vec::new();
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut out), width, height);
        encoder.set_color(frame.color_type);
        encoder.set_depth(frame.bit_depth);
        let mut writer = encoder.write_header().map_err(|error| {
            AssetError::data(
                "hair texture",
                format!("cannot encode the blonde hair texture: {error}"),
            )
        })?;
        writer.write_image_data(&buffer).map_err(|error| {
            AssetError::data(
                "hair texture",
                format!("cannot encode the blonde hair texture: {error}"),
            )
        })?;
    }
    Ok(out)
}

pub fn build_generated_wardrobe(
    core: &ValidatedPackage,
    wardrobe_source: Option<&ValidatedPackage>,
    hair_source: Option<&ValidatedPackage>,
    output: &Path,
    revision: &str,
    limits: &PackageLimits,
) -> AssetResult<ValidatedPackage> {
    let model_id = single_model_id(&core.manifest)?;
    let imported = core.load_model(&model_id)?;
    let base = imported.base.clone();
    let wardrobe_package: PackageId = match wardrobe_source {
        Some(source) => source.manifest.id.clone(),
        None => PackageId::new("human.wardrobe").map_err(from_human)?,
    };
    let package = wardrobe_package.as_str().to_string();

    let trousers_mesh = human_clothes::generators::trousers(
        &base,
        &human_clothes::generators::TrousersOptions::default(),
    )
    .map_err(from_human)?;
    let shoes_mesh = human_clothes::generators::shoes(
        &base,
        &human_clothes::generators::ShoesOptions::default(),
    )
    .map_err(from_human)?;
    let (tunic_mesh, _belt_ids) = human_clothes::generators::tunic(
        &base,
        &human_clothes::generators::TunicOptions::default(),
    )
    .map_err(from_human)?;
    let belt_mesh =
        human_clothes::generators::belt(&base, &human_clothes::generators::BeltOptions::default())
            .map_err(from_human)?;
    let buckle_mesh = human_clothes::generators::buckle(
        &base,
        &human_clothes::generators::BuckleOptions::default(),
    )
    .map_err(from_human)?;
    let garment_meshes: Vec<(&str, ClothingMesh, &str, i32)> = vec![
        ("trousers", trousers_mesh, "Leg", 40),
        ("shoes", shoes_mesh, "Foot", 80),
        ("tunic", tunic_mesh, "Torso", 50),
        ("belt", belt_mesh, "Torso", 60),
        ("buckle", buckle_mesh, "Body", 70),
    ];

    // Paint each garment program once at seed 1. The images go to the pack under
    // their content digest; the runtime never runs these programs.
    let mut painted_textures: Vec<(String, Vec<u8>)> = Vec::new();
    let mut texture_paths: BTreeMap<String, (String, String)> = BTreeMap::new();
    for program in human_clothes::programs::ALL {
        let painted = human_face::paint_program(&human_face::PaintJob {
            name: program.name,
            program: program.bytes,
            digest: program.digest(),
            seed: 1,
            inputs: &[],
            work_limit: None,
        })
        .map_err(from_human)?;
        let normal_rgba = painted.normal.clone().ok_or_else(|| {
            AssetError::data(program.name, "the garment program produced no normal map")
        })?;
        let color_png =
            human_face::png(painted.width, painted.height, &painted.rgba).map_err(from_human)?;
        let normal_png =
            human_face::png(painted.width, painted.height, &normal_rgba).map_err(from_human)?;
        let color_path = format!("textures/{}.png", ContentDigest::of(&color_png));
        let normal_path = format!("textures/{}.png", ContentDigest::of(&normal_png));
        if !painted_textures.iter().any(|(path, _)| path == &color_path) {
            painted_textures.push((color_path.clone(), color_png));
        }
        if !painted_textures
            .iter()
            .any(|(path, _)| path == &normal_path)
        {
            painted_textures.push((normal_path.clone(), normal_png));
        }
        texture_paths.insert(program.name.to_string(), (color_path, normal_path));
    }

    let mut prepared: Vec<PreparedGarment> = Vec::new();
    for (name, mesh, dimension, z_depth) in &garment_meshes {
        let asset_id = AssetId::new(format!("{package}/clothes/{name}")).map_err(from_human)?;
        let material_id =
            AssetId::new(format!("{package}/materials/{name}")).map_err(from_human)?;
        let fitted = human_clothes::fit_clothing(&base, mesh, dimension).map_err(from_human)?;
        let attachment =
            imported_attachment(&asset_id, &base, mesh, &fitted, &material_id, *z_depth)?;
        let (color_texture, normal_texture) = texture_paths
            .get(&**name)
            .map(|(color, normal)| (Some(color.clone()), Some(normal.clone())))
            .unwrap_or((None, None));
        let material = default_materials(&material_id, name, color_texture, normal_texture);
        prepared.push(PreparedGarment {
            name: name.to_string(),
            asset_id,
            material_id,
            attachment,
            material,
            z_depth: *z_depth,
        });
    }

    // Copy-through of the hair and the proxy from a previous wardrobe pack: their
    // payloads, asset locations, catalog entries, materials, and material textures.
    let mut catalog = HumanCatalog::default();
    let mut copied_payloads: BTreeSet<String> = BTreeSet::new();
    let mut copied_assets: Vec<(AssetId, AssetLocation)> = Vec::new();
    let mut copied_attachments = 0usize;
    let mut copied_materials = 0usize;
    // Blonde variants of the short and long hair: source materials cloned
    // with their color textures recolored to blonde, plus the provenance
    // entries of the source textures. Built here, written with the pack.
    let mut blonde_variants: Vec<(NativeMaterial, Vec<u8>, SourceFile)> = Vec::new();
    if let Some(source) = wardrobe_source {
        let wanted: Vec<AssetId> = ["hair/short", "hair/afro", "proxies/male-generic"]
            .iter()
            .map(|tail| AssetId::new(format!("{package}/{tail}")))
            .collect::<Result<Vec<_>, _>>()
            .map_err(from_human)?;
        let mut material_ids: BTreeSet<AssetId> = BTreeSet::new();
        for id in &wanted {
            let Some(location) = source.manifest.assets.get(id).cloned() else {
                continue;
            };
            for path in &location.payloads {
                copied_payloads.insert(path.clone());
            }
            copied_assets.push((id.clone(), location.clone()));
            match location.kind {
                AssetKind::Attachment => {
                    if let Some(entry) = source.catalog.attachments.get(id).cloned() {
                        material_ids.insert(entry.default_material.clone());
                        catalog.attachments.insert(id.clone(), entry);
                        copied_attachments += 1;
                    }
                }
                AssetKind::Proxy => {
                    if let Some(entry) = source.catalog.proxies.get(id).cloned() {
                        catalog.proxies.insert(id.clone(), entry);
                    }
                }
                _ => {}
            }
        }
        for material_id in &material_ids {
            let Some(location) = source.manifest.assets.get(material_id).cloned() else {
                continue;
            };
            for path in &location.payloads {
                copied_payloads.insert(path.clone());
            }
            copied_assets.push((material_id.clone(), location));
            catalog.materials.insert(material_id.clone());
            copied_materials += 1;
            let material = source.load_material(material_id)?;
            for texture in [
                material.color_texture.clone(),
                material.normal_texture.clone(),
                material.occlusion_texture.clone(),
            ]
            .into_iter()
            .flatten()
            {
                payload_kind(&source.manifest, &texture)?;
                copied_payloads.insert(texture);
            }
        }
        let short_id = AssetId::new(format!("{package}/hair/short")).map_err(from_human)?;
        if let Some(entry) = source.catalog.attachments.get(&short_id).cloned()
            && let Some(variant) = blonde_material_clone(
                source,
                &entry.default_material,
                &package,
                "hair-short-blonde",
            )?
        {
            blonde_variants.push(variant);
        }
    }

    if let Some(source) = hair_source {
        let long_material = AssetId::new(format!("{}/materials/long", source.manifest.id.as_str()))
            .map_err(from_human)?;
        if source.manifest.assets.contains_key(&long_material)
            && let Some(variant) =
                blonde_material_clone(source, &long_material, &package, "hair-long-blonde")?
        {
            blonde_variants.push(variant);
        }
    }

    let dependencies = match wardrobe_source {
        Some(source) => source.manifest.dependencies.clone(),
        None => BTreeMap::from([(core.manifest.id.clone(), core.manifest.revision.clone())]),
    };
    let header = PackageManifest {
        id: wardrobe_package.clone(),
        revision: revision.to_string(),
        format_major: FORMAT_MAJOR,
        generation_profile: "human-default".to_string(),
        content_digest: ContentDigest([0; 32]),
        dependencies,
        model_digests: BTreeMap::from([(model_id.clone(), base.digest)]),
        assets: BTreeMap::new(),
        payloads: Vec::new(),
    };
    let mut source_roots = vec![core.root().to_path_buf()];
    if let Some(source) = wardrobe_source {
        source_roots.push(source.root().to_path_buf());
    }
    if let Some(source) = hair_source {
        source_roots.push(source.root().to_path_buf());
    }
    let mut writer = PackageWriter::new(output, header, limits, &source_roots)?;
    let mut used_paths: BTreeSet<String> = BTreeSet::new();
    if let Some(source) = wardrobe_source {
        for path in &copied_payloads {
            let kind = payload_kind(&source.manifest, path)?;
            let bytes = source.read_payload(path)?;
            // As in fit_clothes_package: copy unpacked container bytes for binary
            // payloads, because the writer packs binary payloads itself.
            let bytes = if kind.is_binary() {
                codec::unpack(&bytes, limits)?.into_owned()
            } else {
                bytes
            };
            writer.write(path, kind, &bytes)?;
            used_paths.insert(path.clone());
        }
    }
    for (path, bytes) in &painted_textures {
        writer.write(path, PayloadKind::Texture, bytes)?;
        used_paths.insert(path.clone());
    }
    for (material, blonde_png, _) in &blonde_variants {
        let texture_path = material.color_texture.clone().ok_or_else(|| {
            AssetError::data(material.id.as_str(), "blonde material has no color texture")
        })?;
        if !used_paths.contains(&texture_path) {
            writer.write(&texture_path, PayloadKind::Texture, blonde_png)?;
            used_paths.insert(texture_path.clone());
        }
        let tail = material
            .id
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_else(|| material.id.as_str());
        let mut material_path = format!("materials/generated-{tail}.json");
        let mut suffix = 0usize;
        while used_paths.contains(&material_path) {
            suffix += 1;
            material_path = format!("materials/generated-{tail}-{suffix}.json");
        }
        writer.write_json(&material_path, PayloadKind::Material, material)?;
        used_paths.insert(material_path.clone());
        writer.manifest.assets.insert(
            material.id.clone(),
            AssetLocation {
                kind: AssetKind::Material,
                payloads: vec![material_path],
                dependencies: Vec::new(),
            },
        );
        catalog.materials.insert(material.id.clone());
    }
    writer.write_json(
        "compatibility.json",
        PayloadKind::Compatibility,
        &vec![ModelCompatibility {
            id: model_id.clone(),
            digest: base.digest,
            logical_vertices: base.logical_positions.len(),
            decision: "Generated garments fitted to the hm08 rest pose by human_clothes. The fitting algorithm is ported from MakeClothes (MIT, Copyright (c) 2019 makehumancommunity) with the containing-triangle and automatic-hidden-vertex changes.".to_string(),
        }],
    )?;
    used_paths.insert("compatibility.json".to_string());
    let notice = format!(
        "The garments in this revision were generated by human_clothes (trousers, shoes, tunic, belt and buckle) and fitted to the hm08 base from {} (CC0).\n\nThe fitting method is ported from MakeClothes of the makehumancommunity community plugins (https://github.com/makehumancommunity/community-plugins-makeclothes), MIT License, Copyright (c) 2019 makehumancommunity.\n",
        core.manifest.id.as_str()
    );
    writer.write(
        "notices/generated.txt",
        PayloadKind::Notice,
        notice.as_bytes(),
    )?;
    used_paths.insert("notices/generated.txt".to_string());
    for (id, location) in &copied_assets {
        writer.manifest.assets.insert(id.clone(), location.clone());
    }

    for (index, garment) in prepared.iter().enumerate() {
        let mut attachment_path = format!("attachments/generated-{}.hbin", garment.name);
        let mut attachment_suffix = index;
        while used_paths.contains(&attachment_path) {
            attachment_suffix += 1;
            attachment_path = format!(
                "attachments/generated-{}-{attachment_suffix}.hbin",
                garment.name
            );
        }
        let mut material_path = format!("materials/generated-{}.json", garment.name);
        let mut material_suffix = index;
        while used_paths.contains(&material_path) {
            material_suffix += 1;
            material_path = format!(
                "materials/generated-{}-{material_suffix}.json",
                garment.name
            );
        }
        writer.write(
            &attachment_path,
            PayloadKind::Attachment,
            &codec::attachment::encode_attachment(&garment.attachment)?,
        )?;
        writer.write_json(&material_path, PayloadKind::Material, &garment.material)?;
        used_paths.insert(attachment_path.clone());
        used_paths.insert(material_path.clone());
        writer.manifest.assets.insert(
            garment.asset_id.clone(),
            AssetLocation {
                kind: AssetKind::Attachment,
                payloads: vec![attachment_path],
                dependencies: vec![model_id.clone(), garment.material_id.clone()],
            },
        );
        writer.manifest.assets.insert(
            garment.material_id.clone(),
            AssetLocation {
                kind: AssetKind::Material,
                payloads: vec![material_path],
                dependencies: Vec::new(),
            },
        );
        catalog.attachments.insert(
            garment.asset_id.clone(),
            AttachmentEntry {
                compatibility: CompatibleAsset {
                    models: BTreeSet::from([base.digest]),
                },
                slots: BTreeSet::from([AttachmentSlot::Clothes]),
                default_material: garment.material_id.clone(),
                z_depth: garment.z_depth,
            },
        );
        catalog.materials.insert(garment.material_id.clone());
    }

    let mut inputs: Vec<SourceFile> = Vec::new();
    let model_location = core
        .manifest
        .assets
        .get(&model_id)
        .ok_or_else(|| AssetError::data(model_id.as_str(), "the core model asset is absent"))?;
    for path in &model_location.payloads {
        let entry = core
            .manifest
            .payloads
            .iter()
            .find(|entry| &entry.path == path)
            .ok_or_else(|| AssetError::data(path, "payload is not in the manifest"))?;
        inputs.push(SourceFile {
            root: core.manifest.id.as_str().to_string(),
            path: entry.path.clone(),
            bytes: entry.bytes,
            digest: entry.digest,
            license: "CC0-1.0".to_string(),
            license_evidence: "notices/generated.txt".to_string(),
        });
    }
    for program in human_clothes::programs::ALL {
        inputs.push(SourceFile {
            root: "human_clothes".to_string(),
            path: format!("programs/{}.iprop", program.name),
            bytes: program.bytes.len() as u64,
            digest: program.digest(),
            license: "MIT (this project)".to_string(),
            license_evidence: "notices/generated.txt".to_string(),
        });
    }
    for (_, _, source_file) in &blonde_variants {
        inputs.push(source_file.clone());
    }
    let provenance = Provenance {
        importer: "human_clothes 0.5.0".to_string(),
        source_revision: Some(core.manifest.revision.clone()),
        inputs,
        coordinate_policy: "meters, RH +Y up, +Z human forward; source_units_to_meters=1"
            .to_string(),
    };
    let report = ImportReport {
        complete: true,
        counts: BTreeMap::from([
            ("attachments".to_string(), 5 + copied_attachments),
            (
                "materials".to_string(),
                5 + copied_materials + blonde_variants.len(),
            ),
            (
                "textures".to_string(),
                painted_textures.len() + blonde_variants.len(),
            ),
        ]),
        imported: vec![
            "Generated trousers, shoes, tunic, belt and buckle fitted with human_clothes."
                .to_string(),
        ],
        unsupported: vec!["Casual-suit and outer-coat are not in this revision.".to_string()],
        diagnostics: Vec::new(),
    };
    writer.finish(&catalog, &provenance, &report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_clothes::FittedVertex;
    use human_core::{
        Vec2, Vec3,
        geometry::{Corner, Polygon},
    };

    /// A one-triangle body and clothing triangle with identity fitted bindings.
    #[test]
    fn imported_attachment_validates_the_synthetic_triangle() {
        let polygon = Polygon {
            corners: vec![
                Corner {
                    logical_vertex: 0,
                    uv: 0,
                },
                Corner {
                    logical_vertex: 1,
                    uv: 1,
                },
                Corner {
                    logical_vertex: 2,
                    uv: 2,
                },
            ],
            group: "body".to_string(),
        };
        let base = BaseModel {
            id: AssetId::new("test.core/models/base").unwrap(),
            digest: ContentDigest::of(b"synthetic base"),
            logical_positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            uvs: vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
            ],
            polygons: vec![polygon.clone()],
            groups: BTreeMap::from([("body".to_string(), vec![0, 1, 2])]),
            visible_body_vertices: vec![0, 1, 2],
        };
        let mesh = ClothingMesh {
            positions: base.logical_positions.clone(),
            uvs: base.uvs.clone(),
            polygons: vec![polygon],
            groups: BTreeMap::from([("body".to_string(), vec![0, 1, 2])]),
        };
        let fitted = FittedClothing {
            bindings: vec![
                FittedVertex {
                    vertices: [0, 1, 2],
                    weights: [1.0, 0.0, 0.0],
                    offset: Vec3::ZERO,
                },
                FittedVertex {
                    vertices: [0, 1, 2],
                    weights: [0.0, 1.0, 0.0],
                    offset: Vec3::ZERO,
                },
                FittedVertex {
                    vertices: [0, 1, 2],
                    weights: [0.0, 0.0, 1.0],
                    offset: Vec3::ZERO,
                },
            ],
            scale: [None, None, None],
            delete_vertices: Vec::new(),
        };
        let asset_id = AssetId::new("test.core/clothes/triangle").unwrap();
        let material_id = AssetId::new("test.core/materials/triangle").unwrap();
        let attachment =
            imported_attachment(&asset_id, &base, &mesh, &fitted, &material_id, 50).unwrap();
        assert_eq!(attachment.base_digest, base.digest);
        assert_eq!(attachment.references.len(), 3);
        codec::attachment::validate_attachment(&attachment, base.logical_positions.len()).unwrap();
    }

    #[test]
    fn blonde_recolor_preserves_alpha_and_lightens() {
        use std::io::Cursor;
        let pixels: [u8; 8] = [30, 20, 15, 255, 90, 70, 60, 128];
        let mut png_bytes: Vec<u8> = Vec::new();
        {
            let mut encoder = png::Encoder::new(Cursor::new(&mut png_bytes), 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
        }
        let blonde = recolor_hair_blonde(&png_bytes).unwrap();
        let mut decoder = png::Decoder::new(Cursor::new(&blonde));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().unwrap();
        let mut out = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut out).unwrap();
        assert_eq!(out[3], 255);
        assert_eq!(out[7], 128);
        let before = 0.2126 * 30.0 + 0.7152 * 20.0 + 0.0722 * 15.0;
        let after =
            0.2126 * f32::from(out[0]) + 0.7152 * f32::from(out[1]) + 0.0722 * f32::from(out[2]);
        assert!(
            after > before,
            "blonde must be lighter than the dark source"
        );
        assert!(
            f32::from(out[0]) > f32::from(out[2]),
            "blonde keeps more red than blue"
        );
    }
}

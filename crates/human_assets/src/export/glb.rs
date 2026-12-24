//! Binary glTF 2.0 output: static meshes, or meshes with a four-influence skin and adapted clips.
use super::{
    COAT_ROUGHNESS, MaterialTexture, ResolvedMaterial, SUBSURFACE_SCALE, THICKNESS_SCALE,
    srgb_to_linear,
};
use crate::{AssetError, AssetResult};
use human_core::{
    ContentDigest, Vec3,
    export::{BakedClip, ExportHuman, ExportMesh, ExportRig},
    hair::HairKind,
    rig::{LocalTransform, gpu4_weights, validate_gpu_capacity},
};
use human_face::MapKind;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const FLOAT: u32 = 5126;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
/// A track that stays this close to the initial node value is not written.
const STATIC_TRACK_TOLERANCE: f32 = 1e-7;

/// Facts about a written GLB, for reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlbSummary {
    pub bytes: usize,
    pub meshes: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub materials: usize,
    pub textures: usize,
    /// Zero for a static file.
    pub joints: usize,
    pub animations: Vec<String>,
    pub gpu4_max_discarded_weight: f32,
    pub gpu4_total_discarded_weight: f32,
    /// Surfaces without a visible triangle. glTF cannot store an empty primitive.
    pub skipped_empty_meshes: Vec<String>,
}

fn invalid(message: impl ToString) -> AssetError {
    AssetError::data("GLB export", message)
}

#[derive(Default)]
struct Builder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut view = json!({
            "buffer": 0,
            "byteOffset": self.bin.len(),
            "byteLength": bytes.len(),
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.bin.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(&mut self, view: usize, component: u32, count: usize, kind: &str) -> usize {
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.accessors.len() - 1
    }

    fn floats(
        &mut self,
        values: impl IntoIterator<Item = f32>,
        width: usize,
        kind: &str,
        target: Option<u32>,
        bounds: bool,
    ) -> usize {
        let values: Vec<f32> = values.into_iter().collect();
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, target);
        let index = self.accessor(view, FLOAT, values.len() / width, kind);
        if bounds && !values.is_empty() {
            let mut min = vec![f32::INFINITY; width];
            let mut max = vec![f32::NEG_INFINITY; width];
            for row in values.chunks_exact(width) {
                for (axis, value) in row.iter().enumerate() {
                    min[axis] = min[axis].min(*value);
                    max[axis] = max[axis].max(*value);
                }
            }
            self.accessors[index]["min"] = json!(min);
            self.accessors[index]["max"] = json!(max);
        }
        index
    }
}

/// glTF normal maps use +Y up. Convert a map that the package marks as flipped.
fn flip_green(bytes: &[u8]) -> AssetResult<Vec<u8>> {
    let error = |e: &dyn std::fmt::Display| invalid(format!("cannot convert a normal map: {e}"));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Palette and low-depth images become 8-bit channels. Transparency becomes alpha.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| error(&e))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| error(&"image is too large"))?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels).map_err(|e| error(&e))?;
    pixels.truncate(frame.buffer_size());
    let channels = match frame.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        // A map without a green channel has no direction to invert.
        png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => return Ok(bytes.to_vec()),
        other => return Err(error(&format!("unsupported color type {other:?}"))),
    };
    match frame.bit_depth {
        png::BitDepth::Eight => {
            for pixel in pixels.chunks_exact_mut(channels) {
                pixel[1] = 255 - pixel[1];
            }
        }
        png::BitDepth::Sixteen => {
            for pixel in pixels.chunks_exact_mut(channels * 2) {
                let green = u16::MAX - u16::from_be_bytes([pixel[2], pixel[3]]);
                pixel[2..4].copy_from_slice(&green.to_be_bytes());
            }
        }
        other => return Err(error(&format!("unsupported bit depth {other:?}"))),
    }
    let mut output = Vec::new();
    let mut encoder = png::Encoder::new(&mut output, frame.width, frame.height);
    encoder.set_color(frame.color_type);
    encoder.set_depth(frame.bit_depth);
    // The balanced level takes most of the export time for a small gain in size.
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| error(&e))?;
    writer.write_image_data(&pixels).map_err(|e| error(&e))?;
    writer.finish().map_err(|e| error(&e))?;
    Ok(output)
}

#[derive(Default)]
struct Textures {
    by_digest: BTreeMap<ContentDigest, usize>,
    images: Vec<Value>,
    textures: Vec<Value>,
    /// The material extensions that the file uses.
    extensions: BTreeSet<&'static str>,
}

impl Textures {
    fn add(
        &mut self,
        builder: &mut Builder,
        texture: &MaterialTexture,
        flip: bool,
    ) -> AssetResult<usize> {
        let mut bytes = texture.png()?;
        if flip {
            bytes = flip_green(&bytes)?.into();
        }
        let bytes: &[u8] = &bytes;
        let digest = ContentDigest::of(bytes);
        if let Some(index) = self.by_digest.get(&digest) {
            return Ok(*index);
        }
        let view = builder.view(bytes, None);
        self.images.push(json!({
            "bufferView": view,
            "mimeType": "image/png",
            "name": texture.path,
        }));
        self.textures
            .push(json!({ "sampler": 0, "source": self.images.len() - 1 }));
        self.by_digest.insert(digest, self.textures.len() - 1);
        Ok(self.textures.len() - 1)
    }
}

fn material_json(
    builder: &mut Builder,
    textures: &mut Textures,
    resolved: &ResolvedMaterial,
) -> AssetResult<Value> {
    let data = &resolved.material;
    let [r, g, b, a] = data.color_srgba;
    let mut pbr = json!({
        "baseColorFactor": [srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), a],
        "metallicFactor": data.metallic,
        "roughnessFactor": data.roughness,
    });
    if let Some(texture) = &resolved.color {
        pbr["baseColorTexture"] = json!({ "index": textures.add(builder, texture, false)? });
    }
    let mut material = json!({
        "name": data.id.as_str(),
        "pbrMetallicRoughness": pbr,
        "doubleSided": data.double_sided,
    });
    if let Some(texture) = &resolved.normal {
        material["normalTexture"] =
            json!({ "index": textures.add(builder, texture, data.flip_normal_y)? });
    }
    if let Some(texture) = &resolved.occlusion {
        material["occlusionTexture"] = json!({ "index": textures.add(builder, texture, false)? });
    }
    // The painted maps: the textures of glTF and of its material extensions read the
    // channels of the packed images.
    let maps = &resolved.maps;
    let mut extensions: Vec<(&'static str, Value)> = Vec::new();
    if let Some(surface) = &maps.surface {
        let index = textures.add(builder, surface, false)?;
        if maps.has(MapKind::Roughness) {
            material["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
                json!({ "index": index });
            material["pbrMetallicRoughness"]["roughnessFactor"] = json!(1.0);
        }
        if maps.has(MapKind::Ao) && resolved.occlusion.is_none() {
            material["occlusionTexture"] = json!({ "index": index });
        }
        if maps.has(MapKind::Specular) {
            extensions.push((
                "KHR_materials_specular",
                json!({ "specularTexture": { "index": index } }),
            ));
        }
    }
    if let Some(coat) = &maps.coat {
        let index = textures.add(builder, coat, false)?;
        if maps.has(MapKind::Clearcoat) {
            let mut clearcoat = json!({
                "clearcoatFactor": 1.0,
                "clearcoatTexture": { "index": index },
                "clearcoatRoughnessFactor": COAT_ROUGHNESS,
            });
            if maps.has(MapKind::ClearcoatRoughness) {
                clearcoat["clearcoatRoughnessFactor"] = json!(1.0);
                clearcoat["clearcoatRoughnessTexture"] = json!({ "index": index });
            }
            extensions.push(("KHR_materials_clearcoat", clearcoat));
        }
        if maps.has(MapKind::Subsurface) {
            extensions.push((
                "KHR_materials_diffuse_transmission",
                json!({
                    "diffuseTransmissionFactor": SUBSURFACE_SCALE,
                    "diffuseTransmissionTexture": { "index": index },
                }),
            ));
        }
    }
    if let Some(thickness) = &maps.thickness
        && maps.has(MapKind::Thickness)
    {
        extensions.push((
            "KHR_materials_volume",
            json!({
                "thicknessFactor": THICKNESS_SCALE,
                "thicknessTexture": { "index": textures.add(builder, thickness, false)? },
            }),
        ));
    }
    if let Some(anisotropy) = &maps.anisotropy
        && maps.has(MapKind::Anisotropy)
    {
        extensions.push((
            "KHR_materials_anisotropy",
            json!({
                "anisotropyStrength": 1.0,
                "anisotropyTexture": { "index": textures.add(builder, anisotropy, false)? },
            }),
        ));
    }
    if !extensions.is_empty() {
        let mut object = serde_json::Map::new();
        for (name, value) in extensions {
            textures.extensions.insert(name);
            object.insert(name.into(), value);
        }
        material["extensions"] = Value::Object(object);
    }
    if let Some(cutoff) = data.alpha_cutoff {
        material["alphaMode"] = json!("MASK");
        material["alphaCutoff"] = json!(cutoff);
    } else if data.alpha_blend {
        material["alphaMode"] = json!("BLEND");
    }
    Ok(material)
}

fn node_transform(node: &mut Value, local: &LocalTransform) {
    node["translation"] = json!(local.translation.to_array());
    node["rotation"] = json!(local.rotation.to_array());
    if local.scale != Vec3::ONE {
        node["scale"] = json!(local.scale.to_array());
    }
}

/// Paths that a clip of the file moves away from the node value. A path that one clip
/// animates is written in each clip, so a player that changes clips gets no old value.
fn animated_paths(rig: &ExportRig, clips: &[BakedClip]) -> (Vec<bool>, Vec<bool>) {
    let mut translation = vec![false; rig.names.len()];
    let mut scale = vec![false; rig.names.len()];
    for sample in clips.iter().flat_map(|clip| &clip.samples) {
        for (joint, (local, initial)) in sample.iter().zip(&rig.pose_local).enumerate() {
            let differs = |a: human_core::Vec3, b: human_core::Vec3| {
                (a - b).abs().max_element() > STATIC_TRACK_TOLERANCE
            };
            translation[joint] |= differs(local.translation, initial.translation);
            scale[joint] |= differs(local.scale, initial.scale);
        }
    }
    (translation, scale)
}

fn animation_json(
    builder: &mut Builder,
    rig: &ExportRig,
    clip: &BakedClip,
    animated: &(Vec<bool>, Vec<bool>),
) -> AssetResult<Value> {
    if clip.rig_signature != rig.signature {
        return Err(invalid(format!(
            "{} was adapted for a different rig",
            clip.id
        )));
    }
    let joints = clip.samples.first().map_or(0, Vec::len);
    if clip.times.is_empty()
        || clip.times.len() != clip.samples.len()
        || joints == 0
        || joints > rig.names.len()
        || clip.samples.iter().any(|sample| sample.len() != joints)
        || clip.times.windows(2).any(|pair| pair[0] >= pair[1])
        || clip.samples.iter().flatten().any(|local| !local.is_valid())
    {
        return Err(invalid(format!("{} has invalid samples", clip.id)));
    }
    let input = builder.floats(clip.times.iter().copied(), 1, "SCALAR", None, true);
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    let mut channel = |builder: &mut Builder, joint: usize, path: &str, values: Vec<f32>| {
        let kind = if path == "rotation" { "VEC4" } else { "VEC3" };
        let width = if path == "rotation" { 4 } else { 3 };
        let output = builder.floats(values, width, kind, None, false);
        samplers.push(json!({ "input": input, "output": output, "interpolation": "LINEAR" }));
        channels.push(json!({
            "sampler": samplers.len() - 1,
            "target": { "node": joint, "path": path },
        }));
    };
    // A viewer knows no helper joints, so the file has a track for each of them.
    let helpers = rig.helpers();
    let own = (0..joints).map(|joint| (joint, joint, None));
    let driven = helpers
        .iter()
        .filter(|helper| helper.driver < joints)
        .map(|helper| (helper.joint, helper.driver, Some(helper)));
    for (joint, source, helper) in own.chain(driven) {
        let track = || {
            clip.samples.iter().map(move |sample| match helper {
                Some(helper) => helper.follow(&sample[source]),
                None => sample[source],
            })
        };
        if animated.0[source] {
            let values = track().flat_map(|l| l.translation.to_array()).collect();
            channel(builder, joint, "translation", values);
        }
        // Keep neighbour keys in the same hemisphere. A viewer then takes the short way round.
        let mut previous = None;
        let mut rotations = Vec::with_capacity(clip.samples.len() * 4);
        for local in track() {
            let mut rotation = local.rotation.normalize();
            if previous.is_some_and(|p: human_core::Quat| p.dot(rotation) < 0.0) {
                rotation = -rotation;
            }
            previous = Some(rotation);
            rotations.extend(rotation.to_array());
        }
        channel(builder, joint, "rotation", rotations);
        if animated.1[source] {
            let values = track().flat_map(|l| l.scale.to_array()).collect();
            channel(builder, joint, "scale", values);
        }
    }
    Ok(json!({
        "name": clip.name,
        "samplers": samplers,
        "channels": channels,
        "extras": {
            "asset": clip.id.as_str(),
            "variant": clip.variant.as_str(),
            "source_digest": clip.source_digest.to_string(),
            "adapter_version": clip.adapter_version,
            "duration": clip.duration,
            "root_motion": clip.root_motion,
            "cycle_translation": clip.cycle.translation.to_array(),
            "cycle_rotation": clip.cycle.rotation.to_array(),
        },
    }))
}

fn mesh_json(
    builder: &mut Builder,
    mesh: &ExportMesh,
    material: usize,
    skinned: bool,
    summary: &mut GlbSummary,
) -> AssetResult<Value> {
    let count = mesh.positions.len();
    if mesh.normals.len() != count
        || mesh.uvs.len() != count
        || !mesh.indices.len().is_multiple_of(3)
        || mesh.indices.iter().any(|index| *index as usize >= count)
        || mesh
            .positions
            .iter()
            .chain(&mesh.normals)
            .any(|v| !v.is_finite())
    {
        return Err(invalid(format!("{} has invalid geometry", mesh.name)));
    }
    let vec3 = |values: &[Vec3]| values.iter().flat_map(|v| v.to_array()).collect::<Vec<_>>();
    let mut attributes = json!({
        "POSITION": builder.floats(vec3(&mesh.positions), 3, "VEC3", Some(ARRAY_BUFFER), true),
        "NORMAL": builder.floats(
            mesh.normals.iter().flat_map(|v| v.normalize_or(Vec3::Y).to_array()),
            3,
            "VEC3",
            Some(ARRAY_BUFFER),
            false,
        ),
        "TEXCOORD_0": builder.floats(
            mesh.uvs.iter().flat_map(|v| v.to_array()),
            2,
            "VEC2",
            Some(ARRAY_BUFFER),
            false,
        ),
    });
    if HairKind::of_material(&mesh.material).is_some() {
        // The highlights follow the fibers. Every viewer gets the same frame for them.
        let geometry = human_core::geometry::RenderGeometry {
            positions: mesh.positions.clone(),
            normals: mesh.normals.clone(),
            uvs: mesh.uvs.clone(),
            indices: mesh.indices.clone(),
            ..Default::default()
        };
        attributes["TANGENT"] = json!(
            builder.floats(
                bevy_human_hair::strips::tangents(&geometry)
                    .into_iter()
                    .flatten(),
                4,
                "VEC4",
                Some(ARRAY_BUFFER),
                false,
            )
        );
    }
    if skinned {
        let skin = gpu4_weights(&mesh.weights)?;
        if skin.joints.len() != count {
            return Err(invalid(format!(
                "{} has incomplete skin weights",
                mesh.name
            )));
        }
        summary.gpu4_max_discarded_weight =
            summary.gpu4_max_discarded_weight.max(skin.max_discarded());
        summary.gpu4_total_discarded_weight += skin.total_discarded();
        let bytes: Vec<u8> = skin
            .joints
            .iter()
            .flatten()
            .flat_map(|joint| joint.to_le_bytes())
            .collect();
        let view = builder.view(&bytes, Some(ARRAY_BUFFER));
        attributes["JOINTS_0"] = json!(builder.accessor(view, UNSIGNED_SHORT, count, "VEC4"));
        attributes["WEIGHTS_0"] = json!(builder.floats(
            skin.weights.iter().flatten().copied(),
            4,
            "VEC4",
            Some(ARRAY_BUFFER),
            false,
        ));
    }
    let bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let view = builder.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
    let indices = builder.accessor(view, UNSIGNED_INT, mesh.indices.len(), "SCALAR");
    summary.vertices += count;
    summary.triangles += mesh.indices.len() / 3;
    Ok(json!({
        "name": mesh.name,
        "primitives": [{
            "attributes": attributes,
            "indices": indices,
            "material": material,
            "mode": 4,
        }],
    }))
}

/// Write one GLB. `materials` has one entry for each mesh of `human`, in the same order.
/// A human with a rig gets a skin with all joints and the four largest weights of each vertex.
/// Clips need a rig.
pub fn write_glb(
    human: &ExportHuman,
    materials: &[ResolvedMaterial],
    clips: &[BakedClip],
) -> AssetResult<(Vec<u8>, GlbSummary)> {
    if materials.len() != human.meshes.len() {
        return Err(invalid("each mesh needs one resolved material"));
    }
    if human.rig.is_none() && !clips.is_empty() {
        return Err(invalid("animation clips need a rig"));
    }
    let mut summary = GlbSummary::default();
    let mut builder = Builder::default();
    let mut textures = Textures::default();
    let mut nodes = Vec::new();
    let mut scene = Vec::new();
    let mut skins = Vec::new();
    if let Some(rig) = &human.rig {
        validate_gpu_capacity(rig.names.len())?;
        for (index, name) in rig.names.iter().enumerate() {
            let mut node = json!({ "name": name });
            node_transform(&mut node, &rig.pose_local[index]);
            let children: Vec<usize> = (0..rig.names.len())
                .filter(|child| rig.parents[*child] == Some(index as u32))
                .collect();
            if !children.is_empty() {
                node["children"] = json!(children);
            }
            if rig.parents[index].is_none() {
                scene.push(index);
            }
            nodes.push(node);
        }
        let binds = builder.floats(
            // glTF requires the exact fourth row 0, 0, 0, 1. A general inverse can miss it by one bit.
            rig.inverse_binds.iter().flat_map(|m| {
                let mut values = m.to_cols_array();
                (values[3], values[7], values[11], values[15]) = (0.0, 0.0, 0.0, 1.0);
                values
            }),
            16,
            "MAT4",
            None,
            false,
        );
        let mut skin = json!({
            "name": rig.asset.as_str(),
            "joints": (0..rig.names.len()).collect::<Vec<_>>(),
            "inverseBindMatrices": binds,
        });
        if let [root] = scene[..] {
            skin["skeleton"] = json!(root);
        }
        skins.push(skin);
        summary.joints = rig.names.len();
    }
    let mut meshes = Vec::new();
    let mut material_values = Vec::new();
    let mut material_slots: BTreeMap<String, usize> = BTreeMap::new();
    for (index, (mesh, material)) in human.meshes.iter().zip(materials).enumerate() {
        if mesh.indices.is_empty() {
            summary.skipped_empty_meshes.push(mesh.name.clone());
            continue;
        }
        // The body can have recipe surface values. Never share its material with a part.
        let key = format!("{}#{}", material.material.id, usize::from(index == 0));
        let slot = match material_slots.get(&key) {
            Some(slot) => *slot,
            None => {
                material_values.push(material_json(&mut builder, &mut textures, material)?);
                material_slots.insert(key, material_values.len() - 1);
                material_values.len() - 1
            }
        };
        meshes.push(mesh_json(
            &mut builder,
            mesh,
            slot,
            human.rig.is_some(),
            &mut summary,
        )?);
        let mut node = json!({ "name": format!("mesh.{}", mesh.name), "mesh": meshes.len() - 1 });
        if human.rig.is_some() {
            node["skin"] = json!(0);
        }
        scene.push(nodes.len());
        nodes.push(node);
    }
    if meshes.is_empty() {
        return Err(invalid("the human has no visible triangle"));
    }
    let mut animations = Vec::new();
    if let Some(rig) = &human.rig {
        let animated = animated_paths(rig, clips);
        for clip in clips {
            if summary.animations.contains(&clip.name) {
                return Err(invalid(format!("clip name {} occurs twice", clip.name)));
            }
            animations.push(animation_json(&mut builder, rig, clip, &animated)?);
            summary.animations.push(clip.name.clone());
        }
    }
    let identity = &human.identity;
    let mut root = json!({
        "asset": {
            "version": "2.0",
            "generator": format!("bevy-human {}", identity.generator),
            "extras": { "bevy_human": {
                "label": identity.label,
                "recipe": identity.recipe,
                "build_key": identity.build_key.to_string(),
                "model": identity.model.as_str(),
                "model_digest": identity.model_digest.to_string(),
                "packages": identity.packages.iter().map(|lock| json!({
                    "id": lock.package.as_str(),
                    "revision": lock.revision,
                    "content_digest": lock.digest.to_string(),
                })).collect::<Vec<_>>(),
                "coordinates": "meters, right-handed, +Y up, the human faces +Z",
                "rig": identity.rig.as_ref().map(|rig| json!({
                    "asset": rig.asset.as_str(),
                    "signature": rig.signature.to_string(),
                    "joints": rig.joints,
                    "canonical_joints": rig.canonical_joints,
                })),
                "skinning": human.rig.as_ref().map(|_| json!({
                    "profile": "gpu4",
                    "note": "Each vertex keeps its four largest weights. The values are normalized again.",
                    "max_discarded_weight": summary.gpu4_max_discarded_weight,
                    "total_discarded_weight": summary.gpu4_total_discarded_weight,
                })),
                "animation": (!animations.is_empty()).then(|| json!({
                    "adapter_version": identity.animation_adapter_version,
                    "note": "Clips are adapted to the fitted rig. They are not copies of the source clips.",
                })),
                "notices": identity.notices.iter().map(|notice| json!({
                    "package": notice.package.as_str(),
                    "path": notice.path,
                    "text": notice.text,
                })).collect::<Vec<_>>(),
            }},
        },
        "scene": 0,
        "scenes": [{ "name": identity.label, "nodes": scene }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": material_values,
        "accessors": builder.accessors,
        "bufferViews": builder.views,
    });
    if !textures.textures.is_empty() {
        root["samplers"] =
            json!([{ "magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497 }]);
        root["images"] = json!(textures.images);
        root["textures"] = json!(textures.textures);
        if !textures.extensions.is_empty() {
            root["extensionsUsed"] = json!(textures.extensions);
        }
    }
    if !skins.is_empty() {
        root["skins"] = json!(skins);
    }
    if !animations.is_empty() {
        root["animations"] = json!(animations);
    }
    while !builder.bin.len().is_multiple_of(4) {
        builder.bin.push(0);
    }
    root["buffers"] = json!([{ "byteLength": builder.bin.len() }]);
    let mut text = serde_json::to_vec(&root)?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + 8 + builder.bin.len();
    let length = |n: usize| u32::try_from(n).map_err(|_| AssetError::limit("GLB size"));
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(b"glTF");
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&length(total)?.to_le_bytes());
    bytes.extend_from_slice(&length(text.len())?.to_le_bytes());
    bytes.extend_from_slice(b"JSON");
    bytes.extend_from_slice(&text);
    bytes.extend_from_slice(&length(builder.bin.len())?.to_le_bytes());
    bytes.extend_from_slice(b"BIN\0");
    bytes.extend_from_slice(&builder.bin);
    summary.bytes = bytes.len();
    summary.meshes = root["meshes"].as_array().map_or(0, Vec::len);
    summary.materials = root["materials"].as_array().map_or(0, Vec::len);
    summary.textures = textures.textures.len();
    Ok((bytes, summary))
}

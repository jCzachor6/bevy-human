//! Build outputs: the baked file and GLB. The GLB is read back with an independent parser.
use human_assets::{
    PackageLimits, body_assets,
    codec::baked::{decode_baked, encode_baked},
    data::NativeMaterial,
    export::{
        Materials, ResolvedMaterial, body_material, glb::write_glb, notices, resolve_material,
    },
    generate::{assemble, capabilities, outfit_assets, pose_data, rig_assets},
    package::{merge_catalogs, packages_for_recipe, validate_png},
};
use human_core::{
    AssetId, ContentDigest, HumanRecipe, Mat4, Quat, Vec2, Vec3,
    animation::{ANIMATION_ADAPTER_VERSION, AdaptedClip, ClipVariant, adapt_clip},
    build::ResolvedHuman,
    export::{
        BakedClip, ExportHuman, ExportIdentity, ExportMesh, ExportNotice, ExportRig, RigIdentity,
        SourceLock, bake_clip, export_human,
    },
    geometry::Bounds,
    recipe::RootMotion,
    rig::{Influence, LocalTransform, UAL1_JOINT_NAMES, skin_position},
};
use std::{path::PathBuf, sync::Arc};

fn id(text: &str) -> AssetId {
    text.parse().unwrap()
}

/// Two joints and one quad. The upper joint owns the upper edge.
fn small_human() -> ExportHuman {
    let rest_local = vec![
        LocalTransform::default(),
        LocalTransform {
            translation: Vec3::new(0.0, 1.0, 0.0),
            ..Default::default()
        },
    ];
    let signature = ContentDigest::of(b"rig");
    let full = |bone| vec![Influence { bone, weight: 1.0 }];
    ExportHuman {
        identity: ExportIdentity {
            label: "small".into(),
            recipe: "{}".into(),
            build_key: ContentDigest::of(b"build"),
            generator: "0.0.0".into(),
            model: id("test.core/models/quad"),
            model_digest: ContentDigest::of(b"model"),
            packages: vec![SourceLock {
                package: "test.core".parse().unwrap(),
                revision: "r1".into(),
                digest: ContentDigest::of(b"package"),
            }],
            rig: Some(RigIdentity {
                asset: id("test.core/rigs/two"),
                signature,
                joints: 2,
                canonical_joints: 2,
            }),
            animation_adapter_version: 4,
            notices: vec![ExportNotice {
                package: "test.core".parse().unwrap(),
                path: "notices/license.txt".into(),
                text: "CC0".into(),
            }],
        },
        meshes: vec![ExportMesh {
            name: "body".into(),
            asset: None,
            material: id("test.core/materials/plain"),
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            normals: vec![Vec3::Z; 4],
            uvs: vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
            indices: vec![0, 1, 2, 0, 2, 3],
            weights: vec![
                full(0),
                full(0),
                vec![
                    Influence {
                        bone: 1,
                        weight: 0.75,
                    },
                    Influence {
                        bone: 0,
                        weight: 0.25,
                    },
                ],
                full(1),
            ],
        }],
        rig: Some(ExportRig {
            asset: id("test.core/rigs/two"),
            signature,
            names: vec!["root".into(), "tip".into()],
            parents: vec![None, Some(0)],
            inverse_binds: vec![
                Mat4::IDENTITY,
                Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
            ],
            pose_local: rest_local.clone(),
            rest_local,
            canonical_joints: 2,
        }),
        bounds: Bounds {
            min: Vec3::ZERO,
            max: Vec3::new(1.0, 1.0, 0.0),
        },
    }
}

fn plain_material() -> ResolvedMaterial {
    ResolvedMaterial {
        material: NativeMaterial {
            id: id("test.core/materials/plain"),
            color_srgba: [0.5, 1.0, 0.0, 0.5],
            roughness: 0.6,
            metallic: 0.1,
            double_sided: true,
            alpha_blend: true,
            color_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            alpha_cutoff: None,
            flip_normal_y: false,
            garment: None,
            diagnostics: Vec::new(),
        },
        color: None,
        normal: None,
        occlusion: None,
        maps: Default::default(),
    }
}

fn small_clip(human: &ExportHuman, variant: ClipVariant) -> AdaptedClip {
    let rig = human.rig.as_ref().unwrap();
    let key = |x: f32, turn: f32| {
        vec![
            LocalTransform {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Default::default()
            },
            LocalTransform {
                rotation: Quat::from_rotation_z(turn),
                ..rig.rest_local[1]
            },
        ]
    };
    AdaptedClip {
        id: id(&format!("test.core/animations/{}/Bend", variant.as_str())),
        source_name: "Bend".into(),
        variant,
        source_digest: ContentDigest::of(b"clip"),
        rig_signature: rig.signature,
        adapter_version: 4,
        duration: 1.0,
        times: vec![0.0, 0.5, 1.0],
        // The last turn is more than half a circle from the first one.
        samples: vec![key(0.0, 0.0), key(1.0, 2.0), key(2.0, 4.0)],
        rest_root: LocalTransform::default(),
        holds: Vec::new(),
    }
}

struct Glb {
    document: gltf::Gltf,
    json: serde_json::Value,
}

impl Glb {
    /// `gltf` validates the document. The JSON chunk is read again for `extras`.
    fn parse(bytes: &[u8]) -> Self {
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
            bytes.len()
        );
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(&bytes[16..20], b"JSON");
        Self {
            document: gltf::Gltf::from_slice(bytes).expect("valid glTF"),
            json: serde_json::from_slice(&bytes[20..20 + length]).unwrap(),
        }
    }
    fn blob(&self) -> &[u8] {
        self.document.blob.as_deref().unwrap()
    }
    /// The transforms of the joints without an animation.
    fn pose(&self, joints: usize) -> Vec<LocalTransform> {
        let nodes = self.document.nodes().take(joints);
        nodes
            .map(|node| {
                let (translation, rotation, scale) = node.transform().decomposed();
                LocalTransform {
                    translation: translation.into(),
                    rotation: Quat::from_array(rotation),
                    scale: scale.into(),
                }
            })
            .collect()
    }
    /// Sample one animation by linear interpolation, as a glTF viewer does.
    fn sample(&self, animation: &str, time: f32, joints: usize) -> Vec<LocalTransform> {
        let mut locals = self.pose(joints);
        let animation = self
            .document
            .animations()
            .find(|a| a.name() == Some(animation))
            .expect("animation exists");
        for channel in animation.channels() {
            let reader = channel.reader(|_| Some(self.blob()));
            let times: Vec<f32> = reader.read_inputs().unwrap().collect();
            let upper = times.partition_point(|t| *t <= time).min(times.len() - 1);
            let lower = upper.saturating_sub(1);
            let factor = if times[upper] > times[lower] {
                ((time - times[lower]) / (times[upper] - times[lower])).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let local = &mut locals[channel.target().node().index()];
            match reader.read_outputs().unwrap() {
                gltf::animation::util::ReadOutputs::Translations(values) => {
                    let values: Vec<Vec3> = values.map(Vec3::from).collect();
                    local.translation = values[lower].lerp(values[upper], factor);
                }
                gltf::animation::util::ReadOutputs::Rotations(values) => {
                    let values: Vec<Quat> = values.into_f32().map(Quat::from_array).collect();
                    // No sign correction: the file must already take the short way round.
                    local.rotation =
                        (values[lower] * (1.0 - factor) + values[upper] * factor).normalize();
                }
                gltf::animation::util::ReadOutputs::Scales(values) => {
                    let values: Vec<Vec3> = values.map(Vec3::from).collect();
                    local.scale = values[lower].lerp(values[upper], factor);
                }
                _ => panic!("unexpected animation output"),
            }
        }
        locals
    }
}

#[test]
fn a_baked_human_returns_unchanged_and_rejects_damaged_data() {
    let human = small_human();
    let bytes = encode_baked(&human).unwrap();
    let limits = PackageLimits::default();
    assert_eq!(decode_baked(&bytes, &limits).unwrap(), human);

    // A file without a rig has no weight sections.
    let fixed = human.clone().into_static().unwrap();
    assert_eq!(
        decode_baked(&encode_baked(&fixed).unwrap(), &limits).unwrap(),
        fixed
    );

    assert!(decode_baked(&bytes[..bytes.len() - 4], &limits).is_err());
    let small = PackageLimits {
        vertices: 3,
        ..PackageLimits::default()
    };
    assert_eq!(
        decode_baked(&bytes, &small).unwrap_err().code,
        "HUMAN_RESOURCE_LIMIT"
    );

    // The encoder refuses data that the decoder would reject.
    let mut broken = human.clone();
    broken.meshes[0].indices[5] = 4;
    assert!(encode_baked(&broken).is_err());
    let mut broken = human.clone();
    broken.meshes[0].weights[3][0].bone = 2;
    assert!(encode_baked(&broken).is_err());
    let mut broken = human.clone();
    broken.meshes[0].weights[2][0].weight = 0.5;
    assert!(encode_baked(&broken).is_err());
    let mut broken = human.clone();
    broken.rig.as_mut().unwrap().parents[1] = Some(1);
    assert!(encode_baked(&broken).is_err());
    let mut broken = human;
    broken.identity.rig.as_mut().unwrap().signature = ContentDigest::of(b"other");
    assert!(encode_baked(&broken).is_err());
}

#[test]
fn a_rigged_glb_has_a_valid_skin_material_and_named_clips() {
    let human = small_human();
    let clips: Vec<BakedClip> = vec![
        bake_clip(
            &small_clip(&human, ClipVariant::InPlace),
            RootMotion::InPlace,
        ),
        bake_clip(
            &small_clip(&human, ClipVariant::RootMotion),
            RootMotion::Preserve,
        ),
    ];
    let (bytes, summary) = write_glb(&human, &[plain_material()], &clips).unwrap();
    let glb = Glb::parse(&bytes);
    assert_eq!(summary.bytes, bytes.len());
    assert_eq!(summary.animations, ["Bend", "Bend_RM"]);
    assert_eq!(
        (summary.joints, summary.vertices, summary.triangles),
        (2, 4, 2)
    );

    let skin = glb.document.skins().next().unwrap();
    let names: Vec<_> = skin
        .joints()
        .map(|j| j.name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["root", "tip"]);
    let binds: Vec<_> = skin
        .reader(|_| Some(glb.blob()))
        .read_inverse_bind_matrices()
        .unwrap()
        .map(|m| Mat4::from_cols_array_2d(&m))
        .collect();
    assert_eq!(binds, human.rig.as_ref().unwrap().inverse_binds);

    let primitive = glb
        .document
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let reader = primitive.reader(|_| Some(glb.blob()));
    let joints: Vec<_> = reader.read_joints(0).unwrap().into_u16().collect();
    let weights: Vec<_> = reader.read_weights(0).unwrap().into_f32().collect();
    assert_eq!(joints[2], [1, 0, 0, 0]);
    assert_eq!(weights[2], [0.75, 0.25, 0.0, 0.0]);
    assert_eq!(reader.read_indices().unwrap().into_u32().count(), 6);

    let material = primitive.material();
    assert_eq!(material.alpha_mode(), gltf::material::AlphaMode::Blend);
    assert!(material.double_sided());
    let color = material.pbr_metallic_roughness().base_color_factor();
    // The factor is linear: sRGB 0.5 is 0.214.
    assert!((color[0] - 0.21404114).abs() < 1e-6 && color[1] == 1.0 && color[3] == 0.5);

    // The in-place clip keeps the root at its first key. The other clip keeps the travel.
    let rest = glb.sample("Bend", 1.0, 2);
    assert!(rest[0].translation.length() < 1e-6);
    let moved = glb.sample("Bend_RM", 1.0, 2);
    assert!((moved[0].translation - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-6);
    // The in-place root does not move, but the other clip moves it. Each clip then writes the
    // root position, so a player that changes clips does not keep the travel of the last clip.
    for animation in glb.json["animations"].as_array().unwrap() {
        let root_paths: Vec<_> = animation["channels"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|channel| channel["target"]["node"] == 0)
            .map(|channel| channel["target"]["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            root_paths,
            ["translation", "rotation"],
            "{}",
            animation["name"]
        );
    }
    // Between keys, plain interpolation of the stored values gives the adapted rotation.
    let expected = clips[0].samples[1][1]
        .rotation
        .slerp(clips[0].samples[2][1].rotation, 0.5);
    let middle = glb.sample("Bend", 0.75, 2)[1].rotation;
    assert!(middle.dot(expected).abs() > 0.999, "{middle} {expected}");
    assert!(middle.angle_between(expected) < 0.05);

    let extras = &glb.json["asset"]["extras"]["bevy_human"];
    assert_eq!(extras["skinning"]["profile"], "gpu4");
    assert_eq!(extras["packages"][0]["revision"], "r1");
    assert_eq!(extras["notices"][0]["text"], "CC0");
    assert_eq!(
        extras["rig"]["signature"],
        ContentDigest::of(b"rig").to_string()
    );
    assert_eq!(
        glb.json["animations"][1]["extras"]["root_motion"],
        "preserve"
    );
    assert_eq!(
        glb.json["animations"][0]["extras"]["cycle_translation"],
        serde_json::json!([2.0, 0.0, 0.0])
    );
}

#[test]
fn a_static_glb_has_posed_vertices_and_no_skin() {
    let mut human = small_human();
    human.rig.as_mut().unwrap().pose_local[1].rotation = Quat::from_rotation_z(90f32.to_radians());
    let fixed = human.clone().into_static().unwrap();
    // The upper-left vertex turns about the upper joint at (0, 1, 0): it does not move.
    // The upper-right vertex has 75 % of that turn and 25 % of the still root.
    assert!((fixed.meshes[0].positions[3] - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6);
    assert!((fixed.meshes[0].positions[2] - Vec3::new(0.25, 1.75, 0.0)).length() < 1e-6);
    let (bytes, summary) = write_glb(&fixed, &[plain_material()], &[]).unwrap();
    let glb = Glb::parse(&bytes);
    assert_eq!(summary.joints, 0);
    assert_eq!(glb.document.skins().count(), 0);
    assert_eq!(glb.document.nodes().count(), 1);
    assert!(glb.json["asset"]["extras"]["bevy_human"]["skinning"].is_null());
    // A clip cannot be written without a rig, or for a different rig.
    let clip = bake_clip(
        &small_clip(&human, ClipVariant::InPlace),
        RootMotion::InPlace,
    );
    assert!(write_glb(&fixed, &[plain_material()], std::slice::from_ref(&clip)).is_err());
    let mut other = clip.clone();
    other.rig_signature = ContentDigest::of(b"other");
    assert!(write_glb(&human, &[plain_material()], &[other]).is_err());
    assert!(write_glb(&human, &[plain_material()], &[clip.clone(), clip]).is_err());
    assert!(write_glb(&human, &[], &[]).is_err());
}

fn package_root() -> PathBuf {
    PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"))
}

struct Built {
    human: ExportHuman,
    materials: Vec<ResolvedMaterial>,
    clip: Option<AdaptedClip>,
    policy: RootMotion,
}

fn build(text: &str) -> Built {
    let limits = PackageLimits::default();
    let checked = HumanRecipe::from_json(text).unwrap();
    let packages = packages_for_recipe(&package_root(), &checked, &limits).unwrap();
    let catalog = merge_catalogs(&packages).unwrap();
    let model_id = checked.recipe().model.clone();
    let owner = packages
        .iter()
        .find(|package| package.catalog.models.contains_key(&model_id))
        .unwrap();
    let imported = owner.load_model(&model_id).unwrap();
    let targets = owner.load_targets(&model_id).unwrap();
    let assets = body_assets(&imported, &targets).unwrap();
    let outfit = outfit_assets(&packages, &checked, &imported.base).unwrap();
    let rig = rig_assets(&packages, &checked, &imported.base).unwrap();
    let (pose, expression, clip) = pose_data(&packages, &checked, &imported.base).unwrap();
    let mut resolved = ResolvedHuman::with_body(
        checked,
        Arc::new(catalog),
        Arc::new(imported.base.clone()),
        assets,
        &capabilities(),
    )
    .unwrap();
    resolved.outfit = Some(Arc::new(outfit));
    resolved.rig = rig.map(Arc::new);
    resolved.pose = pose.map(Arc::new);
    resolved.expression = expression.map(Arc::new);
    resolved.clip = clip.map(Arc::new);
    let generated = assemble(&resolved, None).unwrap().core.generated;
    let human = export_human(
        &resolved,
        &generated,
        body_material(&resolved),
        notices(&packages).unwrap(),
    )
    .unwrap();
    let recipe = resolved.recipe.recipe();
    let materials = human
        .meshes
        .iter()
        .enumerate()
        .map(|(index, mesh)| {
            resolve_material(
                &Materials::new(&packages, &resolved),
                &mesh.material,
                (index == 0).then_some(&recipe.surface),
            )
            .unwrap()
        })
        .collect();
    let clip = resolved.clip.as_deref().map(|clip| {
        adapt_clip(
            &resolved.rig.as_ref().unwrap().profile,
            clip,
            generated.rig.as_ref().unwrap(),
        )
        .unwrap()
    });
    Built {
        human,
        materials,
        clip,
        policy: recipe
            .pose
            .animation
            .as_ref()
            .map_or(RootMotion::InPlace, |animation| animation.root_motion),
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, ual.core, and human.wardrobe"]
fn a_real_baked_human_keeps_complete_weights_rig_and_provenance() {
    let built = build(include_str!(
        "../../../assets/humans/dressed-walk.human.json"
    ));
    let bytes = encode_baked(&built.human).unwrap();
    let reopened = decode_baked(&bytes, &PackageLimits::default()).unwrap();
    assert_eq!(reopened, built.human);
    let brows = reopened
        .meshes
        .iter()
        .find(|mesh| mesh.material.as_str() == "human.face/materials/eyebrows")
        .unwrap();
    assert_eq!(brows.positions.len(), brows.uvs.len());
    // The baked file stores the bed on the skin and the hairs under one material.
    for half in [0.0..0.5, 0.5..1.0] {
        assert!(brows.uvs.iter().any(|uv| half.contains(&uv.y)));
    }
    let rig = reopened.rig.as_ref().unwrap();
    assert_eq!(rig.names.len(), 141);
    assert_eq!(&rig.names[..65], &UAL1_JOINT_NAMES[..]);
    assert_eq!(reopened.identity.packages.len(), 4);
    assert_eq!(reopened.identity.notices.len(), 4);
    assert!(
        reopened
            .identity
            .notices
            .iter()
            .all(|n| !n.text.trim().is_empty())
    );
    assert_eq!(
        reopened.identity.rig.as_ref().unwrap().signature,
        rig.signature
    );
    // More than four influences survive: this is the complete weight set.
    let most = reopened
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.weights)
        .map(Vec::len)
        .max()
        .unwrap();
    assert!(most > 4, "{most}");
    // The reopened rest pose returns every vertex to its stored position.
    let matrices = rig.joint_matrices(&rig.rest_local).unwrap();
    for mesh in &reopened.meshes {
        assert_eq!(mesh.weights.len(), mesh.positions.len());
        for (position, influences) in mesh.positions.iter().zip(&mesh.weights) {
            let skinned = skin_position(*position, influences, &matrices).unwrap();
            assert!((skinned - *position).length() < 1e-5, "{}", mesh.name);
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, ual.core, and human.wardrobe"]
fn a_real_glb_has_the_fitted_skin_textures_and_the_adapted_clip() {
    let built = build(include_str!(
        "../../../assets/humans/dressed-walk.human.json"
    ));
    let rig = built.human.rig.as_ref().unwrap();
    let adapted = built.clip.as_ref().unwrap();
    let clip = bake_clip(adapted, built.policy);
    let (bytes, summary) =
        write_glb(&built.human, &built.materials, std::slice::from_ref(&clip)).unwrap();
    let glb = Glb::parse(&bytes);
    assert_eq!(summary.animations, ["Walk_Loop"]);
    assert_eq!(summary.meshes, built.human.meshes.len());

    let material = |part: &str| {
        let name = format!("human.face/materials/{part}");
        let mut materials = glb.json["materials"].as_array().unwrap().iter();
        materials.find(|material| material["name"] == name).unwrap()
    };
    let image = |texture: &serde_json::Value| {
        let index = texture["index"].as_u64().unwrap() as usize;
        let source = glb.json["textures"][index]["source"].as_u64().unwrap() as usize;
        glb.json["images"][source]["name"].clone()
    };
    // The hairs of the brows and the lashes are geometry. Their images have only colours.
    for part in ["eyebrows", "lashes"] {
        let hairs = material(part);
        assert_eq!(hairs["alphaMode"], "BLEND");
        assert_eq!(hairs["doubleSided"], true);
        let color = &hairs["pbrMetallicRoughness"]["baseColorTexture"];
        assert_eq!(image(color), format!("face/{part}.png"));
        assert!(hairs["normalTexture"].is_null() && hairs["occlusionTexture"].is_null());
    }
    let teeth = material("teeth");
    let pbr = &teeth["pbrMetallicRoughness"];
    let coat = &teeth["extensions"]["KHR_materials_clearcoat"]["clearcoatTexture"];
    for (texture, name) in [
        (&pbr["baseColorTexture"], "face/teeth.png"),
        (&pbr["metallicRoughnessTexture"], "face/teeth-surface.png"),
        (&teeth["occlusionTexture"], "face/teeth-surface.png"),
        (coat, "face/teeth-coat.png"),
    ] {
        assert_eq!(image(texture), name);
    }

    let skin = glb.document.skins().next().unwrap();
    let names: Vec<_> = skin
        .joints()
        .map(|j| j.name().unwrap().to_owned())
        .collect();
    assert_eq!(names, rig.names);
    let binds: Vec<_> = skin
        .reader(|_| Some(glb.blob()))
        .read_inverse_bind_matrices()
        .unwrap()
        .map(|m| Mat4::from_cols_array_2d(&m))
        .collect();
    assert_eq!(binds, rig.inverse_binds);
    // Node parents repeat the rig hierarchy.
    for node in glb.document.nodes().take(rig.names.len()) {
        for child in node.children() {
            assert_eq!(rig.parents[child.index()], Some(node.index() as u32));
        }
    }

    // Skin the file's own four-influence data at rest: each vertex stays in place.
    let matrices = rig.joint_matrices(&rig.rest_local).unwrap();
    let mut vertices = 0;
    for mesh in glb.document.meshes() {
        let primitive = mesh.primitives().next().unwrap();
        assert!(primitive.material().index().is_some());
        let reader = primitive.reader(|_| Some(glb.blob()));
        let positions: Vec<Vec3> = reader.read_positions().unwrap().map(Vec3::from).collect();
        let joints: Vec<_> = reader.read_joints(0).unwrap().into_u16().collect();
        let weights: Vec<_> = reader.read_weights(0).unwrap().into_f32().collect();
        assert!(
            reader
                .read_normals()
                .unwrap()
                .all(|n| (Vec3::from(n).length() - 1.0).abs() < 1e-4)
        );
        assert_eq!(
            reader.read_tex_coords(0).unwrap().into_f32().count(),
            positions.len()
        );
        assert!(
            reader
                .read_indices()
                .unwrap()
                .into_u32()
                .all(|i| (i as usize) < positions.len())
        );
        for ((position, joints), weights) in positions.iter().zip(&joints).zip(&weights) {
            assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            let influences: Vec<_> = joints
                .iter()
                .zip(weights)
                .filter(|(_, weight)| **weight > 0.0)
                .map(|(joint, weight)| Influence {
                    bone: u32::from(*joint),
                    weight: *weight,
                })
                .collect();
            let skinned = skin_position(*position, &influences, &matrices).unwrap();
            assert!((skinned - *position).length() < 1e-5);
        }
        vertices += positions.len();
    }
    assert_eq!(vertices, summary.vertices);

    // Embedded images are complete PNG files of the selected packages.
    assert!(summary.textures > 0);
    for image in glb.document.images() {
        let gltf::image::Source::View { view, mime_type } = image.source() else {
            panic!("images must be embedded");
        };
        assert_eq!(mime_type, "image/png");
        let data = &glb.blob()[view.offset()..view.offset() + view.length()];
        validate_png(data, &PackageLimits::default()).unwrap();
    }

    // The stored clip gives the same joint transforms as the live adapted clip
    // with the recipe root policy, at key times and between them.
    let helpers = rig.helpers();
    assert_eq!(helpers.len(), 20);
    for time in [0.0, 0.123, 0.5, adapted.duration * 0.77, adapted.duration] {
        let file = glb.sample("Walk_Loop", time, rig.names.len());
        // A viewer finds the joints that shape the skin where the plugin puts them.
        for helper in &helpers {
            let turn = helper.follow(&file[helper.driver]).rotation;
            let own = file[helper.joint].rotation;
            assert!(
                own.dot(turn).abs() > 1.0 - 1e-4,
                "{}",
                rig.names[helper.joint]
            );
        }
        let mut live = adapted.sample(time).local;
        let start = adapted.root_at(0.0);
        let rise = live[0].translation.y - start.translation.y;
        live[0].translation = start.translation + Vec3::new(0.0, rise, 0.0);
        for (joint, (file, live)) in file.iter().zip(&live).enumerate() {
            assert!(
                (file.translation - live.translation).length() < 1e-5
                    && file.rotation.dot(live.rotation).abs() > 1.0 - 1e-5
                    && (file.scale - live.scale).length() < 1e-5,
                "joint {joint} at {time}"
            );
        }
    }
    let extras = &glb.json["asset"]["extras"]["bevy_human"];
    assert_eq!(extras["rig"]["signature"], rig.signature.to_string());
    assert_eq!(extras["packages"].as_array().unwrap().len(), 4);
    assert_eq!(
        extras["animation"]["adapter_version"],
        ANIMATION_ADAPTER_VERSION
    );
}

/// A viewer of the file shows the expression of the recipe: the joints of the face keep their ways and
/// sizes, and the four influences of a vertex are enough for the lips.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, ual.core, and human.wardrobe"]
fn a_glb_smiles_like_the_human_in_the_engine() {
    let mut recipe: serde_json::Value = serde_json::from_str(include_str!(
        "../../../assets/humans/dressed-walk.human.json"
    ))
    .unwrap();
    recipe["pose"] = serde_json::json!({
        "expression": {"asset": "human.core/expressions/smile", "weight": 1.0}
    });
    let built = build(&recipe.to_string());
    let (bytes, _) = write_glb(&built.human, &built.materials, &[]).unwrap();
    let glb = Glb::parse(&bytes);
    let rig = built.human.rig.as_ref().unwrap();
    let joints = glb.pose(rig.names.len());
    let corner = rig.names.iter().position(|name| name == "lip_corner_l");
    let corner = corner.unwrap();
    let way = joints[corner].translation - rig.rest_local[corner].translation;
    assert!(way.length() > 0.005, "{way}");

    let [file, live] = [&joints, &rig.pose_local].map(|own| rig.joint_matrices(own).unwrap());
    let body = &built.human.meshes[0];
    let primitive = glb.document.meshes().next().unwrap();
    let primitive = primitive.primitives().next().unwrap();
    let reader = primitive.reader(|_| Some(glb.blob()));
    let own = reader.read_joints(0).unwrap().into_u16();
    let own = own.zip(reader.read_weights(0).unwrap().into_f32());
    let (mut moved, mut worst) = (0, 0f32);
    for ((position, influences), (joints, weights)) in
        body.positions.iter().zip(&body.weights).zip(own)
    {
        let four: Vec<Influence> = joints
            .into_iter()
            .zip(weights)
            .filter(|(_, weight)| *weight > 0.0)
            .map(|(joint, weight)| Influence {
                bone: u32::from(joint),
                weight,
            })
            .collect();
        let shown = skin_position(*position, &four, &file).unwrap();
        let wanted = skin_position(*position, influences, &live).unwrap();
        worst = worst.max(shown.distance(wanted));
        moved += usize::from(wanted.distance(*position) > 0.004);
    }
    println!("{moved} vertices smile, and four influences are off by {worst} m at most");
    assert!(moved > 500, "{moved} vertices smile");
    assert!(worst < 0.0015, "{worst} m");
}

/// A viewer lights the hair with the frames and the colours of the file. A normal or a tangent without
/// a direction, and a black fiber, leave black or broken pixels.
#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core, ual.core, and human.wardrobe"]
fn a_plain_viewer_finds_a_frame_and_a_colour_everywhere_on_the_hair() {
    use human_assets::export::TextureImage;
    let recipe = include_str!("../../../assets/humans/dressed-walk.human.json");
    let mut recipe: serde_json::Value = serde_json::from_str(recipe).unwrap();
    recipe["body"] = serde_json::json!({"gender": 1.0, "age": 0.6});
    recipe["hair"] = serde_json::json!({"style": "loose_waves", "tint": "#17110f", "seed": 3});
    recipe["beard"] = serde_json::json!({"style": "full_beard", "gray": 0.5});
    let built = build(&recipe.to_string());
    let (bytes, _) = write_glb(&built.human, &built.materials, &[]).unwrap();
    let glb = Glb::parse(&bytes);
    let mut hairy = 0;
    for mesh in glb.document.meshes() {
        let name = mesh.name().unwrap_or_default().to_owned();
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|_| Some(glb.blob()));
            let normals = reader.read_normals().unwrap().map(Vec3::from);
            let normals = normals.collect::<Vec<_>>();
            let whole = |v: &Vec3| (v.length() - 1.0).abs() < 1e-3;
            assert!(
                normals.iter().all(whole),
                "{name} has a normal without a direction"
            );
            assert!(reader.read_colors(0).is_none(), "{name}");
            let material = primitive.material();
            if !material.name().unwrap().starts_with("human.hair/") {
                continue;
            }
            hairy += 1;
            let tangents = reader.read_tangents().unwrap().collect::<Vec<_>>();
            assert_eq!(tangents.len(), normals.len());
            for (normal, [x, y, z, w]) in normals.iter().zip(tangents) {
                let tangent = Vec3::new(x, y, z);
                assert!(whole(&tangent) && w.abs() == 1.0, "{name}: {tangent} {w}");
                assert!(
                    tangent.dot(*normal).abs() < 1e-3,
                    "{name}: {tangent} {normal}"
                );
            }
        }
    }
    assert_eq!(hairy, 2);
    // A Bevy app with its default features has no tangent frame for this extension. Its light
    // from all sides is then not a number.
    let used = glb.json["extensionsUsed"].as_array().unwrap();
    assert!(!used.iter().any(|name| name == "KHR_materials_anisotropy"));

    for material in &built.materials {
        if !material.material.id.as_str().starts_with("human.hair/") {
            continue;
        }
        let pixels = |texture: &Option<_>| match texture {
            Some(human_assets::export::MaterialTexture {
                image: TextureImage::Rgba8 { pixels, .. },
                ..
            }) => pixels.clone(),
            _ => panic!("the hair has painted images"),
        };
        let cutoff = material.material.alpha_cutoff.unwrap() * 255.0;
        let color = pixels(&material.color);
        let covered = color.as_chunks::<4>().0.iter();
        let mut covered = covered.filter(|pixel| f32::from(pixel[3]) >= cutoff);
        assert!(
            covered.all(|[r, g, b, _]| (r | g | b) != 0),
            "a black fiber"
        );
        let normal = pixels(&material.normal);
        let mut directions = normal.as_chunks::<4>().0.iter().map(|[x, y, z, _]| {
            let part = |v: &u8| f32::from(*v) / 127.5 - 1.0;
            Vec3::new(part(x), part(y), part(z)).length()
        });
        assert!(
            directions.all(|length| length > 0.5),
            "a normal map without a direction"
        );
    }
}

/// The painted maps go to the glTF textures and material extensions that read their
/// channels. Equal pixels are one image.
#[test]
fn a_glb_material_reads_the_painted_maps_from_their_channels() {
    use human_assets::export::{
        MaterialTexture, PaintedMaps, SUBSURFACE_SCALE, THICKNESS_SCALE, TextureImage,
    };
    use human_face::MapKind;
    let texture = |name: &str, value: u8| {
        Some(MaterialTexture {
            path: format!("test/{name}.png"),
            image: TextureImage::Rgba8 {
                width: 2,
                height: 2,
                pixels: Arc::new(vec![value; 16]),
            },
        })
    };
    let mut material = plain_material();
    material.maps = PaintedMaps {
        kinds: MapKind::ALL.into_iter().collect(),
        surface: texture("surface", 10),
        coat: texture("coat", 20),
        thickness: texture("thickness", 30),
        anisotropy: texture("anisotropy", 40),
    };
    let human = small_human();
    let (bytes, _) = write_glb(&human, std::slice::from_ref(&material), &[]).unwrap();
    let json = Glb::parse(&bytes).json;
    assert_eq!(
        json["extensionsUsed"],
        serde_json::json!([
            "KHR_materials_clearcoat",
            "KHR_materials_diffuse_transmission",
            "KHR_materials_specular",
            "KHR_materials_volume"
        ])
    );
    // A plain viewer draws stretched highlights in black or white, so they stay out.
    assert_eq!(json["images"].as_array().unwrap().len(), 3);
    let written = &json["materials"][0];
    let surface = &written["occlusionTexture"]["index"];
    let pbr = &written["pbrMetallicRoughness"];
    assert_eq!(&pbr["metallicRoughnessTexture"]["index"], surface);
    assert_eq!(pbr["roughnessFactor"], 1.0);
    // The blue channel of the map is 255: the metal stays the value of the material.
    assert_eq!(pbr["metallicFactor"], f64::from(0.1f32));
    let extensions = &written["extensions"];
    assert_eq!(
        &extensions["KHR_materials_specular"]["specularTexture"]["index"],
        surface
    );
    let clearcoat = &extensions["KHR_materials_clearcoat"];
    let coat = &clearcoat["clearcoatTexture"]["index"];
    assert_ne!(coat, surface);
    assert_eq!(&clearcoat["clearcoatRoughnessTexture"]["index"], coat);
    let transmission = &extensions["KHR_materials_diffuse_transmission"];
    assert_eq!(&transmission["diffuseTransmissionTexture"]["index"], coat);
    assert_eq!(
        transmission["diffuseTransmissionFactor"],
        f64::from(SUBSURFACE_SCALE)
    );
    assert_eq!(
        extensions["KHR_materials_volume"]["thicknessFactor"],
        f64::from(THICKNESS_SCALE)
    );

    // A material without its roughness map keeps its roughness factor, as the skin of a
    // recipe that sets the roughness does.
    material.maps.kinds.remove(&MapKind::Roughness);
    let (bytes, _) = write_glb(&human, &[material], &[]).unwrap();
    let json = Glb::parse(&bytes).json;
    let pbr = &json["materials"][0]["pbrMetallicRoughness"];
    assert!(pbr.get("metallicRoughnessTexture").is_none());
    assert_eq!(pbr["roughnessFactor"], f64::from(0.6f32));
}

//! The production plugin owns every generated surface and mutable material.
#![cfg(feature = "render")]
use bevy::{
    asset::{AssetId, AssetPlugin},
    mesh::VertexAttributeValues,
    prelude::*,
};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanInspection, HumanOwned,
    HumanPackageRegistry, HumanPart, HumanPlugin, HumanRecipe, HumanRequest,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn pump(app: &mut App, roots: &[Entity]) {
    let started = Instant::now();
    loop {
        app.update();
        if roots.iter().all(|root| {
            app.world()
                .get::<HumanDiagnostics>(*root)
                .is_some_and(|d| d.in_flight == 0)
                && matches!(
                    app.world().get::<HumanBuildState>(*root),
                    Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
                )
        }) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..6 {
        app.update();
    }
}

type PartRecord = (Entity, HumanPart, AssetId<Mesh>, AssetId<StandardMaterial>);
fn parts(app: &mut App, root: Entity) -> Vec<PartRecord> {
    let mut query = app.world_mut().query::<(
        Entity,
        &HumanOwned,
        &HumanPart,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
    )>();
    query
        .iter(app.world())
        .filter(|(_, owned, _, _, _)| owned.root == root)
        .map(|(e, _, part, mesh, material)| (e, part.clone(), mesh.id(), material.id()))
        .collect()
}
fn body_material(app: &mut App, root: Entity) -> AssetId<StandardMaterial> {
    parts(app, root)
        .iter()
        .find(|p| p.1 == HumanPart::Body)
        .unwrap()
        .3
}
fn assert_ready(app: &App, root: Entity) {
    assert!(
        matches!(
            app.world().get::<HumanBuildState>(root),
            Some(HumanBuildState::Ready)
        ),
        "{:?}",
        app.world().get::<HumanBuildState>(root)
    );
}

#[test]
#[cfg(feature = "tinynedo")]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the walking packages"]
fn cloth_without_a_renderer_keeps_the_skinned_tunic() {
    use bevy_human::{HumanCloth, HumanClothPlugin, HumanClothStatus, HumanCpuSkin};
    let packs = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let registry = HumanPackageRegistry::from_package_root(packs).unwrap();
    let recipe = HumanRecipe::from_json(include_str!(
        "../../../assets/humans/dressed-walk.human.json"
    ))
    .unwrap()
    .into_recipe();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        HumanPlugin,
        HumanClothPlugin,
    ))
    .insert_resource(registry);
    let root = app
        .world_mut()
        .spawn((HumanRequest::from_recipe(recipe), HumanCloth))
        .id();
    pump(&mut app, &[root]);
    assert_ready(&app, root);
    assert!(matches!(
        app.world().get::<HumanClothStatus>(root),
        Some(HumanClothStatus::Skinned(reason)) if reason.contains("render device")
    ));
    let (tunic, ..) = parts(&mut app, root).into_iter()
        .find(|(_, part, ..)| matches!(part, HumanPart::Attachment(id) if id.as_str() == "human.wardrobe/clothes/tunic"))
        .expect("the tunic is still installed");
    assert!(app.world().get::<HumanCpuSkin>(tunic).is_some());
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn brow_material_follows_the_rig_and_the_recipe() {
    use human_core::recipe::{FaceInput, Skinning};
    let packs = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanPlugin))
        .insert_resource(HumanPackageRegistry::from_package_root(packs).unwrap());
    let mut recipe =
        HumanRecipe::from_json(include_str!("../../../assets/humans/rigged.human.json"))
            .unwrap()
            .into_recipe();
    recipe.surface.material = Some("human.core/materials/skin-default".parse().unwrap());
    recipe
        .pose
        .face_units
        .insert("LeftInnerBrowUp".into(), 0.75);
    let root = app.world_mut().spawn_empty().id();
    let mut rebuild = |recipe: &HumanRecipe| {
        app.world_mut()
            .entity_mut(root)
            .insert(HumanRequest::from_recipe(recipe.clone()));
        pump(&mut app, &[root]);
        assert_ready(&app, root);
        let (_, _, mesh, material) = parts(&mut app, root).into_iter().find(|(_, part, ..)| {
            matches!(part, HumanPart::Attachment(id) if id.as_str() == "human.face/parts/eyebrows")
        }).unwrap();
        let world = app.world();
        let mesh = world.resource::<Assets<Mesh>>().get(mesh).unwrap();
        let material = world
            .resource::<Assets<StandardMaterial>>()
            .get(material)
            .unwrap();
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert!(material.double_sided && material.cull_mode.is_none());
        assert!(material.occlusion_texture.is_some());
        assert_eq!(
            material.metallic_roughness_texture,
            material.occlusion_texture
        );
        #[cfg(feature = "material-maps")]
        assert!(material.anisotropy_texture.is_some());
        let images = world.resource::<Assets<Image>>();
        let color = images
            .get(material.base_color_texture.as_ref().unwrap())
            .unwrap();
        let normal = images
            .get(material.normal_map_texture.as_ref().unwrap())
            .unwrap();
        for image in [color, normal] {
            assert_eq!((image.width(), image.height()), (1024, 512));
            assert!(image.texture_descriptor.mip_level_count > 1);
        }
        assert!(!normal.texture_descriptor.format.is_srgb());
        let Some(VertexAttributeValues::Float32x4(tangents)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        else {
            panic!("no brow tangents")
        };
        let Some(VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("no brow normals")
        };
        for (t, n) in tangents.iter().zip(normals) {
            let tangent = Vec3::from_slice(t);
            assert!(tangent.is_normalized() && t[3].abs() == 1.0);
            assert!(tangent.dot(Vec3::from_array(*n)).abs() < 1e-4);
        }
        let gpu = recipe.rig.as_ref().unwrap().skinning == Skinning::Gpu4;
        assert_eq!(mesh.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT), gpu);
        (
            world.get::<HumanActive>(root).unwrap().build_key,
            mesh.count_vertices(),
            human_core::ContentDigest::of(color.data.as_ref().unwrap()),
        )
    };
    let (key, vertices, pixels) = rebuild(&recipe);
    recipe
        .face
        .eyebrows
        .inputs
        .insert("tint".into(), FaceInput::Color("#926241".into()));
    let tinted = rebuild(&recipe);
    assert_eq!((key, vertices), (tinted.0, tinted.1));
    assert_ne!(pixels, tinted.2);
    recipe
        .face
        .eyebrows
        .inputs
        .insert("thickness".into(), FaceInput::Number(1.5));
    let full = rebuild(&recipe);
    assert_ne!(key, full.0);
    assert!(full.1 > vertices);
    recipe.rig.as_mut().unwrap().skinning = Skinning::Gpu4;
    let gpu = rebuild(&recipe);
    assert_eq!((gpu.1, gpu.2), (full.1, full.2));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe"]
fn real_dressed_instances_share_static_meshes_and_keep_materials_and_reloads_private() {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let registry = HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        root.join("human.wardrobe/generated-hm08-v1/manifest.human.pack.json"),
    ])
    .unwrap();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanPlugin))
        .insert_resource(registry);
    let mut recipe =
        HumanRecipe::from_json(include_str!("../../../assets/humans/dressed.human.json"))
            .unwrap()
            .into_recipe();
    let a = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(recipe.clone()),
            Transform::from_xyz(3.0, 2.0, 1.0),
        ))
        .id();
    let mut second = recipe.clone();
    second.surface.tint_srgba = [0.8, 0.9, 1.0, 1.0];
    second.surface.roughness = Some(0.7);
    let b = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(second),
            Transform::from_xyz(-3.0, 0.0, 0.0),
        ))
        .id();
    pump(&mut app, &[a, b]);
    assert_ready(&app, a);
    assert_ready(&app, b);
    let a_parts = parts(&mut app, a);
    let b_parts = parts(&mut app, b);
    assert_eq!(a_parts.len(), 12);
    assert_eq!(b_parts.len(), 12);
    for a in &a_parts {
        let b = b_parts.iter().find(|b| b.1 == a.1).unwrap();
        assert_ne!(a.0, b.0);
        assert_eq!(a.2, b.2);
        assert_ne!(a.3, b.3);
    }
    let a_material = body_material(&mut app, a);
    let b_material = body_material(&mut app, b);
    let b_color = app
        .world()
        .resource::<Assets<StandardMaterial>>()
        .get(b_material)
        .unwrap()
        .base_color;
    app.world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .get_mut(a_material)
        .unwrap()
        .base_color = Color::srgb(1.0, 0.0, 0.0);
    assert_eq!(
        app.world()
            .resource::<Assets<StandardMaterial>>()
            .get(b_material)
            .unwrap()
            .base_color,
        b_color
    );
    let b_state = app.world().get::<HumanActive>(b).unwrap().clone();

    let mut face_parts = 0;
    for (_, part, mesh_id, material_id) in &a_parts {
        let material = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(*material_id)
            .unwrap();
        if let Some(texture) = &material.base_color_texture {
            assert!(
                app.world()
                    .resource::<Assets<Image>>()
                    .get(texture)
                    .unwrap()
                    .texture_descriptor
                    .format
                    .is_srgb()
            );
        }
        if let Some(texture) = &material.normal_map_texture {
            assert!(
                !app.world()
                    .resource::<Assets<Image>>()
                    .get(texture)
                    .unwrap()
                    .texture_descriptor
                    .format
                    .is_srgb()
            );
        }
        if material.normal_map_texture.is_some() || material.anisotropy_strength > 0. {
            let mesh = app
                .world()
                .resource::<Assets<Mesh>>()
                .get(*mesh_id)
                .unwrap();
            let Some(VertexAttributeValues::Float32x4(tangents)) =
                mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
            else {
                panic!("missing mapped tangents");
            };
            let Some(VertexAttributeValues::Float32x3(normals)) =
                mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
            else {
                panic!("missing normals");
            };
            for index in mesh.indices().unwrap().iter() {
                let t = Vec3::from_slice(&tangents[index][..3]);
                assert!(t.is_finite() && (t.length() - 1.0).abs() < 1e-4);
                let dot = t.dot(Vec3::from_array(normals[index]));
                assert!(
                    dot.abs() < 1e-4,
                    "{part:?} tangent {index} dot normal = {dot}"
                );
                assert!((tangents[index][3].abs() - 1.0).abs() < 1e-4);
            }
        }
        if let HumanPart::Attachment(id) = part {
            if id.as_str().ends_with("hair/short") {
                assert_eq!(material.alpha_mode, AlphaMode::Mask(0.5));
                assert!(material.double_sided && material.cull_mode.is_none());
                assert_eq!(material.metallic, 0.);
                assert_eq!(material.perceptual_roughness, 0.66);
                assert_eq!(material.reflectance, 0.20);
                assert_eq!(material.anisotropy_strength, 0.32);
                let texture = material.base_color_texture.as_ref().unwrap();
                let image = app
                    .world()
                    .resource::<Assets<Image>>()
                    .get(texture)
                    .unwrap();
                assert!(image.texture_descriptor.mip_level_count > 1);
            } else {
                let strands = matches!(
                    id.as_str(),
                    "human.face/parts/lashes" | "human.face/parts/eyebrows"
                );
                let mapped = cfg!(feature = "material-maps") && strands;
                assert_eq!(material.anisotropy_strength, if mapped { 1.0 } else { 0.0 });
                assert_eq!(
                    material.reflectance,
                    StandardMaterial::default().reflectance
                );
            }
            // The face parts are built and painted by the plugin; no package holds them.
            if id.as_str() == "human.face/parts/lashes" {
                assert_eq!(material.alpha_mode, AlphaMode::Blend);
                assert!(material.double_sided);
                face_parts += 1;
            }
            if id.as_str() == "human.face/parts/eyebrows" {
                assert_eq!(material.alpha_mode, AlphaMode::Blend);
                assert!(material.normal_map_texture.is_some());
                face_parts += 1;
            }
            if id.as_str() == "human.face/parts/eyes" {
                assert_eq!(material.alpha_mode, AlphaMode::Opaque);
                assert!(material.base_color_texture.is_some());
                face_parts += 1;
            }
            // The image of the teeth has a cut-out between the crowns, and the strips
            // of the teeth show both of their sides.
            if id.as_str() == "human.face/parts/teeth" {
                assert_eq!(material.alpha_mode, AlphaMode::Mask(0.5));
                assert!(material.double_sided && material.cull_mode.is_none());
                assert!(material.base_color_texture.is_some());
                face_parts += 1;
            }
            if id.as_str() == "human.face/parts/tongue" {
                assert_eq!(material.alpha_mode, AlphaMode::Opaque);
                assert!(material.base_color_texture.is_some());
                face_parts += 1;
            }
        }
    }
    assert_eq!(face_parts, 5, "the five face parts are installed");
    assert!(
        !app.world()
            .get::<HumanDiagnostics>(a)
            .unwrap()
            .warnings
            .is_empty()
    );
    let before_key = app.world().get::<HumanActive>(a).unwrap().build_key;
    for (cycle, roughness) in [0.3, 0.5, 0.8].into_iter().enumerate() {
        recipe.surface.roughness = Some(roughness);
        // A material override changes only the chosen attachment surface.
        recipe.attachments[0].material = Some("human.core/materials/skin-default".parse().unwrap());
        app.world_mut()
            .entity_mut(a)
            .insert(HumanRequest::from_recipe(recipe.clone()));
        pump(&mut app, &[a, b]);
        assert_ready(&app, a);
        assert_eq!(parts(&mut app, a).len(), 12);
        assert_eq!(
            app.world().get::<HumanActive>(a).unwrap().build_key,
            before_key
        );
        assert_eq!(
            app.world().get::<HumanActive>(b).unwrap().generation,
            b_state.generation
        );
        assert_eq!(
            app.world().get::<HumanActive>(b).unwrap().position_digest,
            b_state.position_digest
        );
        assert_eq!(parts(&mut app, b), b_parts);
        let material_id = body_material(&mut app, a);
        assert_eq!(
            app.world()
                .resource::<Assets<StandardMaterial>>()
                .get(material_id)
                .unwrap()
                .perceptual_roughness,
            roughness as f32
        );
        assert_eq!(
            app.world().get::<Transform>(a).unwrap().translation,
            Vec3::new(3.0, 2.0, 1.0)
        );
        let count = app.world().resource::<Assets<StandardMaterial>>().len();
        assert_eq!(count, 24, "material assets grew in rebuild cycle {cycle}");
        // The changed attachment can need a different tangent layout.
        let mut live: std::collections::HashSet<_> =
            parts(&mut app, a).iter().map(|p| p.2).collect();
        live.extend(b_parts.iter().map(|p| p.2));
        assert_eq!(app.world().resource::<Assets<Mesh>>().len(), live.len());
    }
    let generation = app.world().get::<HumanActive>(a).unwrap().generation;
    let kept = parts(&mut app, a);
    let mut missing = recipe;
    missing.attachments.last_mut().unwrap().asset = "human.wardrobe/hair/absent".parse().unwrap();
    app.world_mut()
        .entity_mut(a)
        .insert(HumanRequest::from_recipe(missing));
    pump(&mut app, &[a, b]);
    assert!(
        matches!(app.world().get::<HumanBuildState>(a), Some(HumanBuildState::Failed(error)) if error.code == human_core::ErrorCode::HumanMissingAsset)
    );
    assert_eq!(
        app.world().get::<HumanActive>(a).unwrap().generation,
        generation
    );
    assert_eq!(parts(&mut app, a), kept);
    assert_eq!(
        app.world()
            .get::<HumanInspection>(a)
            .unwrap()
            .generated
            .logical_positions
            .len(),
        18958
    );
    app.world_mut().despawn(a);
    // Drop idle assets. Actor b still pins all of its handles.
    app.world_mut()
        .resource_mut::<bevy_human::HumanResourceLimits>()
        .mesh_bytes = 0;
    for _ in 0..8 {
        app.update();
    }
    assert!(
        kept.iter()
            .all(|part| app.world().get_entity(part.0).is_err())
    );
    assert_eq!(parts(&mut app, b), b_parts);
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 12);
    assert_eq!(app.world().resource::<Assets<StandardMaterial>>().len(), 12);
    assert_eq!(
        app.world_mut().query::<&Camera>().iter(app.world()).count(),
        0
    );
}

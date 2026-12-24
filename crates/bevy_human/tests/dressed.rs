//! The production plugin owns every generated surface and mutable material.
#![cfg(feature = "render")]
use bevy::{
    asset::{AssetId, AssetPlugin, UntypedAssetId},
    mesh::VertexAttributeValues,
    pbr::Material,
    prelude::*,
};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanInspection, HumanOwned,
    HumanPackageRegistry, HumanPart, HumanPlugin, HumanRecipe, HumanRequest, edit_human_material,
    human_material,
    shading::{ClothMaterial, EyeMaterial, SkinMaterial, StrandMaterial},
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

/// The material of a surface, whatever its type is. The hair gives `None`.
fn material_id(world: &World, entity: Entity) -> Option<UntypedAssetId> {
    fn id<M: Material>(world: &World, entity: Entity) -> Option<UntypedAssetId> {
        Some(world.get::<MeshMaterial3d<M>>(entity)?.id().untyped())
    }
    id::<StandardMaterial>(world, entity)
        .or_else(|| id::<SkinMaterial>(world, entity))
        .or_else(|| id::<EyeMaterial>(world, entity))
        .or_else(|| id::<StrandMaterial>(world, entity))
        .or_else(|| id::<ClothMaterial>(world, entity))
}
/// The number of materials of all surfaces except the hair.
fn material_count(world: &World) -> usize {
    world.resource::<Assets<StandardMaterial>>().len()
        + world.resource::<Assets<SkinMaterial>>().len()
        + world.resource::<Assets<EyeMaterial>>().len()
        + world.resource::<Assets<StrandMaterial>>().len()
        + world.resource::<Assets<ClothMaterial>>().len()
}

type PartRecord = (Entity, HumanPart, AssetId<Mesh>, UntypedAssetId);
fn parts(app: &mut App, root: Entity) -> Vec<PartRecord> {
    let mut query = app
        .world_mut()
        .query::<(Entity, &HumanOwned, &HumanPart, &Mesh3d)>();
    let world = app.world();
    let mut parts: Vec<PartRecord> = query
        .iter(world)
        .filter(|(_, owned, _, _)| owned.root == root)
        .filter_map(|(e, _, part, mesh)| Some((e, part.clone(), mesh.id(), material_id(world, e)?)))
        .collect();
    // A component that arrives later moves an entity in the order of the query.
    parts.sort_by_key(|part| part.0);
    parts
}
/// The hair has its own material type, so `parts` does not list it.
fn hair_mesh(app: &mut App, root: Entity) -> AssetId<Mesh> {
    let mut query = app
        .world_mut()
        .query::<(&HumanOwned, &HumanPart, &Mesh3d)>();
    query
        .iter(app.world())
        .find(|(owned, part, _)| owned.root == root && **part == HumanPart::Hair)
        .unwrap()
        .2
        .id()
}
fn body_of(app: &mut App, root: Entity) -> Entity {
    let parts = parts(app, root);
    parts.iter().find(|p| p.1 == HumanPart::Body).unwrap().0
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

/// What the renderer has for the brows of one build.
struct Brows {
    key: human_core::ContentDigest,
    positions: Vec<[f32; 3]>,
    widths: Vec<[f32; 2]>,
    pixels: human_core::ContentDigest,
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and ual.core"]
fn brow_material_follows_the_rig_and_the_recipe() {
    use human_core::{
        face::strands::ATLAS,
        recipe::{FaceInput, Skinning},
    };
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
        let (brows, _, mesh, _) = parts(&mut app, root).into_iter().find(|(_, part, ..)| {
            matches!(part, HumanPart::Attachment(id) if id.as_str() == "human.face/parts/eyebrows")
        }).unwrap();
        let world = app.world();
        let mesh = world.resource::<Assets<Mesh>>().get(mesh).unwrap();
        assert!(world.get::<MeshMaterial3d<StrandMaterial>>(brows).is_some());
        let material = human_material(world, brows).unwrap();
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert!(material.double_sided && material.cull_mode.is_none());
        let color = world
            .resource::<Assets<Image>>()
            .get(material.base_color_texture.as_ref().unwrap())
            .unwrap();
        assert_eq!((color.width(), color.height()), ATLAS);
        assert!(color.texture_descriptor.mip_level_count > 1);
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
        // The shader draws a hair around its middle: both vertices of a knot are there, and each
        // has half of the width for its side.
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let positions = positions.as_float3().unwrap();
        let Some(VertexAttributeValues::Float32x2(widths)) = mesh.attribute(Mesh::ATTRIBUTE_UV_1)
        else {
            panic!("no brow widths")
        };
        let hairs: Vec<usize> = (0..widths.len()).filter(|i| widths[*i][0] != 0.0).collect();
        assert!(hairs.len() > 2000);
        for knot in hairs.chunks(2) {
            assert_eq!(widths[knot[0]][0], -widths[knot[1]][0]);
            let [a, b] = [knot[0], knot[1]].map(|i| Vec3::from_array(positions[i]));
            assert!(a.distance(b) < 1e-6);
        }
        let gpu = recipe.rig.as_ref().unwrap().skinning == Skinning::Gpu4;
        assert_eq!(mesh.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT), gpu);
        Brows {
            key: world.get::<HumanActive>(root).unwrap().build_key,
            positions: positions.to_vec(),
            widths: widths.clone(),
            pixels: human_core::ContentDigest::of(color.data.as_ref().unwrap()),
        }
    };
    let set = |recipe: &mut HumanRecipe, name: &str, value| {
        recipe.face.eyebrows.inputs.insert(name.into(), value);
    };
    let usual = rebuild(&recipe);
    // A colour changes the image and not one hair.
    set(&mut recipe, "tint", FaceInput::Color("#926241".into()));
    let tinted = rebuild(&recipe);
    assert_eq!(usual.key, tinted.key);
    assert_eq!(usual.positions, tinted.positions);
    assert_ne!(usual.pixels, tinted.pixels);
    // The shape changes the hairs and not the image.
    set(&mut recipe, "thickness", FaceInput::Number(1.5));
    let thick = rebuild(&recipe);
    assert_ne!(tinted.key, thick.key);
    assert_ne!(tinted.positions, thick.positions);
    set(&mut recipe, "fullness", FaceInput::Number(1.5));
    let full = rebuild(&recipe);
    assert!(full.positions.len() > thick.positions.len());
    recipe.face.eyebrows.seed = Some(recipe.face.seed + 1);
    let other = rebuild(&recipe);
    assert_ne!(full.key, other.key);
    assert_ne!(full.positions, other.positions);
    for brows in [&thick, &full, &other] {
        assert_eq!(tinted.pixels, brows.pixels);
    }
    recipe.rig.as_mut().unwrap().skinning = Skinning::Gpu4;
    let gpu = rebuild(&recipe);
    assert_eq!((gpu.widths, gpu.pixels), (other.widths, other.pixels));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe"]
fn real_dressed_instances_share_static_meshes_and_keep_materials_and_reloads_private() {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let registry = HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        root.join("human.wardrobe/generated-hm08-v3/manifest.human.pack.json"),
    ])
    .unwrap();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanPlugin))
        .insert_resource(registry);
    let mut recipe = HumanRecipe::from_json(include_str!("recipes/dressed.human.json"))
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
    assert_eq!(a_parts.len(), 11);
    assert_eq!(b_parts.len(), 11);
    for a in &a_parts {
        let b = b_parts.iter().find(|b| b.1 == a.1).unwrap();
        assert_ne!(a.0, b.0);
        assert_eq!(a.2, b.2);
        assert_ne!(a.3, b.3);
    }
    let hair = hair_mesh(&mut app, a);
    assert_eq!(hair, hair_mesh(&mut app, b));
    let [a_body, b_body] = [a, b].map(|root| body_of(&mut app, root));
    let b_color = human_material(app.world(), b_body).unwrap().base_color;
    assert!(edit_human_material(app.world_mut(), a_body, |m| {
        m.base_color = Color::srgb(1.0, 0.0, 0.0);
    }));
    assert_eq!(
        human_material(app.world(), b_body).unwrap().base_color,
        b_color
    );
    let b_state = app.world().get::<HumanActive>(b).unwrap().clone();

    let mut face_parts = 0;
    for (entity, part, mesh_id, _) in &a_parts {
        let material = human_material(app.world(), *entity).unwrap();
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
            let strands = matches!(
                id.as_str(),
                "human.face/parts/lashes" | "human.face/parts/eyebrows"
            );
            // Only the highlight of a hair stretches.
            assert_eq!(
                material.anisotropy_strength,
                if strands { 1.0 } else { 0.0 }
            );
            assert_eq!(
                material.reflectance,
                StandardMaterial::default().reflectance
            );
            // The face parts are built and painted by the plugin; no package holds them.
            if id.as_str() == "human.face/parts/lashes" {
                assert_eq!(material.alpha_mode, AlphaMode::Blend);
                assert!(material.double_sided);
                face_parts += 1;
            }
            if id.as_str() == "human.face/parts/eyebrows" {
                assert_eq!(material.alpha_mode, AlphaMode::Blend);
                assert!(material.base_color_texture.is_some());
                face_parts += 1;
            }
            if id.as_str() == "human.face/parts/eyes" {
                assert_eq!(material.alpha_mode, AlphaMode::Opaque);
                assert!(material.base_color_texture.is_some());
                face_parts += 1;
            }
            if id.as_str() == "human.face/parts/teeth" {
                assert_eq!(material.alpha_mode, AlphaMode::Opaque);
                assert!(!material.double_sided);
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
    // The generated garments and the painted parts have native materials: no legacy
    // material conversion is approximated.
    let warnings = &app.world().get::<HumanDiagnostics>(a).unwrap().warnings;
    assert!(warnings.is_empty(), "{warnings:?}");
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
        assert_eq!(parts(&mut app, a).len(), 11);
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
        let a_body = body_of(&mut app, a);
        assert_eq!(
            human_material(app.world(), a_body)
                .unwrap()
                .perceptual_roughness,
            roughness as f32
        );
        assert_eq!(
            app.world().get::<Transform>(a).unwrap().translation,
            Vec3::new(3.0, 2.0, 1.0)
        );
        let count = material_count(app.world());
        assert_eq!(count, 22, "material assets grew in rebuild cycle {cycle}");
        // The changed attachment can need a different tangent layout.
        let mut live: std::collections::HashSet<_> =
            parts(&mut app, a).iter().map(|p| p.2).collect();
        live.extend(b_parts.iter().map(|p| p.2));
        live.insert(hair_mesh(&mut app, a));
        assert_eq!(hair_mesh(&mut app, b), hair);
        assert_eq!(app.world().resource::<Assets<Mesh>>().len(), live.len());
    }
    let generation = app.world().get::<HumanActive>(a).unwrap().generation;
    let kept = parts(&mut app, a);
    let mut missing = recipe;
    missing.attachments.last_mut().unwrap().asset =
        "human.wardrobe/clothes/absent".parse().unwrap();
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
    // The eleven standard parts and the hair.
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 12);
    assert_eq!(material_count(app.world()), 11);
    assert_eq!(
        app.world_mut().query::<&Camera>().iter(app.world()).count(),
        0
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08, wardrobe and UAL"]
fn whole_character_lod_keeps_the_walking_actor() {
    use HumanLodLevel::*;
    use bevy::{camera::Viewport, time::TimeUpdateStrategy};
    use bevy_human::prelude::*;
    let packs = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let registry = HumanPackageRegistry::from_package_root(packs).unwrap();
    let mut recipe = HumanRecipe::from_json(include_str!("recipes/dressed-walk.human.json"))
        .unwrap()
        .into_recipe();
    recipe.surface.material = Some("human.core/materials/skin-default".parse().unwrap());
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1. / 60.,
    )))
    .insert_resource(HumanResourceLimits {
        max_uploads_per_frame: 3,
        ..default()
    });
    let camera = app
        .world_mut()
        .spawn((
            Camera3d::default(),
            Camera {
                viewport: Some(Viewport {
                    physical_size: UVec2::new(720, 900),
                    ..default()
                }),
                ..default()
            },
            Transform::from_xyz(0., 0.9, 45.),
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(recipe.clone()),
            HumanCharacter::npc(),
            Transform::default(),
        ))
        .id();
    let mut gpu_recipe = recipe.clone();
    gpu_recipe.rig.as_mut().unwrap().skinning = bevy_human::human_core::recipe::Skinning::Gpu4;
    let gpu = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(gpu_recipe),
            HumanCharacter::npc(),
            HumanLod::Fixed(L1),
            Transform::default(),
        ))
        .id();
    let legacy = app
        .world_mut()
        .spawn((HumanRequest::from_recipe(recipe), Transform::default()))
        .id();
    pump(&mut app, &[root, legacy, gpu]);
    assert_ready(&app, gpu);
    assert_eq!(app.world().get::<HumanLodState>(gpu).unwrap().active, L1);
    for (entity, _, _, _) in parts(&mut app, gpu) {
        assert!(
            app.world()
                .get::<bevy::mesh::skinning::SkinnedMesh>(entity)
                .is_some()
        );
        assert!(app.world().get::<HumanCpuSkin>(entity).is_none());
    }
    assert_ready(&app, root);
    assert_ready(&app, legacy);
    assert!(app.world().get::<HumanLodState>(legacy).is_none());
    assert_eq!(app.world().get::<HumanLodState>(root).unwrap().active, L3);
    let crowd = parts(&mut app, root);
    assert!(crowd.len() < parts(&mut app, legacy).len());
    assert!(!crowd.iter().any(|(_,part,..)|matches!(part,HumanPart::Attachment(id) if id.as_str().starts_with("human.face/"))));
    let distant = body_of(&mut app, root);
    let image = human_material(app.world(), distant)
        .unwrap()
        .base_color_texture
        .as_ref()
        .unwrap();
    assert_eq!(
        app.world()
            .resource::<Assets<Image>>()
            .get(image)
            .unwrap()
            .width(),
        256
    );
    let body = crowd.iter().find(|p| p.1 == HumanPart::Body).unwrap().0;
    let image = image.clone();
    let local = edit_human_image(app.world_mut(), body, &image, |pixels| pixels[0] = 91).unwrap();
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    let clock = app
        .world()
        .get::<HumanAnimation>(root)
        .unwrap()
        .playback
        .time;
    let item = app
        .world_mut()
        .spawn((
            HumanSocket::right_hand(root, Transform::default()),
            Transform::default(),
        ))
        .id();
    let mut last = app.world().get::<HumanActive>(root).unwrap().triangles;
    let mesh_limit = app.world().resource::<HumanResourceLimits>().mesh_bytes;
    app.world_mut()
        .resource_mut::<HumanResourceLimits>()
        .mesh_bytes = 0;
    app.world_mut().entity_mut(root).insert(HumanLod::Fixed(L2));
    let started = Instant::now();
    loop {
        app.update();
        let state = app.world().get::<HumanLodState>(root).unwrap();
        assert_eq!(state.active, L3);
        if state.problem.is_some() {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{state:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    app.world_mut()
        .resource_mut::<HumanResourceLimits>()
        .mesh_bytes = mesh_limit;
    for level in [L2, L1, L0] {
        if level == L0 {
            app.world_mut()
                .entity_mut(camera)
                .insert((HumanCameraCut, Transform::from_xyz(0., 0.9, 1.5)));
            app.world_mut().entity_mut(root).insert(HumanLod::Automatic);
        } else {
            app.world_mut()
                .entity_mut(root)
                .insert(HumanLod::Fixed(level));
        }
        let started = Instant::now();
        loop {
            app.update();
            let state = app.world().get::<HumanLodState>(root).unwrap();
            assert!(state.problem.is_none(), "{state:?}");
            assert_eq!(state.requested, level);
            let active = app.world().get::<HumanActive>(root).unwrap();
            assert_eq!(active.generation, skeleton.generation);
            assert_eq!(
                app.world().get::<HumanSkeleton>(root).unwrap().joints,
                skeleton.joints
            );
            assert!(
                app.world()
                    .get::<HumanSocket>(item)
                    .unwrap()
                    .joint()
                    .is_some()
            );
            if state.active == level {
                assert!(
                    active.triangles > last,
                    "{level:?} {} <= {last}",
                    active.triangles
                );
                eprintln!("{level:?} {} triangles (previous {last})", active.triangles);
                last = active.triangles;
                break;
            }
            assert_eq!(active.triangles, last);
            assert!(started.elapsed() < Duration::from_secs(60), "{state:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
        let proxy = app
            .world()
            .get::<Children>(root)
            .unwrap()
            .iter()
            .any(|child| app.world().get::<HumanShadowProxy>(child).is_some());
        assert_eq!(proxy, level == L2);
        for (entity, _, _, _) in parts(&mut app, root) {
            let skin = app.world().get::<HumanCpuSkin>(entity).unwrap();
            assert_eq!(skin.weights.len(), skin.rest_geometry.positions.len());
            if level != L0 {
                let mut used = vec![false; skin.weights.len()];
                for &i in &skin.rest_geometry.indices {
                    used[i as usize] = true;
                }
                assert!(used.into_iter().all(|used| used));
            }
        }
    }
    assert_eq!(
        last,
        app.world().get::<HumanActive>(legacy).unwrap().triangles
    );
    assert_ne!(
        app.world()
            .get::<HumanAnimation>(root)
            .unwrap()
            .playback
            .time,
        clock
    );
    app.world_mut()
        .entity_mut(camera)
        .insert((HumanCameraCut, Transform::from_xyz(0., 0.9, 45.)));
    let started = Instant::now();
    loop {
        app.update();
        let state = app.world().get::<HumanLodState>(root).unwrap();
        assert!(state.problem.is_none(), "{state:?}");
        if state.active == L3 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{state:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    let distant = body_of(&mut app, root);
    let restored = human_material(app.world(), distant).unwrap();
    assert_eq!(restored.base_color_texture.as_ref(), Some(&local));
}

/// The sheet of a sewn garment tells where each fabric is. With a standard material these data
/// would show as colours: every garment bright red.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08, wardrobe and UAL"]
fn sewn_garments_keep_their_dyes_at_every_level() {
    use HumanLodLevel::*;
    use bevy_human::prelude::*;
    let packs = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let recipe = include_str!("../examples/common/walker.human.json");
    let recipe = HumanRecipe::from_json(recipe).unwrap().into_recipe();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(HumanPackageRegistry::from_package_root(packs).unwrap());
    let roots = [L0, L1, L2, L3].map(|level| {
        let human = (
            HumanRequest::from_recipe(recipe.clone()),
            HumanCharacter::npc(),
            HumanLod::Fixed(level),
            HumanProgressive(false),
            Transform::default(),
        );
        (level, app.world_mut().spawn(human).id())
    });
    pump(&mut app, &roots.map(|(_, root)| root));
    for (level, root) in roots {
        assert_ready(&app, root);
        assert_eq!(
            app.world().get::<HumanLodState>(root).unwrap().active,
            level
        );
        let mut query =
            app.world_mut()
                .query::<(&HumanOwned, &HumanPart, Has<MeshMaterial3d<ClothMaterial>>)>();
        let sewn: Vec<_> = query
            .iter(app.world())
            .filter(|(owned, part, _)| {
                owned.root == root
                    && matches!(part, HumanPart::Attachment(id) if id.as_str().starts_with("human.wardrobe/"))
            })
            .map(|(_, _, cloth)| cloth)
            .collect();
        // The nearest three draw their garments, and the last one has a small image of colours.
        assert_eq!(sewn.is_empty(), level == L3, "{level:?}");
        assert!(sewn.iter().all(|cloth| *cloth), "{level:?}");
    }
}

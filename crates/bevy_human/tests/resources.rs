//! Exercise sharing, staged replacement and first-frame visibility with the real packages.
#![cfg(feature = "render")]

#[cfg(feature = "ips")]
use bevy::mesh::skinning::SkinnedMesh;
use bevy::{
    asset::AssetPlugin,
    camera::visibility::{SetViewVisibility, VisibilityPlugin, VisibilitySystems},
    mesh::VertexAttributeValues,
    prelude::*,
    time::TimeUpdateStrategy,
};
#[cfg(feature = "ips")]
use bevy_human::human_core::{ErrorCode, face::FaceKind, recipe::FaceInput};
use bevy_human::{human_core::recipe::Skinning, prelude::*};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

fn app() -> App {
    let path = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let registry = HumanPackageRegistry::from_manifests([
        path.join("human.core/hm08-v1/manifest.human.pack.json"),
        path.join("human.motion/people-v1/manifest.human.pack.json"),
        path.join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
    ])
    .unwrap()
    .with_variant_limit(1)
    .with_clip_limit(0);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        VisibilityPlugin,
        HumanPlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1. / 60.,
    )))
    .insert_resource(HumanResourceLimits {
        max_active_builds: 1,
        max_uploads_per_frame: 1,
        ..default()
    });
    app
}

fn recipe(mode: Skinning) -> HumanRecipe {
    let mut r = HumanRecipe::from_json(include_str!("../../../assets/humans/ual-walk.human.json"))
        .unwrap()
        .into_recipe();
    r.surface.material = Some("human.core/materials/skin-default".parse().unwrap());
    r.rig.as_mut().unwrap().skinning = mode;
    r.face.eyes.enabled = false;
    r.face.lashes.enabled = false;
    r.face.teeth.enabled = false;
    r.face.tongue.enabled = false;
    r.face.eyebrows.enabled = mode == Skinning::Gpu4;
    r
}

fn until(app: &mut App, done: impl Fn(&World) -> bool) {
    let start = Instant::now();
    loop {
        app.update();
        if done(app.world()) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "request did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn ready(app: &mut App, roots: &[Entity], generation: u64) {
    until(app, |world| {
        roots.iter().all(|&root| {
            if let Some(HumanBuildState::Failed(e)) = world.get::<HumanBuildState>(root) {
                panic!("{e}");
            }
            world
                .get::<HumanActive>(root)
                .is_some_and(|a| a.generation == generation)
        })
    });
}

fn part(world: &World, root: Entity, role: HumanPart) -> Entity {
    world
        .get::<Children>(root)
        .unwrap()
        .iter()
        .find(|&e| world.get::<HumanPart>(e) == Some(&role))
        .unwrap()
}

fn material(world: &World, part: Entity) -> &StandardMaterial {
    bevy_human::human_material(world, part).unwrap()
}

#[cfg(feature = "ips")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08 and UAL"]
fn shared_job_private_edits_and_atomic_replacement() {
    let mut app = app();
    let mut r = recipe(Skinning::Gpu4);
    let request = app
        .world()
        .resource::<Assets<HumanRecipeAsset>>()
        .reserve_handle();
    let a = app
        .world_mut()
        .spawn(HumanRequest::from_asset(request.clone()))
        .id();
    app.update();
    assert!(matches!(
        app.world().get::<HumanBuildState>(a),
        Some(HumanBuildState::Loading)
    ));
    let update = |app: &mut App, r: &HumanRecipe| {
        app.world_mut()
            .resource_mut::<Assets<HumanRecipeAsset>>()
            .insert(&request, HumanRecipeAsset(r.clone().validate().unwrap()))
            .unwrap();
    };
    update(&mut app, &r);
    app.update();
    let mut other = r.clone();
    other.id = "second".into();
    let b = app.world_mut().spawn(HumanRequest::from_recipe(other)).id();
    let cancelled = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(r.clone()))
        .id();
    app.update();
    for root in [a, b, cancelled] {
        assert_eq!(
            app.world().get::<HumanDiagnostics>(root).unwrap().in_flight,
            1
        );
    }
    app.world_mut()
        .entity_mut(cancelled)
        .remove::<HumanRequest>();
    until(&mut app, |world| {
        !world.resource::<Assets<Mesh>>().is_empty()
    });
    assert!(app.world().get::<HumanActive>(a).is_none());
    ready(&mut app, &[a, b], 1);
    let world = app.world();
    assert!(world.get::<HumanActive>(cancelled).is_none());
    let brows = HumanPart::Attachment(FaceKind::Eyebrows.asset());
    let [aa, bb] = [a, b].map(|root| part(world, root, brows.clone()));
    let body = part(world, a, HumanPart::Body);
    let joints = world.get::<HumanSkeleton>(a).unwrap().joints.clone();
    let [sa, sb] = [aa, bb].map(|e| world.get::<SkinnedMesh>(e).unwrap());
    assert_ne!(sa.joints, sb.joints);
    assert_eq!(sa.inverse_bindposes, sb.inverse_bindposes);
    assert_eq!(world.get::<Mesh3d>(aa), world.get::<Mesh3d>(bb));
    assert_ne!(
        world
            .get::<MeshMaterial3d<bevy_human::shading::StrandMaterial>>(aa)
            .unwrap()
            .id(),
        world
            .get::<MeshMaterial3d<bevy_human::shading::StrandMaterial>>(bb)
            .unwrap()
            .id()
    );
    assert!(Arc::ptr_eq(
        &world.get::<HumanInspection>(a).unwrap().generated,
        &world.get::<HumanInspection>(b).unwrap().generated
    ));
    let image = material(world, aa).base_color_texture.clone().unwrap();
    assert_eq!(
        material(world, bb).base_color_texture.as_ref(),
        Some(&image)
    );
    let pixel = world
        .resource::<Assets<Image>>()
        .get(&image)
        .unwrap()
        .data
        .as_ref()
        .unwrap()[0];
    let own = edit_human_image(app.world_mut(), aa, &image, |data| data[0] ^= 0xff).unwrap();
    assert_ne!(own, image);
    assert_eq!(
        app.world()
            .resource::<Assets<Image>>()
            .get(&image)
            .unwrap()
            .data
            .as_ref()
            .unwrap()[0],
        pixel
    );
    r.id = "renamed".into();
    update(&mut app, &r);
    app.update();
    app.update();
    assert!(matches!(
        app.world().get::<HumanBuildState>(a),
        Some(HumanBuildState::Ready)
    ));
    assert_eq!(app.world().get::<HumanActive>(a).unwrap().generation, 1);
    r.surface.roughness = Some(0.35);
    update(&mut app, &r);
    ready(&mut app, &[a], 2);
    assert_eq!(part(app.world(), a, HumanPart::Body), body);
    assert_eq!(material(app.world(), body).perceptual_roughness, 0.35);
    assert_eq!(
        material(app.world(), aa).base_color_texture.as_ref(),
        Some(&own)
    );
    assert_eq!(app.world().get::<HumanSkeleton>(a).unwrap().joints, joints);
    r.face
        .eyebrows
        .inputs
        .insert("arch".into(), FaceInput::Number(1.5));
    update(&mut app, &r);
    ready(&mut app, &[a], 3);
    let arch = part(app.world(), a, brows.clone());
    assert_ne!(arch, aa);
    assert_ne!(
        material(app.world(), arch).base_color_texture.as_ref(),
        Some(&image)
    );
    assert_eq!(part(app.world(), a, HumanPart::Body), body);
    assert_eq!(app.world().get::<HumanSkeleton>(a).unwrap().joints, joints);
    app.world_mut()
        .resource_mut::<HumanResourceLimits>()
        .image_bytes = 0;
    r.face.seed += 1;
    update(&mut app, &r);
    until(
        &mut app,
        |world| matches!(world.get::<HumanBuildState>(a), Some(HumanBuildState::Failed(e)) if e.code == ErrorCode::HumanResourceLimit),
    );
    assert_eq!(part(app.world(), a, brows), arch);
    assert_eq!(app.world().get::<HumanActive>(a).unwrap().generation, 3);
    app.world_mut().despawn(a);
    app.update();
    assert!(app.world().resource::<Assets<Image>>().contains(&image));
    assert_eq!(
        app.world().get::<SkinnedMesh>(bb).unwrap().joints,
        app.world().get::<HumanSkeleton>(b).unwrap().joints
    );
}

/// A device with block formats gets images of a quarter of the size. An edit unpacks the image
/// for its actor alone, and a far actor draws from the same blocks.
#[test]
#[cfg(feature = "ips")]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT"]
fn compressed_images_can_be_edited_and_reduced() {
    use bevy::{
        image::{CompressedImageFormatSupport, CompressedImageFormats},
        render::render_resource::TextureFormat,
    };
    let mut app = app();
    app.add_plugins(HumanGamePlugin)
        .insert_resource(CompressedImageFormatSupport(CompressedImageFormats::BC));
    let mut recipe = recipe(Skinning::Gpu4);
    recipe.surface.material = None;
    let mut spawn = |level| {
        let character = (HumanCharacter::npc(), HumanLod::Fixed(level));
        app.world_mut()
            .spawn((HumanRequest::from_recipe(recipe.clone()), character))
            .id()
    };
    let near = spawn(HumanLodLevel::L0);
    let far = spawn(HumanLodLevel::L3);
    ready(&mut app, &[near, far], 1);
    let body = part(app.world(), near, HumanPart::Body);
    let image = |world: &World, handle: &Option<Handle<Image>>| {
        let images = world.resource::<Assets<Image>>();
        images.get(handle.as_ref().unwrap()).unwrap().clone()
    };
    let skin = material(app.world(), body).clone();
    let color = image(app.world(), &skin.base_color_texture);
    let format = |image: &Image| image.texture_descriptor.format;
    assert_eq!(format(&color), TextureFormat::Bc7RgbaUnormSrgb);
    assert_eq!(color.data.as_ref().unwrap().len(), 5_592_432);
    let normal = image(app.world(), &skin.normal_map_texture);
    assert_eq!(format(&normal), TextureFormat::Bc5RgUnorm);
    let crowd = part(app.world(), far, HumanPart::Body);
    let atlas = image(
        app.world(),
        &material(app.world(), crowd).base_color_texture,
    );
    assert_eq!(format(&atlas), TextureFormat::Bc7RgbaUnormSrgb);
    assert_eq!(atlas.width(), 256);

    // A normal map gives its z to the callback.
    let source = skin.normal_map_texture.unwrap();
    let mut seen = Vec::new();
    let own = edit_human_image(app.world_mut(), body, &source, |pixels| {
        seen.extend_from_slice(pixels);
        pixels[..4].copy_from_slice(&[255, 128, 128, 255]);
    })
    .unwrap();
    assert_eq!(seen.len(), 2048 * 2048 * 4);
    for pixel in seen.as_chunks::<4>().0.iter().step_by(997) {
        let direction = Vec3::from_array([0, 1, 2].map(|c| f32::from(pixel[c]) / 127.5 - 1.0));
        assert!((direction.length() - 1.0).abs() < 0.02, "{pixel:?}");
    }
    let edited = image(app.world(), &Some(own.clone()));
    assert_eq!(format(&edited), TextureFormat::Rgba8Unorm);
    assert_eq!(edited.data.unwrap()[..4], [255, 128, 128, 255]);
    let bound = material(app.world(), body).normal_map_texture.as_ref();
    assert_eq!(bound, Some(&own));
    // The next edit goes on with the same image.
    let again = edit_human_image(app.world_mut(), body, &own, |pixels| {
        assert_eq!(pixels[..4], [255, 128, 128, 255]);
    });
    assert_eq!(again.unwrap(), own);
    assert_eq!(
        format(&image(app.world(), &Some(source))),
        TextureFormat::Bc5RgUnorm
    );
}

fn positions(world: &World, part: Entity) -> &[[f32; 3]] {
    let mesh = world
        .resource::<Assets<Mesh>>()
        .get(&world.get::<Mesh3d>(part).unwrap().0)
        .unwrap();
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        panic!()
    };
    p
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08 and UAL"]
fn authored_mesh_survives_crowd_recolouring() {
    let mut app = app();
    app.add_plugins(HumanGamePlugin);
    let mut recipe = recipe(Skinning::Gpu4);
    recipe.face.eyebrows.enabled = false;
    let original = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(recipe.clone()))
        .id();
    let crowd = |recipe| {
        (
            HumanRequest::from_recipe(recipe),
            HumanCharacter::npc(),
            HumanLod::Fixed(HumanLodLevel::L3),
        )
    };
    let a = app.world_mut().spawn(crowd(recipe.clone())).id();
    recipe.surface.tint_srgba[0] = 0.25;
    let b = app.world_mut().spawn(crowd(recipe)).id();
    ready(&mut app, &[original, a, b], 1);
    let world = app.world();
    let body = part(world, original, HumanPart::Body);
    let authored = &world
        .get::<HumanInspection>(original)
        .unwrap()
        .generated
        .body;
    assert!(
        positions(world, body)
            .iter()
            .copied()
            .eq(authored.positions.iter().map(|p| p.to_array()))
    );
    for root in [a, b] {
        assert_eq!(
            world.get::<HumanLodState>(root).unwrap().active,
            HumanLodLevel::L3
        );
    }
    let a = part(world, a, HumanPart::Body);
    let b = part(world, b, HumanPart::Body);
    assert_ne!(world.get::<Mesh3d>(body), world.get::<Mesh3d>(a));
    assert_eq!(world.get::<Mesh3d>(a), world.get::<Mesh3d>(b));
    assert_ne!(
        material(world, a).base_color_texture,
        material(world, b).base_color_texture
    );
}

#[derive(Component)]
struct TestView;

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08 and UAL"]
fn hidden_cpu_mesh_wakes_in_the_current_pose() {
    let mut app = app();
    app.add_systems(
        PostUpdate,
        (|mut q: Query<(&InheritedVisibility, &mut ViewVisibility), With<TestView>>| {
            for (inherited, mut view) in &mut q {
                if inherited.get() {
                    view.set_visible();
                }
            }
        })
        .in_set(VisibilitySystems::CheckVisibility),
    );
    let [a, b] = [(); 2].map(|_| {
        app.world_mut()
            .spawn(HumanRequest::from_recipe(recipe(Skinning::CpuFull)))
            .id()
    });
    ready(&mut app, &[a, b], 1);
    let [aa, bb] = [a, b].map(|root| part(app.world(), root, HumanPart::Body));
    assert_ne!(app.world().get::<Mesh3d>(aa), app.world().get::<Mesh3d>(bb));
    assert!(Arc::ptr_eq(
        &app.world().get::<HumanCpuSkin>(aa).unwrap().inverse_binds,
        &app.world().get::<HumanCpuSkin>(bb).unwrap().inverse_binds
    ));
    let before = positions(app.world(), aa).to_vec();
    let time = app.world().get::<HumanAnimation>(a).unwrap().playback.time;
    let socket = app
        .world_mut()
        .spawn((
            Transform::default(),
            HumanSocket::right_hand(a, Transform::default()),
        ))
        .id();
    app.world_mut().entity_mut(aa).insert(TestView);
    app.world_mut().entity_mut(a).insert(Visibility::Hidden);
    app.update();
    assert_ne!(
        app.world().get::<HumanAnimation>(a).unwrap().playback.time,
        time
    );
    assert_eq!(positions(app.world(), aa), before);
    let hand = app
        .world()
        .get::<HumanSocket>(socket)
        .unwrap()
        .joint()
        .unwrap();
    let offset = app
        .world()
        .get::<GlobalTransform>(hand)
        .unwrap()
        .translation()
        - app
            .world()
            .get::<GlobalTransform>(socket)
            .unwrap()
            .translation();
    assert!(offset.length() < 1e-4);
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .playback
        .paused = true;
    app.update();
    app.world_mut().entity_mut(a).insert(Visibility::Inherited);
    app.update();
    assert_ne!(positions(app.world(), aa), before);
    assert_eq!(positions(app.world(), bb), before);
    app.world_mut().entity_mut(b).insert(HumanMeshRequired);
    app.update();
    assert_ne!(positions(app.world(), bb), before);
}

//! Plugin instance lifecycle. The real-package test drives `HumanPlugin`, not a second generator.
#![cfg(feature = "render")]

use bevy::{
    asset::AssetPlugin,
    camera::Camera,
    light::{DirectionalLight, PointLight, SpotLight},
    mesh::VertexAttributeValues,
    prelude::*,
    render::render_resource::TextureFormat,
};
use bevy_human::human_core::{self, Capabilities, ErrorCode, HumanRecipe};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanFailed, HumanOwned, HumanPackageRegistry,
    HumanPart, HumanPlugin, HumanRequest,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Resource, Default)]
struct Seen(Vec<HumanFailed>);

fn record(mut reader: MessageReader<HumanFailed>, mut seen: ResMut<Seen>) {
    for message in reader.read() {
        seen.0.push(message.clone());
    }
}

fn empty_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanPlugin))
        .init_resource::<Seen>()
        .add_systems(Update, record);
    app
}

fn package_app() -> App {
    let manifest = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    )
    .join("human.core/hm08-v1/manifest.human.pack.json");
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets")
                .display()
                .to_string(),
            ..default()
        },
        HumanPlugin,
    ))
    .insert_resource(HumanPackageRegistry::from_manifests([manifest]).expect("package"))
    .init_resource::<Seen>()
    .add_systems(Update, record);
    app
}

fn default_recipe() -> HumanRecipe {
    HumanRecipe::from_json(include_str!("../../../assets/humans/default.human.json"))
        .unwrap()
        .into_recipe()
}

fn age_zero() -> HumanRecipe {
    let mut recipe = default_recipe();
    recipe.body.age = 0.0;
    recipe
}

fn pump(app: &mut App, ready: impl Fn(&World) -> bool) {
    let started = Instant::now();
    loop {
        app.update();
        if ready(app.world()) {
            app.update();
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "plugin build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn settled(world: &World, entity: Entity) -> bool {
    let in_flight = world
        .get::<HumanDiagnostics>(entity)
        .is_none_or(|diagnostics| diagnostics.in_flight == 0);
    in_flight
        && matches!(
            world.get::<HumanBuildState>(entity),
            Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
        )
}

fn body_handles(world: &mut World, root: Entity) -> Vec<Handle<Mesh>> {
    let mut query = world.query::<(&HumanOwned, &HumanPart, &Mesh3d)>();
    query
        .iter(world)
        .filter_map(|(owned, part, mesh)| {
            (*part == HumanPart::Body && owned.root == root).then_some(mesh.0.clone())
        })
        .collect()
}

fn assert_finite_mesh(world: &World, handle: &Handle<Mesh>) {
    let mesh = world
        .resource::<Assets<Mesh>>()
        .get(handle)
        .expect("body mesh");
    for attribute in [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL] {
        let Some(VertexAttributeValues::Float32x3(values)) = mesh.attribute(attribute) else {
            panic!("missing {}", attribute.name);
        };
        assert!(
            values
                .iter()
                .all(|value| value.iter().all(|channel| channel.is_finite()))
        );
        assert!(!values.is_empty());
    }
    let count = mesh.indices().expect("indices").len();
    assert!(count.is_multiple_of(3) && count > 0);
}

fn assert_host_only(app: &mut App) {
    let mut cameras = app.world_mut().query::<&Camera>();
    assert_eq!(cameras.iter(app.world()).count(), 0);
    let mut directional = app.world_mut().query::<&DirectionalLight>();
    assert_eq!(directional.iter(app.world()).count(), 0);
    let mut points = app.world_mut().query::<&PointLight>();
    assert_eq!(points.iter(app.world()).count(), 0);
    let mut spots = app.world_mut().query::<&SpotLight>();
    assert_eq!(spots.iter(app.world()).count(), 0);
    let body_meshes = {
        let mut query = app.world_mut().query::<(&HumanPart, &Mesh3d)>();
        query.iter(app.world()).count()
    };
    let all_meshes = {
        let mut query = app.world_mut().query::<&Mesh3d>();
        query.iter(app.world()).count()
    };
    assert_eq!(body_meshes, all_meshes);
}

fn assert_ready_body(app: &mut App, entity: Entity, transform: Transform) {
    let active = app
        .world()
        .get::<HumanActive>(entity)
        .expect("active")
        .clone();
    assert_eq!(active.logical_vertices, 18958);
    assert!(active.render_vertices > active.logical_vertices);
    assert!(active.triangles > 0);
    assert!(active.rest_bounds.min.is_finite() && active.rest_bounds.max.is_finite());
    assert!(active.rest_bounds.min.cmplt(active.rest_bounds.max).any());
    assert!(active.visible_min_y.abs() <= 1e-4);
    assert_eq!(
        app.world().get::<Transform>(entity).copied(),
        Some(transform)
    );
    let handles = body_handles(app.world_mut(), entity);
    assert_eq!(handles.len(), 1);
    assert_finite_mesh(app.world(), &handles[0]);
    let child = body_child(app, entity);
    let material_handle = app
        .world()
        .get::<MeshMaterial3d<StandardMaterial>>(child)
        .expect("material")
        .0
        .clone();
    let material = app
        .world()
        .resource::<Assets<StandardMaterial>>()
        .get(&material_handle)
        .expect("material asset");
    // The body has the painted skin: a colour image, a normal image and material maps of
    // 2048 x 2048. The roughness map gives the roughness, and the occlusion is in the same
    // image.
    assert_eq!(material.base_color, Color::srgba(1.0, 1.0, 1.0, 1.0));
    assert_eq!(material.perceptual_roughness, 1.0);
    assert_eq!(
        material.occlusion_texture,
        material.metallic_roughness_texture
    );
    assert!(!material.flip_normal_map_y);
    // The wet lips, and the light through the ears, the nose and the fingers.
    #[cfg(feature = "material-maps")]
    {
        assert_eq!(
            material.specular_texture,
            material.metallic_roughness_texture
        );
        assert_eq!(material.clearcoat, 1.0);
        assert!(material.diffuse_transmission > 0.0);
        assert_eq!(
            material.diffuse_transmission_texture,
            material.clearcoat_texture
        );
        assert!(
            app.world()
                .get::<bevy::light::TransmittedShadowReceiver>(child)
                .is_some()
        );
    }
    let textures = [
        (&material.base_color_texture, TextureFormat::Rgba8UnormSrgb),
        (&material.normal_map_texture, TextureFormat::Rgba8Unorm),
        (
            &material.metallic_roughness_texture,
            TextureFormat::Rgba8Unorm,
        ),
        #[cfg(feature = "material-maps")]
        (&material.clearcoat_texture, TextureFormat::Rgba8Unorm),
        #[cfg(feature = "material-maps")]
        (&material.thickness_texture, TextureFormat::Rgba8Unorm),
    ];
    let images = app.world().resource::<Assets<Image>>();
    for (texture, format) in textures {
        let image = images
            .get(texture.as_ref().expect("skin image"))
            .expect("image asset");
        assert_eq!(image.width(), human_core::skin::SIZE);
        assert_eq!(image.height(), human_core::skin::SIZE);
        assert_eq!(image.texture_descriptor.format, format);
        // The mip levels from 2048 to 1 follow the pixels.
        assert_eq!(image.texture_descriptor.mip_level_count, 12);
        let pixels: usize = (0..12).map(|level| (2048usize >> level).pow(2) * 4).sum();
        assert_eq!(image.data.as_ref().expect("pixels").len(), pixels);
    }
}

fn body_child(app: &mut App, root: Entity) -> Entity {
    let mut query = app.world_mut().query::<(Entity, &HumanOwned, &HumanPart)>();
    query
        .iter(app.world())
        .find_map(|(entity, owned, part)| {
            (*part == HumanPart::Body && owned.root == root).then_some(entity)
        })
        .expect("body child")
}

#[test]
fn missing_registry_and_unselected_package_install_nothing() {
    let mut app = empty_app();
    let root = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(default_recipe()))
        .id();
    pump(&mut app, |world| settled(world, root));
    match app.world().get::<HumanBuildState>(root) {
        Some(HumanBuildState::Failed(error)) => {
            assert_eq!(error.code, ErrorCode::HumanInfrastructure);
        }
        other => panic!("expected infrastructure failure, got {other:?}"),
    }
    assert!(body_handles(app.world_mut(), root).is_empty());

    let mut app = empty_app();
    app.insert_resource(HumanPackageRegistry::from_manifests(Vec::<PathBuf>::new()).unwrap());
    let missing = HumanRecipe::from_json(
        r#"{"format":"bevy-human","packages":[{"id":"missing.core","revision":"absent"}],"model":"missing.core/models/hm08"}"#,
    )
    .unwrap()
    .into_recipe();
    let root = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(missing))
        .id();
    pump(&mut app, |world| settled(world, root));
    match app.world().get::<HumanBuildState>(root) {
        Some(HumanBuildState::Failed(error)) => {
            assert_eq!(error.code, ErrorCode::HumanPackageRevision);
            assert!(error.message.contains("not selected"), "{error}");
        }
        other => panic!("expected a missing package, got {other:?}"),
    }
    assert!(body_handles(app.world_mut(), root).is_empty());
    app.update();
    let seen = app.world().resource::<Seen>().0.clone();
    assert!(seen.iter().any(|message| {
        message.entity == root
            && message.error.code == ErrorCode::HumanPackageRevision
            && !message.previous_generation_active
    }));

    let adult =
        HumanRecipe::from_json(include_str!("../../../assets/humans/adult.human.json")).unwrap();
    assert!(
        adult
            .check_capabilities(&Capabilities::rigged_generation())
            .is_ok()
    );
    let root = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(adult.into_recipe()))
        .id();
    pump(&mut app, |world| settled(world, root));
    match app.world().get::<HumanBuildState>(root) {
        Some(HumanBuildState::Failed(error)) => assert!(matches!(
            error.code,
            ErrorCode::HumanPackageRevision | ErrorCode::HumanMissingAsset
        )),
        other => panic!("expected unselected-package adult recipe failure, got {other:?}"),
    }
    assert!(body_handles(app.world_mut(), root).is_empty());
    assert_host_only(&mut app);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the imported human.core package"]
fn real_package_installs_reloads_and_isolates_humans() {
    let mut app = package_app();
    let placed = Transform::from_xyz(1.0, 2.0, 3.0);
    let stale = app
        .world_mut()
        .spawn((HumanRequest::from_recipe(default_recipe()), placed))
        .id();
    app.update();
    assert!(
        !matches!(
            app.world().get::<HumanBuildState>(stale),
            Some(HumanBuildState::Ready)
        ),
        "the first result committed before a newer request could replace it"
    );
    assert!(
        app.world()
            .get::<HumanDiagnostics>(stale)
            .is_some_and(|d| d.in_flight >= 1)
    );
    app.world_mut()
        .entity_mut(stale)
        .insert(HumanRequest::from_recipe(age_zero()));
    app.update();
    let inline = app
        .world_mut()
        .spawn((HumanRequest::from_recipe(default_recipe()), placed))
        .id();
    let recipe_asset = app
        .world()
        .resource::<AssetServer>()
        .load("humans/default.human.json");
    let asset = app
        .world_mut()
        .spawn((
            HumanRequest::from_asset(recipe_asset),
            Transform::from_xyz(4.0, 5.0, 6.0),
        ))
        .id();
    let reference = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(age_zero()),
            Transform::from_xyz(-2.0, 0.0, 1.0),
        ))
        .id();
    pump(&mut app, |world| {
        settled(world, stale)
            && settled(world, inline)
            && settled(world, asset)
            && settled(world, reference)
    });
    assert_ready_body(&mut app, inline, placed);
    assert_ready_body(&mut app, asset, Transform::from_xyz(4.0, 5.0, 6.0));
    assert_ready_body(&mut app, reference, Transform::from_xyz(-2.0, 0.0, 1.0));
    assert_ready_body(&mut app, stale, placed);
    let stale_active = app.world().get::<HumanActive>(stale).unwrap().clone();
    let reference_active = app.world().get::<HumanActive>(reference).unwrap().clone();
    let inline_active = app.world().get::<HumanActive>(inline).unwrap().clone();
    assert_eq!(
        stale_active.position_digest,
        reference_active.position_digest
    );
    assert_ne!(stale_active.position_digest, inline_active.position_digest);
    assert_eq!(
        stale_active.logical_vertices,
        inline_active.logical_vertices
    );
    assert_eq!(stale_active.render_vertices, inline_active.render_vertices);
    assert_eq!(stale_active.triangles, inline_active.triangles);
    assert_host_only(&mut app);

    let kept = inline_active.position_digest;
    let kept_generation = inline_active.generation;
    for text in [
        r#"{"format":"bevy-human","packages":[{"id":"human.core","revision":"hm08-v1"}],"model":"human.core/models/hm08","surface":{"material":"human.core/materials/absent"}}"#,
        r#"{"format":"bevy-human","packages":[{"id":"human.core","revision":"hm08-v1"}],"model":"human.core/models/hm08","attachments":[{"slot":"clothes","asset":"human.core/clothes/example"}]}"#,
        r#"{"format":"bevy-human","packages":[{"id":"human.core","revision":"hm08-v1"}],"model":"human.core/models/hm08","geometry":{"proxy":"human.core/proxies/example"}}"#,
        r#"{"format":"bevy-human","packages":[{"id":"human.core","revision":"hm08-v1"}],"model":"human.core/models/hm08","rig":{"asset":"human.core/rigs/example"}}"#,
        r#"{"format":"bevy-human","packages":[{"id":"human.core","revision":"hm08-v1"}],"model":"human.core/models/hm08","rig":{"asset":"human.core/rigs/example"},"pose":{"body_units":{"Head":0.1}}}"#,
        r#"{"format":"bevy-human","packages":[{"id":"human.core","revision":"hm08-v1"}],"model":"human.core/models/hm08","rig":{"asset":"human.core/rigs/example"},"pose":{"animation":{"asset":"human.core/animations/walk"}}}"#,
        include_str!("../../../assets/humans/adult.human.json"),
    ] {
        let validated = HumanRecipe::from_json(text).unwrap();
        let expected = validated
            .check_capabilities(&Capabilities::rigged_generation())
            .err();
        app.world_mut()
            .entity_mut(inline)
            .insert(HumanRequest::from_recipe(validated.into_recipe()));
        pump(&mut app, |world| settled(world, inline));
        match app.world().get::<HumanBuildState>(inline) {
            Some(HumanBuildState::Failed(error)) => {
                if let Some(expected) = &expected {
                    assert_eq!(error, expected);
                } else {
                    assert!(matches!(
                        error.code,
                        ErrorCode::HumanMissingAsset | ErrorCode::HumanPackageRevision
                    ));
                }
            }
            other => panic!("expected request failure, got {other:?}"),
        }
        let active = app.world().get::<HumanActive>(inline).unwrap();
        assert_eq!(active.position_digest, kept);
        assert_eq!(active.generation, kept_generation);
        assert_eq!(body_handles(app.world_mut(), inline).len(), 1);
    }
    app.update();
    assert!(app.world().resource::<Seen>().0.iter().any(|message| {
        message.entity == inline
            && message.previous_generation_active
            && matches!(
                message.error.code,
                ErrorCode::HumanUnsupportedFeature
                    | ErrorCode::HumanMissingAsset
                    | ErrorCode::HumanPackageRevision
            )
    }));

    let asset_child = body_child(&mut app, asset);
    let asset_digest = app
        .world()
        .get::<HumanActive>(asset)
        .unwrap()
        .position_digest;
    app.world_mut().despawn(inline);
    app.update();
    assert!(app.world().get_entity(inline).is_err());
    assert!(app.world().get_entity(asset_child).is_ok());
    assert_eq!(
        app.world()
            .get::<HumanActive>(asset)
            .unwrap()
            .position_digest,
        asset_digest
    );
    assert_eq!(
        app.world().get::<Transform>(asset).copied(),
        Some(Transform::from_xyz(4.0, 5.0, 6.0))
    );
    let missing = HumanRecipe::from_json(
        r#"{"format":"bevy-human","packages":[{"id":"missing.core","revision":"absent"}],"model":"missing.core/models/hm08"}"#,
    )
    .unwrap()
    .into_recipe();
    let absent = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(missing))
        .id();
    pump(&mut app, |world| settled(world, absent));
    match app.world().get::<HumanBuildState>(absent) {
        Some(HumanBuildState::Failed(error)) => {
            assert_eq!(error.code, ErrorCode::HumanPackageRevision);
        }
        other => panic!("expected missing package, got {other:?}"),
    }
    assert!(body_handles(app.world_mut(), absent).is_empty());
    assert_eq!(
        app.world()
            .get::<HumanActive>(asset)
            .unwrap()
            .position_digest,
        asset_digest
    );
    assert_host_only(&mut app);
}

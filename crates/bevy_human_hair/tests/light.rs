//! Under each kind of light of a Bevy view, a ball of gray hair is about as bright as a matt
//! ball of the same gray. This needs a GPU: set `HUMAN_TEST_GPU=1` to run it.
use bevy::{
    asset::RenderAssetUsages,
    camera::{Hdr, RenderTarget, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    image::ImageSampler,
    light::{IrradianceVolume, LightProbe},
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
            TextureViewDimension,
        },
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_human_hair::{
    FiberAtlas, FiberImages, FiberMap, HairLook, HairMaterial, HairPlugin, strand_attributes,
};
use human_core::geometry::RenderGeometry;
use std::{collections::BTreeMap, f32::consts::PI};

const SIDE: u32 = 128;
/// The linear gray of both balls.
const GRAY: f32 = 0.18;
const RADIUS: f32 = 0.09;
/// The light of the brightest place of each ball in white light, before the exposure.
const LUX: f32 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Light {
    Panorama,
    Probe,
    Volume,
    Sun,
    Point,
    Spot,
    Rect,
}

const LIGHTS: [Light; 7] = [
    Light::Panorama,
    Light::Probe,
    Light::Volume,
    Light::Sun,
    Light::Point,
    Light::Spot,
    Light::Rect,
];

/// A tile full of straight fibers of one gray.
fn atlas() -> FiberAtlas {
    let fill = |texel: [u8; 4]| texel.repeat(64 * 64);
    let maps = BTreeMap::from([
        (FiberMap::Color, fill([180, 180, 180, 255])),
        (FiberMap::Normal, fill([128, 128, 255, 255])),
        (FiberMap::Roughness, fill([150, 150, 150, 255])),
        (FiberMap::Occlusion, fill([255, 128, 255, 255])),
        (FiberMap::Anisotropy, fill([128, 0, 158, 255])),
    ]);
    FiberAtlas::new(64, 64, vec![[0, 0, 64, 64]], maps).unwrap()
}

/// Strips that run over a ball from its top to its bottom.
fn wig() -> RenderGeometry {
    const STRIPS: usize = 40;
    const ROWS: usize = 24;
    let mut g = RenderGeometry::default();
    for strip in 0..STRIPS {
        let first = g.positions.len() as u32;
        for row in 0..ROWS {
            let t = row as f32 / (ROWS - 1) as f32;
            let down = 0.02 + t * (PI - 0.04);
            for edge in 0..2 {
                let turn = (strip as f32 + 1.06 * edge as f32) / STRIPS as f32 * 2.0 * PI;
                let out = Vec3::new(turn.sin() * down.sin(), down.cos(), turn.cos() * down.sin());
                g.positions.push(out * RADIUS);
                g.normals.push(out);
                g.uvs.push(Vec2::new(edge as f32, t));
            }
        }
        for row in 0..ROWS as u32 - 1 {
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| first + 2 * row + i);
            g.indices.extend([a, c, b, b, c, d]);
        }
    }
    g.render_to_logical = (0..g.positions.len() as u32).collect();
    g
}

fn white(size: Extent3d, dimension: TextureDimension, view: Option<TextureViewDimension>) -> Image {
    let one = half(1.0);
    let texel = [one, one, one, one].concat();
    let mut image = Image::new_fill(
        size,
        dimension,
        &texel,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image.texture_view_descriptor = view.map(|dimension| TextureViewDescriptor {
        dimension: Some(dimension),
        ..default()
    });
    image
}

/// The bytes of a half float for 1.
fn half(one: f32) -> [u8; 2] {
    assert_eq!(one, 1.0);
    0x3c00u16.to_le_bytes()
}

#[derive(Resource)]
struct Shoot {
    target: Handle<Image>,
    samples: u32,
    case: usize,
    frame: u32,
    lamps: Vec<Entity>,
    /// The mean of each ball, hair first, for each light.
    seen: Vec<[f32; 2]>,
}

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut hair: ResMut<Assets<HairMaterial>>,
    mut matt: ResMut<Assets<StandardMaterial>>,
    mut shoot: ResMut<Shoot>,
) {
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut target = Image::new_target_texture(2 * SIDE, SIDE, format, None);
    target.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    shoot.target = images.add(target);
    commands.spawn((
        Camera3d::default(),
        Hdr,
        Tonemapping::None,
        bevy::camera::Exposure { ev100: 7.0 },
        RenderTarget::Image(shoot.target.clone().into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 0.2,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 0.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
        if shoot.samples == 1 {
            Msaa::Off
        } else {
            Msaa::Sample4
        },
    ));
    let atlas = atlas();
    let fibers = FiberImages::new(&atlas);
    let geometry = wig();
    let attributes = strand_attributes(&geometry, &fibers);
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, geometry.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, attributes.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, geometry.uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, attributes.tangents)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, attributes.strands)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, attributes.shells)
    .with_inserted_indices(Indices::U32(geometry.indices));
    let (width, height) = fibers.layer_size();
    let mut layers = |data: &[u8], format| {
        let mut image = Image::new_uninit(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            format,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.data = Some(data.to_vec());
        image.texture_descriptor.mip_level_count = fibers.levels();
        image.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        });
        image.sampler = ImageSampler::linear();
        images.add(image)
    };
    let look = HairLook {
        pigment: [GRAY; 3],
        gray_pigment: [0.6; 3],
        gray: 0.0,
    };
    let material = HairMaterial::new(
        look,
        &fibers,
        layers(&fibers.color, TextureFormat::Rgba8UnormSrgb),
        layers(&fibers.surface, TextureFormat::Rgba8Unorm),
        layers(&fibers.flow, TextureFormat::Rgba8Unorm),
    );
    commands.spawn((
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(hair.add(material)),
        Transform::from_xyz(-0.1, 0.0, 0.0),
    ));
    // The hair hides what is behind it.
    let black = StandardMaterial {
        base_color: Color::BLACK,
        reflectance: 0.0,
        ..default()
    };
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.96 * RADIUS))),
        MeshMaterial3d(matt.add(black)),
        Transform::from_xyz(-0.1, 0.0, 0.0),
    ));
    let gray = StandardMaterial {
        base_color: Color::linear_rgb(GRAY, GRAY, GRAY),
        perceptual_roughness: 1.0,
        ..default()
    };
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(RADIUS).mesh().uv(64, 32))),
        MeshMaterial3d(matt.add(gray)),
        Transform::from_xyz(0.1, 0.0, 0.0),
    ));
}

/// Put up one light after the other and take a picture of each.
fn direct(world: &mut World) {
    world.resource_scope(|world, mut shoot: Mut<Shoot>| {
        let Some(&light) = LIGHTS.get(shoot.case) else {
            return;
        };
        if shoot.frame == 0 {
            shoot.lamps = put_up(world, light);
        }
        shoot.frame += 1;
        if shoot.frame == 12 {
            let target = shoot.target.clone();
            world.spawn(Screenshot::image(target)).observe(receive);
        }
        if shoot.seen.len() > shoot.case {
            for lamp in std::mem::take(&mut shoot.lamps) {
                world.despawn(lamp);
            }
            let mut views = world.query_filtered::<Entity, With<Camera3d>>();
            let view = views.single(world).unwrap();
            world.entity_mut(view).remove::<EnvironmentMapLight>();
            shoot.case += 1;
            shoot.frame = 0;
        }
    });
}

fn put_up(world: &mut World, light: Light) -> Vec<Entity> {
    // In white surroundings of this luminance a wall gets `LUX`.
    let luminance = LUX / PI;
    let mut images = world.resource_mut::<Assets<Image>>();
    let extent = |width, height, depth_or_array_layers| Extent3d {
        width,
        height,
        depth_or_array_layers,
    };
    let cube = images.add(white(
        extent(4, 4, 6),
        TextureDimension::D2,
        Some(TextureViewDimension::Cube),
    ));
    let voxels = images.add(white(extent(1, 2, 3), TextureDimension::D3, None));
    let panorama = EnvironmentMapLight {
        diffuse_map: cube.clone(),
        specular_map: cube,
        intensity: luminance,
        ..default()
    };
    let from = Vec3::new(-1.0, 1.0, 2.0);
    let distance = from.length();
    let aimed = Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y);
    let lamp = match light {
        Light::Panorama => {
            let mut views = world.query_filtered::<Entity, With<Camera3d>>();
            let view = views.single(world).unwrap();
            world.entity_mut(view).insert(panorama);
            return Vec::new();
        }
        Light::Probe => world.spawn((
            LightProbe::new(),
            panorama,
            Transform::from_scale(Vec3::splat(2.0)),
        )),
        Light::Volume => world.spawn((
            LightProbe::new(),
            IrradianceVolume {
                voxels,
                intensity: luminance,
                ..default()
            },
            Transform::from_scale(Vec3::splat(2.0)),
        )),
        Light::Sun => world.spawn((
            DirectionalLight {
                illuminance: LUX,
                shadow_maps_enabled: true,
                ..default()
            },
            aimed,
        )),
        Light::Point => world.spawn((
            PointLight {
                intensity: LUX * distance * distance * 4.0 * PI,
                range: 50.0,
                shadow_maps_enabled: true,
                ..default()
            },
            aimed,
        )),
        Light::Spot => world.spawn((
            SpotLight {
                intensity: LUX * distance * distance * 4.0 * PI,
                range: 50.0,
                outer_angle: 0.5,
                inner_angle: 0.4,
                shadow_maps_enabled: true,
                ..default()
            },
            aimed,
        )),
        // A square meter of the luminance L sends the power pi L.
        Light::Rect => world.spawn((
            RectLight {
                intensity: LUX * distance * distance * PI,
                range: 50.0,
                width: 1.0,
                height: 1.0,
                ..default()
            },
            aimed,
        )),
    };
    vec![lamp.id()]
}

fn receive(captured: On<ScreenshotCaptured>, mut shoot: ResMut<Shoot>) {
    let image = &captured.image;
    let data = image.data.as_ref().unwrap();
    let width = image.width() as usize;
    let mean = |left: usize| {
        let (mut sum, mut count) = (0.0, 0.0);
        for y in 0..SIDE as usize {
            for x in 0..SIDE as usize {
                let (dx, dy) = (x as f32 - 63.5, y as f32 - 63.5);
                // The outline of the hair is brighter: compare what faces the viewer.
                if dx.hypot(dy) < 40.0 {
                    let byte = data[(y * width + left + x) * 4 + 1];
                    let value = f32::from(byte) / 255.0;
                    sum += ((value + 0.055) / 1.055).powf(2.4);
                    count += 1.0;
                }
            }
        }
        sum / count
    };
    let seen = [mean(0), mean(SIDE as usize)];
    shoot.seen.push(seen);
}

fn shoot(samples: u32) -> Vec<[f32; 2]> {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .disable::<WinitPlugin>(),
    )
    .add_plugins(HairPlugin)
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(Shoot {
        target: Handle::default(),
        samples,
        case: 0,
        frame: 0,
        lamps: Vec::new(),
        seen: Vec::new(),
    })
    .add_systems(Startup, setup)
    .add_systems(Update, direct);
    app.finish();
    app.cleanup();
    for _ in 0..40 * LIGHTS.len() {
        app.update();
    }
    app.world().resource::<Shoot>().seen.clone()
}

#[test]
fn hair_is_as_bright_as_a_matt_ball_under_every_light() {
    if std::env::var_os("HUMAN_TEST_GPU").is_none() {
        return;
    }
    let mut wrong = Vec::new();
    for samples in [1, 4] {
        let seen = shoot(samples);
        assert_eq!(seen.len(), LIGHTS.len(), "a picture is missing");
        for (light, [hair, matt]) in LIGHTS.into_iter().zip(seen) {
            println!("{samples} samples, {light:?}: hair {hair:.3}, matt {matt:.3}");
            if matt < 0.01 || !(0.7..1.5).contains(&(hair / matt)) {
                wrong.push((light, samples));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

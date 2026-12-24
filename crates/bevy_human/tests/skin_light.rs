//! Pictures of a flat piece of skin.
//!
//! The first test draws the shadow of a narrow bar under each kind of lamp that has a shadow map. Light
//! travels in the tissue, red light the farthest: so the edge of the shadow is soft and red. The
//! shader takes 16 samples of the shadow map for it. The test compares them with the exact blur.
//!
//! The second one draws what an expression does to the skin: the tag of the mesh says how strongly it folds
//! and how far the lips are apart.
#![cfg(all(feature = "render", feature = "ips"))]
use bevy::{
    app::PluginsState,
    asset::RenderAssetUsages,
    camera::{CameraPlugin, Hdr, RenderTarget, ScalingMode},
    core_pipeline::{CorePipelinePlugin, tonemapping::Tonemapping},
    light::{
        CascadeShadowConfigBuilder, DirectionalLightShadowMap, LightPlugin, PointLightShadowMap,
    },
    mesh::{MeshPlugin, MeshTag},
    pbr::PbrPlugin,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
};
use bevy_human::{
    HumanPlugin,
    human_core::skin::expression,
    shading::{SkinMaterial, SkinShading},
};
use std::f32::consts::PI;

/// The edge of the picture in pixels and in meters.
const SIDE: u32 = 256;
const VIEW: f32 = 0.05;
/// How far the bar stands off the skin, and its width. It is as wide as the wing of a nose.
const GAP: f32 = 0.01;
const BAR: f32 = 0.008;
/// The radius of the spot and the point lamp over their distance, as of a lamp in a room.
const ROUND: f32 = 0.09;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lamp {
    Sun,
    Spot,
    Point,
}

impl Lamp {
    fn away(self) -> f32 {
        match self {
            Lamp::Point => 0.5,
            _ => 1.0,
        }
    }

    fn place(self) -> Vec3 {
        Vec3::new(-1.0, 0.0, 1.0).normalize() * self.away()
    }

    /// The light of the whole lamp at a place on the x axis, as a factor.
    fn falls_off(self, x: f32) -> f32 {
        match self {
            Lamp::Sun => 1.0,
            _ => self.place().z / self.place().distance(Vec3::X * x).powi(3),
        }
    }
}

/// The bytes of a picture, as a screen gets them.
#[derive(Resource, Default)]
struct Picture(Vec<[u8; 3]>);

/// An app with a camera that looks at the x-y plane, and the picture that it draws to.
fn stage() -> (App, Handle<Image>) {
    let mut app = App::new();
    // Not `DefaultPlugins`: where another crate of the same build has a window, they have the
    // window backend, which runs only on the main thread. Such a crate can also turn on glTF or
    // gizmos. Their systems have no plugin here, so they do nothing.
    app.set_error_handler(bevy::ecs::error::ignore);
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..default()
        },
        AssetPlugin::default(),
        RenderPlugin {
            synchronous_pipeline_compilation: true,
            ..default()
        },
        ImagePlugin::default(),
        MeshPlugin,
        CameraPlugin,
        LightPlugin,
        CorePipelinePlugin,
        PbrPlugin {
            gltf_enable_standard_materials: false,
            ..default()
        },
    ))
    .add_plugins(HumanPlugin)
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(GlobalAmbientLight::NONE)
    // Texels narrower than the edge of blue light.
    .insert_resource(DirectionalLightShadowMap { size: 4096 })
    .insert_resource(PointLightShadowMap { size: 4096 })
    .init_resource::<Picture>();
    while app.plugins_state() != PluginsState::Ready {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    let world = app.world_mut();
    let mut target = Image::new_target_texture(SIDE, SIDE, TextureFormat::Rgba8UnormSrgb, None);
    target.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let target = world.resource_mut::<Assets<Image>>().add(target);
    world.spawn((
        Camera3d::default(),
        Hdr,
        Msaa::Off,
        Tonemapping::None,
        bevy::camera::Exposure { ev100: 7.0 },
        RenderTarget::Image(target.clone().into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: VIEW,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 0.0, 0.5).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    (app, target)
}

/// Draw some frames until the picture is there.
fn shoot(mut app: App, target: Handle<Image>) -> Vec<[u8; 3]> {
    for _ in 0..12 {
        app.update();
    }
    app.world_mut()
        .spawn(Screenshot::image(target))
        .observe(receive);
    for _ in 0..20 {
        app.update();
    }
    std::mem::take(&mut app.world_mut().resource_mut::<Picture>().0)
}

fn receive(captured: On<ScreenshotCaptured>, mut picture: ResMut<Picture>) {
    let data = captured.image.data.as_ref().unwrap();
    let pixels = data.as_chunks::<4>().0.iter();
    picture.0 = pixels.map(|&[r, g, b, _]| [r, g, b]).collect();
}

fn linear(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// The picture of the skin in linear colors. The light comes from the left at 45 degrees, so the
/// shadow of the bar goes from `-BAR` to 0 on the x axis.
fn picture(lamp: Lamp) -> Vec<[f32; 3]> {
    let (mut app, target) = stage();
    let world = app.world_mut();
    let skin = SkinMaterial {
        base: StandardMaterial {
            base_color: Color::linear_rgb(0.5, 0.5, 0.5),
            // No reflection: the test looks at the light from the tissue.
            reflectance: 0.0,
            ..default()
        },
        extension: SkinShading::default(),
    };
    let skin = world.resource_mut::<Assets<SkinMaterial>>().add(skin);
    let wood = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(Color::BLACK);
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    let ground = meshes.add(Rectangle::new(0.2, 0.2));
    let bar = meshes.add(Cuboid::new(BAR, 0.2, 0.0001));
    world.spawn((Mesh3d(ground), MeshMaterial3d(skin)));
    world.spawn((
        Mesh3d(bar),
        MeshMaterial3d(wood),
        Transform::from_xyz(-GAP - 0.5 * BAR, 0.0, GAP),
    ));
    // The lit skin shall get the light of one candela at one meter, times 400.
    let lux = 400.0;
    let away = lamp.away();
    let radius = ROUND * away;
    // A bias along the normal would move the shadow to the side.
    let aimed = Transform::from_translation(lamp.place()).looking_at(Vec3::ZERO, Vec3::Y);
    match lamp {
        Lamp::Sun => world.spawn((
            DirectionalLight {
                illuminance: lux,
                shadow_maps_enabled: true,
                shadow_depth_bias: 0.001,
                shadow_normal_bias: 0.0,
                ..default()
            },
            CascadeShadowConfigBuilder {
                num_cascades: 1,
                maximum_distance: 0.8,
                ..default()
            }
            .build(),
            aimed,
        )),
        Lamp::Spot => world.spawn((
            SpotLight {
                intensity: lux * away * away * 4.0 * PI,
                range: 10.0,
                radius,
                outer_angle: 0.2,
                inner_angle: 0.19,
                shadow_maps_enabled: true,
                shadow_depth_bias: 0.001,
                shadow_normal_bias: 0.0,
                ..default()
            },
            aimed,
        )),
        Lamp::Point => world.spawn((
            PointLight {
                intensity: lux * away * away * 4.0 * PI,
                range: 10.0,
                radius,
                shadow_maps_enabled: true,
                shadow_depth_bias: 0.001,
                shadow_normal_bias: 0.0,
                ..default()
            },
            aimed,
        )),
    };
    let pixels = shoot(app, target);
    pixels.iter().map(|pixel| pixel.map(linear)).collect()
}

/// The column of a place on the x axis.
fn column(x: f32) -> usize {
    ((x / VIEW + 0.5) * SIDE as f32) as usize
}

/// The share of the light at a place on the x axis, from very many samples. Light comes out of
/// the tissue around the place where it went in, by a Gaussian of the width `tissue`. Each point
/// of a round lamp, of the size `lamp` over its distance, has a shadow of its own.
fn exact(x: f32, tissue: f32, lamp: f32) -> f32 {
    // Across the light, which comes at 45 degrees.
    let slant = std::f32::consts::FRAC_1_SQRT_2;
    let (from, half) = ((x + 0.5 * BAR) * slant, 0.5 * BAR * slant);
    let half_shadow = lamp * GAP / slant;
    let (mut light, mut sum) = (0.0, 0.0);
    for i in -60..=60 {
        let way = i as f32 / 20.0;
        for j in -20..=20 {
            let side = j as f32 / 20.5;
            let weight = (-0.5 * way * way).exp() * (1.0 - side * side).sqrt();
            sum += weight;
            if (from + way * tissue + side * half_shadow).abs() > half {
                light += weight;
            }
        }
    }
    light / sum
}

#[test]
#[ignore = "requires a native GPU"]
fn the_edge_of_a_shadow_on_skin_is_soft_and_red_without_grain() {
    let tissue = SkinShading::default().values.scatter.to_array();
    let mut wrong = Vec::new();
    for (lamp, size) in [
        (Lamp::Sun, 0.0047),
        (Lamp::Spot, ROUND),
        (Lamp::Point, ROUND),
    ] {
        let pixels = picture(lamp);
        let side = SIDE as usize;
        assert_eq!(pixels.len(), side * side, "{lamp:?}: no picture");
        let rows = side / 8..side * 7 / 8;
        let mean = |x: usize, channel: usize| {
            let sum: f32 = rows.clone().map(|y| pixels[y * side + x][channel]).sum();
            sum / rows.len() as f32
        };
        for channel in 0..3 {
            let lit = mean(column(0.018), channel);
            assert!((0.05..0.95).contains(&lit), "{lamp:?}: {lit}");
            // From the left of the shadow to the right of it. The bar hides what is before.
            let (mut most, mut grain) = (0.0f32, 0.0f32);
            for x in column(-GAP + 0.0005)..column(0.02) {
                let own = mean(x, channel);
                let place = ((x as f32 + 0.5) / SIDE as f32 - 0.5) * VIEW;
                let share = own / lit * lamp.falls_off(0.018) / lamp.falls_off(place);
                most = most.max((share - exact(place, tissue[channel], size)).abs());
                for y in rows.clone() {
                    grain = grain.max((pixels[y * side + x][channel] - own).abs() / lit);
                }
            }
            println!("{lamp:?}, channel {channel}: off by {most:.3}, grain {grain:.3}");
            // How far 16 samples may be off. The edge of blue light is as narrow as two or three
            // pixels here. A shadow with the width of blue for all colors is off by 0.37 in red.
            let limit = [0.10, 0.18, 0.22][channel];
            // One pixel may differ from its column by the noise of the samples: the most in blue,
            // which has few of them. It may not have the whole light, as a pixel has that misses
            // the bar and shines in the middle of the shadow.
            if most > limit || grain > 0.45 {
                wrong.push((lamp, channel, most, grain));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The pictures of a flat piece of the skin image, one for each tag, under a lamp from the side.
/// `low` and `high` are the corners of the piece, and `shade` is the painted occlusion.
fn pieces(tags: &[u32], [low, high]: [Vec2; 2], shade: f32) -> Vec<Vec<[u8; 3]>> {
    let (mut app, target) = stage();
    let world = app.world_mut();
    let folds = &human_face::skin::relief().unwrap()[2];
    let mut images = world.resource_mut::<Assets<Image>>();
    let mut image = |edge: u32, levels: u32, pixels: Vec<u8>| {
        let size = Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: 1,
        };
        let mut image = Image::new_uninit(
            size,
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.data = Some(pixels);
        image.texture_descriptor.mip_level_count = levels;
        images.add(image)
    };
    let folds = image(folds.edge, folds.levels, folds.pixels.clone());
    let flat = image(1, 1, vec![128, 128, 255, 255]);
    let shade = image(1, 1, vec![(shade * 255.0) as u8, 128, 0, 0]);
    let material = SkinMaterial {
        base: StandardMaterial {
            base_color: Color::linear_rgb(0.5, 0.4, 0.35),
            normal_map_texture: Some(flat),
            occlusion_texture: Some(shade),
            ..default()
        },
        extension: SkinShading {
            folds: Some(folds),
            ..default()
        },
    };
    let material = world.resource_mut::<Assets<SkinMaterial>>().add(material);
    let wide = VIEW / tags.len() as f32;
    let mut piece = Mesh::from(Rectangle::new(wide, VIEW));
    let uvs = [
        [high.x, low.y],
        [low.x, low.y],
        [low.x, high.y],
        [high.x, high.y],
    ];
    piece.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs.to_vec());
    piece.generate_tangents().unwrap();
    let piece = world.resource_mut::<Assets<Mesh>>().add(piece);
    for (i, tag) in tags.iter().enumerate() {
        world.spawn((
            Mesh3d(piece.clone()),
            MeshMaterial3d(material.clone()),
            MeshTag::with_type::<SkinMaterial>(*tag),
            Transform::from_xyz((i as f32 + 0.5) * wide - 0.5 * VIEW, 0.0, 0.0),
        ));
    }
    let lamp = DirectionalLight {
        illuminance: 400.0,
        ..default()
    };
    let place = Transform::from_xyz(-1.0, 1.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y);
    world.spawn((lamp, place));
    let pixels = shoot(app, target);
    let side = SIDE as usize;
    assert_eq!(pixels.len(), side * side, "no picture");
    let wide = side / tags.len();
    (0..tags.len())
        .map(|i| {
            let rows = pixels.chunks(side);
            rows.flat_map(|row| row[i * wide..(i + 1) * wide].iter().copied())
                .collect()
        })
        .collect()
}

/// The largest difference of two pictures in steps of the screen.
fn apart(a: &[[u8; 3]], b: &[[u8; 3]]) -> u8 {
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

#[test]
#[ignore = "requires a native GPU"]
fn an_expression_comes_without_steps_and_closed_lips_keep_their_paint() {
    // The forehead over the right brow. The tag has six bits for its folds.
    let window = expression::windows()[0];
    let of = |at: Vec2| (at - window.offset) / window.scale;
    let forehead = [Vec2::new(0.12, 0.08), Vec2::new(0.42, 0.42)]
        .map(|at| of(at).yx())
        .map(|at| at.clamp(window.low, window.high));
    let forehead = [forehead[0].min(forehead[1]), forehead[0].max(forehead[1])];
    let folds = pieces(&[0, 31, 32, 63], forehead, 1.0);
    let whole = apart(&folds[0], &folds[3]);
    let step = apart(&folds[1], &folds[2]);
    println!("the folds differ from smooth skin by {whole}, and one step by {step}");
    assert!(whole > 20, "{whole}");
    assert!(step <= 2, "{step}");

    // The line where the lips meet. The folds of the forehead do not touch it.
    let lips = pieces(&[0, 63, 255 << 24], expression::lips(), 0.16);
    assert_eq!(apart(&lips[0], &lips[1]), 0);
    let light = |piece: &[[u8; 3]]| piece.iter().map(|pixel| u32::from(pixel[1])).sum::<u32>();
    let [closed, open] = [0, 2].map(|i| light(&lips[i]));
    println!("light on the line of the lips: {closed} closed, {open} open");
    assert!(open > 2 * closed, "{closed} {open}");
}

//! The shadow of a narrow bar on skin, under each kind of lamp that has a shadow map. Light
//! travels in the tissue, red light the farthest: so the edge of the shadow is soft and red. The
//! shader takes 16 samples of the shadow map for it. The test compares them with the exact blur.
#![cfg(all(feature = "render", feature = "ips"))]
use bevy::{
    app::PluginsState,
    camera::{CameraPlugin, Hdr, RenderTarget, ScalingMode},
    core_pipeline::{CorePipelinePlugin, tonemapping::Tonemapping},
    light::{
        CascadeShadowConfigBuilder, DirectionalLightShadowMap, LightPlugin, PointLightShadowMap,
    },
    mesh::MeshPlugin,
    pbr::PbrPlugin,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{TextureFormat, TextureUsages},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
};
use bevy_human::{
    HumanPlugin,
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

#[derive(Resource, Default)]
struct Picture(Vec<[f32; 3]>);

/// The picture of the skin in linear colors. The light comes from the left at 45 degrees, so the
/// shadow of the bar goes from `-BAR` to 0 on the x axis.
fn picture(lamp: Lamp) -> Vec<[f32; 3]> {
    let mut app = App::new();
    // Not `DefaultPlugins`: where another crate of the same build has a window, they have the
    // window backend, which runs only on the main thread.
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
        PbrPlugin::default(),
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
    let linear = |byte: u8| {
        let value = f32::from(byte) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    picture.0 = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, _]| [r, g, b].map(linear))
        .collect();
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
            // which has few of them, 0.35 at present. It may not have the whole light, as a pixel
            // has that misses the bar and shines in the middle of the shadow. Such pixels were off
            // by 0.88.
            if most > limit || grain > 0.45 {
                wrong.push((lamp, channel, most, grain));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

//! Static scene: ground plane, lighting, camera, and status text.
//!
//! The recipe submission itself is driven by the session state machine on the
//! first frame; this system only builds the render scene.
use crate::{
    adapter::CaptureTarget,
    app::PreviewConfig,
    camera::{HeadFrame, Orbit, orbit_transform},
    cli::{Lighting, View},
    status::StatusText,
};
use bevy::{
    mesh::{Indices, Mesh, PrimitiveTopology},
    prelude::*,
    render::render_resource::TextureFormat,
};

#[derive(Component)]
pub(crate) struct Ground;

pub(crate) fn setup(
    mut commands: Commands,
    cfg: Res<PreviewConfig>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.spawn((
        Ground,
        Mesh3d(meshes.add(ground_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.35, 0.38, 0.42),
            perceptual_roughness: 0.95,
            unlit: true,
            cull_mode: None,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.002, 0.0),
        Visibility::Visible,
    ));
    let turn = Quat::from_rotation_y(cfg.light_yaw.to_radians());
    let mut light = |position: Vec3, aim: Vec3, illuminance, shadow_maps_enabled| {
        commands.spawn((
            DirectionalLight {
                illuminance,
                shadow_maps_enabled,
                ..default()
            },
            Transform::from_translation(turn * position).looking_at(aim, Vec3::Y),
        ));
    };
    let ambient = |brightness| AmbientLight {
        brightness,
        ..default()
    };
    let fill = match cfg.lighting {
        Lighting::Reference => {
            let aim = Vec3::Y * 0.9;
            if cfg.view.detail_lens() {
                light(Vec3::new(1.1, 2.2, 3.0), aim, 6_000., false);
                light(Vec3::new(-2.4, 0.5, 2.2), aim, 1_600., false);
                ambient(150.)
            } else {
                light(Vec3::new(2.2, 4.5, 3.0), aim, 6_000., false);
                ambient(80.)
            }
        }
        Lighting::Portrait => {
            // Light the sockets from near eye height. The third light separates
            // the silhouette of dark hair from the background.
            light(Vec3::new(2.65, 2.45, 3.2), Vec3::ZERO, 4_350., false);
            light(Vec3::new(-2.25, 0.24, 2.6), Vec3::ZERO, 960., false);
            light(Vec3::new(-2.0, 1.8, -2.0), Vec3::ZERO, 3_200., false);
            ambient(185.)
        }
        Lighting::Game => {
            // Match the starter and crowd examples without changing the host scene.
            light(Vec3::new(3.0, 5.0, 4.0), Vec3::ZERO, 9_000., true);
            AmbientLight::default()
        }
    };
    let mut orbit = match cfg.view {
        View::Front => Orbit {
            frame_initial: true,
            frame_head: None,
            yaw: 0.0,
            pitch: -0.08,
            distance: 2.55,
            focus: Vec3::new(0.0, 0.86, 0.0),
        },
        View::Side => Orbit {
            frame_initial: true,
            frame_head: None,
            yaw: std::f32::consts::FRAC_PI_2,
            pitch: -0.08,
            distance: 2.55,
            focus: Vec3::new(0.0, 0.86, 0.0),
        },
        View::Rear => Orbit {
            frame_initial: true,
            frame_head: None,
            yaw: std::f32::consts::PI,
            pitch: -0.08,
            distance: 2.55,
            focus: Vec3::new(0.0, 0.86, 0.0),
        },
        // The two close views start at the head of the default body. The first human
        // moves them to its own head; see `frame_head`.
        View::Face => Orbit {
            frame_initial: false,
            frame_head: Some(HeadFrame {
                below_eyes: 0.053,
                behind_eyes: 0.092,
                to_right_eye: 0.0,
                distance: 0.53,
            }),
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.53,
            focus: Vec3::new(0.0, 1.50, 0.03),
        },
        View::Mouth => Orbit {
            frame_initial: false,
            frame_head: Some(HeadFrame {
                below_eyes: 0.103,
                behind_eyes: 0.082,
                to_right_eye: 0.0,
                distance: 0.25,
            }),
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.25,
            focus: Vec3::new(0.0, 1.45, 0.04),
        },
        View::Lips => Orbit {
            frame_initial: false,
            frame_head: Some(HeadFrame {
                below_eyes: 0.068,
                behind_eyes: -0.02,
                to_right_eye: 0.0,
                distance: 0.33,
            }),
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.33,
            focus: Vec3::new(0.0, 1.47, 0.1),
        },
        View::Eyes => Orbit {
            frame_initial: false,
            frame_head: Some(HeadFrame {
                below_eyes: 0.0,
                behind_eyes: -0.01,
                to_right_eye: 0.0,
                distance: 0.42,
            }),
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.42,
            focus: Vec3::new(0.0, 1.54, 0.1),
        },
        View::Eye => Orbit {
            frame_initial: false,
            frame_head: Some(HeadFrame {
                below_eyes: 0.0,
                behind_eyes: -0.012,
                to_right_eye: 1.0,
                distance: 0.2,
            }),
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.2,
            focus: Vec3::new(-0.032, 1.54, 0.1),
        },
    };
    if cfg.focus.is_some() || cfg.distance.is_some() {
        // The command line gives the place of the camera: no automatic framing.
        orbit.frame_initial = false;
        orbit.frame_head = None;
        orbit.focus = cfg.focus.unwrap_or(orbit.focus);
        orbit.distance = cfg.distance.unwrap_or(orbit.distance).clamp(0.05, 12.0);
    }
    if let Some(yaw) = cfg.yaw {
        orbit.yaw = yaw.to_radians();
    }
    if let Some(pitch) = cfg.pitch {
        orbit.pitch = -pitch.to_radians().clamp(-1.5, 1.5);
    }
    let render_target = if let Some((width, height)) = cfg.offscreen_size {
        let mut image =
            Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
        image.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
        let handle = images.add(image);
        commands.insert_resource(CaptureTarget(handle.clone()));
        bevy::camera::RenderTarget::Image(handle.into())
    } else {
        bevy::camera::RenderTarget::default()
    };
    // The close views have a long lens: no distortion at a short distance.
    let (lens, near) = if cfg.view.detail_lens() {
        (12.0_f32, 0.02)
    } else {
        (45.0, 0.1)
    };
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: lens.to_radians(),
            near,
            ..default()
        }),
        render_target,
        bevy::core_pipeline::tonemapping::Tonemapping::Reinhard,
        fill,
        orbit_transform(&orbit),
        orbit,
    ));
    commands.spawn((
        StatusText,
        Text::new("loading"),
        TextFont {
            font_size: bevy::text::FontSize::Px(14.0),
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            left: px(18),
            max_width: px(460),
            ..default()
        },
    ));
}

fn ground_mesh() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::MAIN_WORLD | bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-4.0, 0.0, -4.0],
            [4.0, 0.0, -4.0],
            [4.0, 0.0, 4.0],
            [-4.0, 0.0, 4.0],
        ],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 4]);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    );
    mesh.insert_indices(Indices::U32(vec![0, 2, 1, 0, 3, 2]));
    mesh
}

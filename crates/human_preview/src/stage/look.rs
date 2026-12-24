//! The looks of the stage: the lamps, the panorama, the backdrop and the film stock.
use super::{
    backdrop::{BackdropMaterial, BackdropValues, mesh},
    environment,
    script::{self, LookName},
    set,
};
use bevy::{
    camera::Exposure,
    core_pipeline::tonemapping::Tonemapping,
    light::{GeneratedEnvironmentMapLight, NotShadowCaster},
    post_process::bloom::Bloom,
    prelude::*,
    render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection},
};

/// A lamp with a round front and soft shadows.
struct Lamp {
    from: Vec3,
    aim: Vec3,
    /// The light at the aim, in lux.
    lux: f32,
    color: Color,
    /// The radius of the front in meters. A larger lamp has softer shadows.
    radius: f32,
    shadows: bool,
}

impl Lamp {
    fn of(lamp: &script::Lamp) -> Result<Self, String> {
        let color = Srgba::hex(&lamp.color).map_err(|e| format!("the lamp {}: {e}", lamp.color))?;
        Ok(Self {
            from: Vec3::from(lamp.from),
            aim: Vec3::from(lamp.aim),
            lux: lamp.lux,
            color: color.into(),
            radius: lamp.radius,
            shadows: lamp.shadows,
        })
    }
}

struct Look {
    /// The scene of `light.ips`.
    scene: i32,
    /// The light of white surroundings, in cd/m².
    surroundings: f32,
    /// The turn of the panorama in degrees.
    turn: f32,
    lamps: Vec<Lamp>,
    /// The colour of the backdrop, linear, and its shades: see `BackdropValues`.
    backdrop: Vec3,
    shade: Vec4,
    exposure: f32,
    contrast: f32,
    saturation: f32,
    bloom: f32,
}

fn look(name: LookName) -> Look {
    let head = Vec3::new(0.0, 1.35, 0.0);
    let lamp = |from: [f32; 3], lux: f32, color: [f32; 3], radius: f32, shadows: bool| Lamp {
        from: Vec3::from(from),
        aim: head,
        lux,
        color: Color::linear_rgb(color[0], color[1], color[2]),
        radius,
        shadows,
    };
    match name {
        LookName::Studio => Look {
            scene: 1,
            surroundings: 560.0,
            turn: 0.0,
            lamps: vec![
                lamp([-2.0, 3.3, 3.0], 3500.0, [1.0, 0.95, 0.89], 0.45, true),
                lamp([2.6, 2.6, -2.8], 2400.0, [0.93, 0.97, 1.0], 0.35, false),
                lamp([-2.8, 2.4, -2.6], 1600.0, [1.0, 0.97, 0.93], 0.35, false),
            ],
            backdrop: Vec3::splat(4.2),
            shade: Vec4::new(0.42, 0.75, 0.0, 0.0),
            exposure: 9.7,
            contrast: 1.04,
            saturation: 1.0,
            bloom: 0.0,
        },
        LookName::Hero => Look {
            scene: 2,
            surroundings: 760.0,
            turn: 0.0,
            lamps: vec![
                lamp([-2.4, 2.8, 2.5], 3700.0, [1.0, 0.91, 0.80], 0.40, true),
                lamp([2.4, 2.5, -2.2], 3600.0, [1.0, 0.80, 0.58], 0.30, true),
                lamp([-2.5, 2.3, -2.4], 3000.0, [0.64, 0.79, 1.0], 0.30, true),
            ],
            backdrop: Vec3::new(0.105, 0.110, 0.122),
            shade: Vec4::new(0.35, 0.7, 0.55, 8.0),
            exposure: 9.7,
            contrast: 1.0,
            saturation: 1.0,
            bloom: 0.02,
        },
        LookName::Day => Look {
            scene: 3,
            surroundings: 1450.0,
            turn: 0.0,
            lamps: vec![lamp([-5.0, 8.0, 5.5], 2300.0, [1.0, 0.95, 0.87], 0.9, true)],
            backdrop: Vec3::new(0.42, 0.45, 0.47),
            shade: Vec4::new(0.55, 0.7, 0.25, 0.0),
            exposure: 9.7,
            contrast: 1.0,
            saturation: 1.0,
            bloom: 0.0,
        },
        LookName::Tavern => Look {
            scene: 4,
            surroundings: 1700.0,
            turn: 0.0,
            lamps: vec![
                lamp([-2.6, 1.7, 2.2], 2700.0, [1.0, 0.62, 0.32], 0.40, true),
                lamp([2.2, 2.4, -1.8], 2200.0, [1.0, 0.70, 0.42], 0.20, true),
                lamp([0.6, 3.0, 3.4], 700.0, [0.72, 0.82, 1.0], 0.60, false),
            ],
            backdrop: Vec3::new(0.100, 0.070, 0.047),
            shade: Vec4::new(0.3, 0.7, 0.5, 7.0),
            exposure: 9.7,
            contrast: 1.0,
            saturation: 1.0,
            bloom: 0.03,
        },
        LookName::Courtyard => Look {
            scene: 5,
            surroundings: 330.0,
            turn: 0.0,
            lamps: vec![
                // The lanterns on both sides of the camera, so that two people who look at each other
                // both have light on their faces. The last daylight behind, the fire at the side.
                lamp([-2.4, 2.6, 3.4], 2000.0, [1.0, 0.72, 0.45], 0.70, true),
                lamp([2.9, 2.3, 3.4], 850.0, [1.0, 0.74, 0.48], 0.80, true),
                lamp([3.0, 3.9, -3.0], 1500.0, [0.50, 0.66, 1.0], 0.45, true),
                lamp([-3.2, 1.9, -2.2], 1500.0, [1.0, 0.52, 0.20], 0.40, true),
            ],
            backdrop: Vec3::ZERO,
            shade: Vec4::ZERO,
            exposure: 9.2,
            contrast: 1.03,
            saturation: 1.0,
            bloom: 0.09,
        },
    }
}

/// Light the stage and dress the camera. `backdrop` replaces the colour of the look, and `lamps`
/// are added to its own.
pub(super) fn dress(
    world: &mut World,
    camera: Entity,
    name: LookName,
    backdrop: Option<&str>,
    lamps: &[script::Lamp],
) -> Result<(), String> {
    let mut look = look(name);
    for lamp in lamps {
        look.lamps.push(Lamp::of(lamp)?);
    }
    let cube = environment::cube(look.scene)?;
    let cube = world.resource_mut::<Assets<Image>>().add(cube);
    let section = ColorGradingSection {
        contrast: look.contrast,
        ..default()
    };
    world.entity_mut(camera).insert((
        GeneratedEnvironmentMapLight {
            environment_map: cube,
            intensity: look.surroundings,
            rotation: Quat::from_rotation_y(look.turn.to_radians()),
            ..default()
        },
        Exposure {
            ev100: look.exposure,
        },
        Tonemapping::TonyMcMapface,
        ColorGrading {
            global: ColorGradingGlobal {
                post_saturation: look.saturation,
                ..default()
            },
            shadows: section,
            midtones: section,
            highlights: section,
        },
        Bloom {
            intensity: look.bloom,
            ..Bloom::NATURAL
        },
    ));
    for lamp in &look.lamps {
        let distance = lamp.from.distance(lamp.aim);
        world.spawn((
            SpotLight {
                color: lamp.color,
                // A spot light spreads its power over a whole sphere.
                intensity: lamp.lux * distance * distance * 4.0 * std::f32::consts::PI,
                range: distance * 6.0,
                radius: lamp.radius,
                outer_angle: 0.62,
                inner_angle: 0.42,
                shadow_maps_enabled: lamp.shadows,
                contact_shadows_enabled: lamp.shadows,
                soft_shadows_enabled: lamp.shadows,
                shadow_depth_bias: 0.006,
                shadow_normal_bias: 0.9,
                shadow_map_near_z: 0.6,
                ..default()
            },
            Transform::from_translation(lamp.from).looking_at(lamp.aim, Vec3::Y),
        ));
    }
    if name == LookName::Courtyard {
        return set::build(world, camera);
    }
    let color = match backdrop {
        Some(text) => display_light(text)?,
        None => look.backdrop,
    };
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh(7.0));
    let material = BackdropMaterial {
        values: BackdropValues {
            color: color.extend(1.0),
            shade: look.shade,
        },
    };
    let material = world
        .resource_mut::<Assets<BackdropMaterial>>()
        .add(material);
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material), NotShadowCaster));
    Ok(())
}

/// A mirror ball that shows the panorama, and a ball of middle gray, beside a head.
pub(super) fn probes(world: &mut World, at: Vec3) {
    let ball = world
        .resource_mut::<Assets<Mesh>>()
        .add(Sphere::new(0.045).mesh().uv(64, 32));
    for (y, color, metallic, perceptual_roughness) in
        [(1.62, 0.98, 1.0, 0.02), (1.50, 0.18, 0.0, 0.9)]
    {
        let material = StandardMaterial {
            base_color: Color::linear_rgb(color, color, color),
            metallic,
            perceptual_roughness,
            ..default()
        };
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(material);
        let place = Transform::from_translation(at + Vec3::new(0.175, y, 0.05));
        world.spawn((Mesh3d(ball.clone()), MeshMaterial3d(material), place));
    }
}

/// The light that the tone mapping turns into about this `#rrggbb` colour.
fn display_light(text: &str) -> Result<Vec3, String> {
    let color = Srgba::hex(text).map_err(|e| format!("the backdrop {text}: {e}"))?;
    let linear = LinearRgba::from(color);
    // The curve compresses bright light: undo it with the curve of Reinhard, which is close.
    let open = |v: f32| (v / (1.02 - v.min(0.985))).min(6.0);
    Ok(Vec3::new(
        open(linear.red),
        open(linear.green),
        open(linear.blue),
    ))
}

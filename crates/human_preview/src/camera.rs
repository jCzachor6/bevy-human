//! Orbit camera: framing, mouse orbit/pan/zoom, and view presets.
use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton},
    prelude::*,
};
use bevy_human::HumanActive;

#[derive(Component)]
pub(crate) struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub focus: Vec3,
    pub frame_initial: bool,
}

pub(crate) fn orbit_transform(orbit: &Orbit) -> Transform {
    let rotation = Quat::from_euler(EulerRot::YXZ, orbit.yaw, orbit.pitch, 0.0);
    let position = orbit.focus + rotation * Vec3::new(0.0, 0.0, orbit.distance);
    Transform::from_translation(position).looking_at(orbit.focus, Vec3::Y)
}

pub(crate) fn frame_body(orbit: &mut Orbit, active: &HumanActive) {
    let size = active.rest_bounds.max - active.rest_bounds.min;
    let height = size.y.max(0.2);
    orbit.focus = Vec3::new(
        (active.rest_bounds.min.x + active.rest_bounds.max.x) * 0.5,
        active.rest_bounds.min.y + height * 0.5,
        0.0,
    );
    orbit.distance = (height * 1.6).max(size.x * 2.0).clamp(0.8, 12.0);
}

pub(crate) fn orbit(
    input: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut camera: Query<(&mut Transform, &mut Orbit), With<Camera3d>>,
    active: Query<&HumanActive>,
    mut exit: MessageWriter<AppExit>,
) {
    if input.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    for (mut transform, mut orbit) in &mut camera {
        if orbit.frame_initial
            && let Some(active) = active.iter().next()
        {
            frame_body(&mut orbit, active);
            orbit.frame_initial = false;
        }
        if buttons.pressed(MouseButton::Left) {
            orbit.yaw -= motion.delta.x * 0.005;
            orbit.pitch = (orbit.pitch - motion.delta.y * 0.005).clamp(-1.2, 1.2);
        }
        if buttons.pressed(MouseButton::Middle) {
            let right = transform.rotation * Vec3::X;
            let up = Vec3::Y;
            let distance = orbit.distance;
            orbit.focus += (-right * motion.delta.x + up * motion.delta.y) * distance * 0.0015;
        }
        if scroll.delta.y != 0.0 {
            orbit.distance = (orbit.distance - scroll.delta.y * 0.10).clamp(0.12, 12.0);
        }
        if input.just_pressed(KeyCode::Digit1) {
            orbit.yaw = 0.0;
            orbit.pitch = -0.08;
        }
        if input.just_pressed(KeyCode::Digit2) {
            orbit.yaw = std::f32::consts::FRAC_PI_2;
            orbit.pitch = -0.08;
        }
        if input.just_pressed(KeyCode::Digit3) {
            orbit.yaw = std::f32::consts::PI;
            orbit.pitch = -0.08;
        }
        if input.just_pressed(KeyCode::Digit4) {
            orbit.yaw = 0.0;
            orbit.pitch = -1.15;
        }
        if input.just_pressed(KeyCode::KeyF)
            && let Some(active) = active.iter().next()
        {
            frame_body(&mut orbit, active);
        }
        *transform = orbit_transform(&orbit);
    }
}

//! Orbit camera: framing, mouse orbit/pan/zoom, and view presets.
use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton},
    prelude::*,
};
use bevy_human::{HumanActive, HumanInspection, human_core::face::FaceKind};

#[derive(Component)]
pub(crate) struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub focus: Vec3,
    pub frame_initial: bool,
    /// A close view of the head that waits for the first human.
    pub frame_head: Option<HeadFrame>,
}

/// A close view of the head, relative to the point between the eyes of the default body.
#[derive(Clone, Copy)]
pub(crate) struct HeadFrame {
    /// Distance of the focus below the eyes, in meters.
    pub below_eyes: f32,
    /// Distance of the focus behind the eyes, in meters.
    pub behind_eyes: f32,
    /// The focus is this part of the way from the middle between the eyes to the
    /// right eye.
    pub to_right_eye: f32,
    pub distance: f32,
}

/// Distance between the eye centers of the default body, in meters.
const DEFAULT_EYE_DISTANCE: f32 = 0.0577;

/// The view of the key `5`: the face from the front, near enough to fill the window.
/// The camera turns about the middle of the head.
const FACE_CLOSE: HeadFrame = HeadFrame {
    below_eyes: 0.04,
    behind_eyes: 0.092,
    to_right_eye: 0.0,
    distance: 0.34,
};

/// Aim a close view at the head of this human. The eyes give its place and its size, so
/// a short, tall, or young human is framed as the default body. Returns false, and
/// changes nothing, when the human has no eyes.
pub(crate) fn frame_head(orbit: &mut Orbit, frame: HeadFrame, human: &HumanInspection) -> bool {
    let eyes = FaceKind::Eyes.asset();
    let Some(part) = human
        .generated
        .attachments
        .iter()
        .find(|part| part.asset == eyes)
    else {
        return false;
    };
    // The first half of the vertices is the right eye, the second half the left eye.
    let (right, left) = part
        .geometry
        .positions
        .split_at(part.geometry.positions.len() / 2);
    if right.is_empty() {
        return false;
    }
    let center = |eye: &[Vec3]| eye.iter().sum::<Vec3>() / eye.len() as f32;
    let (right, left) = (center(right), center(left));
    let scale = (right.distance(left) / DEFAULT_EYE_DISTANCE).clamp(0.4, 2.5);
    let middle = ((right + left) * 0.5).lerp(right, frame.to_right_eye);
    orbit.focus = Vec3::new(
        middle.x,
        middle.y - frame.below_eyes * scale,
        middle.z - frame.behind_eyes * scale,
    );
    orbit.distance = frame.distance * scale;
    true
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
    humans: Query<(&HumanActive, &HumanInspection)>,
    mut exit: MessageWriter<AppExit>,
) {
    if input.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    for (mut transform, mut orbit) in &mut camera {
        let human = humans.iter().next();
        if orbit.frame_initial
            && let Some((active, _)) = human
        {
            frame_body(&mut orbit, active);
            orbit.frame_initial = false;
        }
        if let Some(frame) = orbit.frame_head
            && let Some((_, human)) = human
        {
            // A human without eyes keeps the fixed view of the default body.
            frame_head(&mut orbit, frame, human);
            orbit.frame_head = None;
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
            // Use larger steps outside portrait range so the orbit can reach L3.
            let step = (orbit.distance * 0.08).max(0.10);
            orbit.distance = (orbit.distance - scroll.delta.y * step).clamp(0.12, 80.0);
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
        if input.just_pressed(KeyCode::Digit5)
            && let Some((_, human)) = human
        {
            // A human without eyes keeps the camera where it is.
            if frame_head(&mut orbit, FACE_CLOSE, human) {
                orbit.yaw = 0.0;
                orbit.pitch = 0.0;
            }
        }
        if input.just_pressed(KeyCode::KeyF)
            && let Some((active, _)) = human
        {
            frame_body(&mut orbit, active);
        }
        *transform = orbit_transform(&orbit);
    }
}

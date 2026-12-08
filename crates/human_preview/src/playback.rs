//! Animation playback: keyboard controls and extracted root motion.
use bevy::prelude::*;
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanRootMotion, human_core::recipe::RootMotion,
};

#[derive(Resource, Default)]
pub(crate) struct PlaybackState {
    pub pause_after_ready: bool,
}

#[derive(Component, Clone, Copy)]
pub(crate) struct PreviewMotionOrigin {
    pub translation: Vec3,
    pub rotation: Quat,
}

pub(crate) fn playback_controls(
    input: Res<ButtonInput<KeyCode>>,
    mut playback: ResMut<PlaybackState>,
    states: Query<&HumanBuildState>,
    mut animations: Query<&mut HumanAnimation>,
) {
    if playback.pause_after_ready
        && states
            .iter()
            .any(|state| matches!(state, HumanBuildState::Ready))
    {
        for mut animation in &mut animations {
            animation.set_paused(true);
        }
        playback.pause_after_ready = false;
    }
    for mut animation in &mut animations {
        if input.just_pressed(KeyCode::Space) {
            animation.playback.paused = !animation.playback.paused;
        }
        if input.just_pressed(KeyCode::ArrowLeft) {
            let time = (animation.playback.time - 0.1).max(0.0);
            animation.seek(time);
        }
        if input.just_pressed(KeyCode::ArrowRight) {
            let time = animation.playback.time + 0.1;
            animation.seek(time);
        }
        if input.just_pressed(KeyCode::Home) {
            animation.seek(0.0);
        }
        if input.just_pressed(KeyCode::KeyO) {
            let next = match animation.playback.root_motion {
                RootMotion::InPlace => RootMotion::Preserve,
                RootMotion::Preserve => RootMotion::Extract,
                RootMotion::Extract => RootMotion::InPlace,
            };
            animation.set_root_motion(next);
        }
        if input.just_pressed(KeyCode::BracketLeft) {
            let speed = (animation.playback.speed * 0.75).max(0.05);
            animation.set_speed(speed);
        }
        if input.just_pressed(KeyCode::BracketRight) {
            let speed = (animation.playback.speed * 1.333).min(8.0);
            animation.set_speed(speed);
        }
    }
}

pub(crate) fn apply_root_motion(
    mut commands: Commands,
    mut roots: Query<(
        Entity,
        &mut Transform,
        &HumanAnimation,
        &HumanRootMotion,
        Option<&PreviewMotionOrigin>,
    )>,
) {
    for (entity, mut transform, animation, root, origin) in &mut roots {
        let origin = match origin {
            Some(origin) => *origin,
            None => {
                let origin = PreviewMotionOrigin {
                    translation: transform.translation,
                    rotation: transform.rotation,
                };
                commands.entity(entity).insert(origin);
                origin
            }
        };
        if animation.playback.root_motion == RootMotion::Extract {
            transform.translation = origin.translation + root.delta.translation;
            transform.rotation = (origin.rotation * root.delta.rotation).normalize();
        } else {
            transform.translation = origin.translation;
            transform.rotation = origin.rotation;
        }
    }
}

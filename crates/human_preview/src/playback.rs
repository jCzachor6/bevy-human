//! Animation playback: keyboard controls and extracted root motion.
use bevy::prelude::*;
use bevy_human::{HumanAnimation, HumanRootMotion, human_core::recipe::RootMotion};

/// The pause state that the user selected. Each rebuild installs a new playback
/// that runs, so this state is applied again to every new animation.
#[derive(Resource, Default)]
pub(crate) struct PlaybackState {
    pub paused: bool,
}

#[derive(Component, Clone, Copy)]
pub(crate) struct PreviewMotionOrigin {
    pub translation: Vec3,
    pub rotation: Quat,
}

pub(crate) fn playback_controls(
    input: Res<ButtonInput<KeyCode>>,
    mut playback: ResMut<PlaybackState>,
    mut animations: Query<&mut HumanAnimation>,
    mut faces: Query<(&mut bevy_human::HumanFaceMotion, Has<HumanAnimation>)>,
) {
    if input.just_pressed(KeyCode::Space) {
        playback.paused = !playback.paused;
    }
    // Clip actors read the pause and seek state directly from HumanAnimation.
    for (mut motion, clip) in &mut faces {
        let paused = playback.paused && !clip;
        if motion.paused != paused {
            motion.paused = paused;
        }
    }
    for mut animation in &mut animations {
        if animation.playback.paused != playback.paused {
            animation.set_paused(playback.paused);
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

/// Each host that has an animation now, or had one before a reload.
type MotionHosts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Transform,
        Option<&'static HumanAnimation>,
        Option<&'static HumanRootMotion>,
        Option<&'static PreviewMotionOrigin>,
    ),
    Or<(With<HumanAnimation>, With<PreviewMotionOrigin>)>,
>;

/// Moves the preview host by the extracted root motion.
/// A root that has no extracted motion, or no animation after a reload, returns to its origin.
pub(crate) fn apply_root_motion(mut commands: Commands, mut roots: MotionHosts) {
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
        let (translation, rotation) = match (animation, root) {
            (Some(animation), Some(root))
                if animation.playback.root_motion == RootMotion::Extract =>
            {
                (
                    origin.translation + root.delta.translation,
                    (origin.rotation * root.delta.rotation).normalize(),
                )
            }
            _ => (origin.translation, origin.rotation),
        };
        if transform.translation != translation || transform.rotation != rotation {
            transform.translation = translation;
            transform.rotation = rotation;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_human::human_core::{
        AssetId, ContentDigest,
        animation::{AdaptedClip, ClipPlayback, ClipVariant, RootMotionDelta},
        rig::{LocalTransform, UAL1_JOINT_COUNT},
    };
    use std::sync::Arc;

    fn animation(root: Entity, policy: RootMotion) -> HumanAnimation {
        let rest = LocalTransform::default();
        let clip = AdaptedClip {
            id: AssetId::new("ual.core/animations/root_motion/Test").unwrap(),
            source_name: "Test".into(),
            variant: ClipVariant::RootMotion,
            source_digest: ContentDigest::of(b"source"),
            rig_signature: ContentDigest::of(b"rig"),
            adapter_version: 1,
            duration: 1.0,
            times: vec![0.0, 1.0],
            samples: vec![vec![rest; UAL1_JOINT_COUNT]; 2],
            rest_root: rest,
            holds: Vec::new(),
        };
        HumanAnimation::new(
            root,
            Vec::new(),
            Arc::new(clip),
            ClipPlayback::new(0.0, 1.0, true, false, policy),
            Vec::new(),
        )
    }

    fn controls_app(paused: bool) -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(PlaybackState { paused })
            .add_systems(Update, playback_controls);
        app
    }

    fn spawn_animation(app: &mut App) -> Entity {
        let root = app.world_mut().spawn_empty().id();
        let animation = animation(root, RootMotion::InPlace);
        app.world_mut().entity_mut(root).insert(animation);
        root
    }

    fn paused(app: &App, root: Entity) -> bool {
        app.world()
            .get::<HumanAnimation>(root)
            .unwrap()
            .playback
            .paused
    }

    #[test]
    fn the_paused_option_also_applies_to_the_animation_of_each_reload() {
        let mut app = controls_app(true);
        let first = spawn_animation(&mut app);
        app.update();
        assert!(paused(&app, first));

        // A reload removes the animation and installs a new one that runs.
        app.world_mut().entity_mut(first).remove::<HumanAnimation>();
        let reloaded = animation(first, RootMotion::InPlace);
        assert!(!reloaded.playback.paused);
        app.world_mut().entity_mut(first).insert(reloaded);
        app.update();
        assert!(paused(&app, first), "the reload lost the paused state");
    }

    #[test]
    fn space_changes_the_pause_state_that_later_animations_get() {
        let mut app = controls_app(true);
        let first = spawn_animation(&mut app);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        app.update();
        assert!(!paused(&app, first));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
        let second = spawn_animation(&mut app);
        app.update();
        assert!(!paused(&app, first) && !paused(&app, second));
    }

    #[test]
    fn the_host_returns_to_its_origin_when_a_reload_removes_the_animation() {
        let mut app = App::new();
        app.add_systems(Update, apply_root_motion);
        let start = Vec3::new(1.0, 0.0, -2.0);
        let root = app
            .world_mut()
            .spawn(Transform::from_translation(start))
            .id();
        let extract = animation(root, RootMotion::Extract);
        app.world_mut().entity_mut(root).insert((
            extract,
            HumanRootMotion {
                delta: RootMotionDelta {
                    translation: Vec3::new(0.0, 0.0, 3.0),
                    rotation: Quat::IDENTITY,
                },
                ..default()
            },
        ));
        app.update();
        let moved = app.world().get::<Transform>(root).unwrap().translation;
        assert!((moved - (start + Vec3::new(0.0, 0.0, 3.0))).length() < 1e-6);

        app.world_mut()
            .entity_mut(root)
            .remove::<(HumanAnimation, HumanRootMotion)>();
        app.update();
        let restored = app.world().get::<Transform>(root).unwrap().translation;
        assert!(
            (restored - start).length() < 1e-6,
            "the host stayed at the extracted position: {restored:?}"
        );
    }
}

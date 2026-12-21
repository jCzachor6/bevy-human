//! Independent native playback and facial-layer application.
use crate::{
    HumanAnimation, HumanFacialPose, HumanGameDriven, HumanHostPose, HumanRootMotion,
    face_motion::Motion,
};
use bevy::prelude::*;
use human_core::animation::RootMotionDelta;

type NativeAnimation = (
    Entity,
    &'static mut HumanAnimation,
    Option<&'static crate::HumanSkeleton>,
    Has<HumanHostPose>,
    Has<crate::game::RestoredPlayback>,
);

/// Plays the clip of each `HumanAnimation`. A root that the game layer drives
/// ([`HumanGameDriven`]) is skipped: the game layer is then the one writer of its joints and of
/// its `HumanRootMotion`.
///
/// While the host owns the pose ([`HumanHostPose`]), the clip time stands and no joint is
/// written. The step of the root motion is then the identity and the offset stays, so the frame
/// in which the host gives the pose back moves by one frame of the clip and does not jump.
///
/// Every joint of the clip is written in every frame in which the host does not own the pose,
/// also on a pause, so a correction
/// that a host applies after this system starts from the clip again in each frame.
pub(crate) fn update_animations(
    time: Res<Time>,
    mut animations: Query<NativeAnimation, Without<HumanGameDriven>>,
    mut roots: Query<&mut HumanRootMotion>,
    #[cfg(feature = "render")] mut displays: Query<&mut crate::lod::pose::Display>,
    mut transforms: Query<&mut Transform>,
) {
    for (entity, mut animation, skeleton, hosted, restored) in &mut animations {
        let delta = if restored { 0.0 } else { time.delta_secs() };
        if hosted {
            if let Ok(mut value) = roots.get_mut(entity)
                && value.step != RootMotionDelta::default()
            {
                value.step = RootMotionDelta::default();
            }
            continue;
        }
        #[cfg(not(feature = "render"))]
        let sample = animation.advance(delta);
        #[cfg(feature = "render")]
        let sample = if let Ok(mut display) = displays.get_mut(entity) {
            let animation = &mut *animation;
            let mut sample =
                animation
                    .playback
                    .advance_display(&animation.clip, delta, display.sample);
            sample.local = display.pose(sample.local);
            sample
        } else {
            animation.advance(delta)
        };
        if let Ok(mut value) = roots.get_mut(entity) {
            // One advance per frame: `step` is the motion of this frame only.
            value.delta = sample.root_motion.unwrap_or_default();
            value.step = sample.step.unwrap_or_default();
        }
        let count = sample
            .local
            .len()
            .min(animation.joints.len())
            .min(skeleton.map_or(usize::MAX, |s| s.canonical_joints));
        for index in 0..count {
            if let Ok(mut transform) = transforms.get_mut(animation.joints[index]) {
                transform.set_if_neq(Transform::from_matrix(sample.local[index].matrix()));
            }
        }
    }
}

type FaceChanges = Or<(Changed<HumanFacialPose>, Changed<Motion>)>;

/// Resample only when the authored layer or its temporary controls change.
pub(crate) fn update_faces(
    faces: Query<(&HumanFacialPose, Option<&Motion>, Has<HumanHostPose>), FaceChanges>,
    mut transforms: Query<&mut Transform>,
) {
    for (face, motion, hosted) in &faces {
        if motion.is_some() && hosted {
            continue;
        }
        let Ok(local) = motion.map_or_else(|| face.layer.evaluate(), |m| m.evaluate(&face.layer))
        else {
            continue;
        };
        for index in &face.layer.mask {
            let Some(joint) = face.joints.get(*index as usize) else {
                continue;
            };
            if let (Some(mut transform), Some(value)) =
                (transforms.get_mut(*joint).ok(), local.get(*index as usize))
            {
                transform.set_if_neq(Transform::from_matrix(value.matrix()));
            }
        }
    }
}

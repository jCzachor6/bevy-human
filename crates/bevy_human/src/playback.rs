//! Independent native playback and facial-layer application.
use crate::{HumanAnimation, HumanFacialPose, HumanGameDriven, HumanRootMotion};
use bevy::prelude::*;
use human_core::rig::UAL1_JOINT_COUNT;

/// Plays the clip of each `HumanAnimation`. A root that the game layer drives
/// ([`HumanGameDriven`]) is skipped: the game layer is then the one writer of its joints and of
/// its `HumanRootMotion`.
pub(crate) fn update_animations(
    time: Res<Time>,
    mut animations: Query<(Entity, &mut HumanAnimation), Without<HumanGameDriven>>,
    mut roots: Query<&mut HumanRootMotion>,
    mut transforms: Query<&mut Transform>,
) {
    let delta = time.delta_secs();
    for (entity, mut animation) in &mut animations {
        let sample = animation.advance(delta);
        if let Ok(mut value) = roots.get_mut(entity) {
            // One advance per frame: `step` is the motion of this frame only.
            value.delta = sample.root_motion.unwrap_or_default();
            value.step = sample.step.unwrap_or_default();
        }
        let count = sample
            .local
            .len()
            .min(animation.joints.len())
            .min(UAL1_JOINT_COUNT);
        for index in 0..count {
            if let Ok(mut transform) = transforms.get_mut(animation.joints[index]) {
                *transform = Transform::from_matrix(sample.local[index].matrix());
            }
        }
    }
}

/// The clip writes only canonical joints, so a face pose stays valid until its layer changes.
pub(crate) fn update_faces(
    faces: Query<&HumanFacialPose, Changed<HumanFacialPose>>,
    mut transforms: Query<&mut Transform>,
) {
    for face in &faces {
        let Ok(local) = face.layer.evaluate() else {
            continue;
        };
        for index in &face.layer.mask {
            let Some(joint) = face.joints.get(*index as usize) else {
                continue;
            };
            if let (Some(mut transform), Some(value)) =
                (transforms.get_mut(*joint).ok(), local.get(*index as usize))
            {
                *transform = Transform::from_matrix(value.matrix());
            }
        }
    }
}

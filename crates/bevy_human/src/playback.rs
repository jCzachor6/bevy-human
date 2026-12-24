//! Independent native playback and facial-layer application.
use crate::{
    HumanAnimation, HumanFacialPose, HumanGameDriven, HumanHostPose, HumanRootMotion,
    face_motion::Motion,
};
use bevy::prelude::*;
use human_core::{
    animation::RootMotionDelta,
    outline::{Clearances, Outline},
    rig::{FittedRig, Helper, LocalTransform, UAL1_JOINT_COUNT},
};
use std::sync::Arc;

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

/// The dressed body that the arms of a human keep out of, and how far they are moved now.
#[derive(Component)]
pub(crate) struct ArmRoom {
    outline: Arc<Outline>,
    /// Nothing before the first pose, which gets its whole clearance at once.
    shown: Option<Clearances>,
}

impl ArmRoom {
    pub fn new(outline: Arc<Outline>) -> Self {
        Self {
            outline,
            shown: None,
        }
    }

    /// The pose of the next frame has the clearance of the last one in itself, or needs none.
    pub fn start_again(&mut self) {
        self.shown = Some(Clearances::default());
    }
}

/// The arms of a clip lie on the clothes of this human, not in them. This runs on the pose of the
/// clips and of the game layer, before the corrections of the host. A pose that the host makes itself stays.
pub(crate) fn clear_arms(
    time: Res<Time>,
    mut actors: Query<(&mut ArmRoom, &crate::HumanSkeleton, Has<HumanHostPose>)>,
    mut transforms: Query<&mut Transform>,
) {
    let mut locals = Vec::with_capacity(UAL1_JOINT_COUNT);
    for (mut room, skeleton, hosted) in &mut actors {
        if hosted {
            room.start_again();
            continue;
        }
        let mut moved = false;
        locals.clear();
        for joint in skeleton.joints.iter().take(UAL1_JOINT_COUNT) {
            let Ok(joint) = transforms.get_mut(*joint) else {
                break;
            };
            moved |= joint.is_changed();
            locals.push(LocalTransform {
                translation: joint.translation,
                rotation: joint.rotation,
                scale: joint.scale,
            });
        }
        if !moved || locals.len() < UAL1_JOINT_COUNT {
            continue;
        }
        let before = room.shown.map(|shown| (shown, time.delta_secs()));
        room.shown = Some(room.outline.clear(&mut locals, before));
        for index in room.outline.joints() {
            if let Ok(mut joint) = transforms.get_mut(skeleton.joints[index]) {
                let turned = joint.with_rotation(locals[index].rotation);
                joint.set_if_neq(turned);
            }
        }
    }
}

/// The helpers of a skeleton: the joint of each one and the joint that it follows.
#[derive(Component)]
pub(crate) struct SkinHelpers(Vec<(Entity, Entity, Helper)>);

impl SkinHelpers {
    pub fn new(rig: &FittedRig, joints: &[Entity]) -> Self {
        let helpers = rig.helpers().into_iter();
        Self(
            helpers
                .map(|helper| (joints[helper.joint], joints[helper.driver], helper))
                .collect(),
        )
    }
}

/// The joints that only shape the skin take their parts of the turns of the pose.
pub(crate) fn follow_joints(skeletons: Query<&SkinHelpers>, mut transforms: Query<&mut Transform>) {
    for helpers in &skeletons {
        for (joint, driver, helper) in &helpers.0 {
            let Ok(driver) = transforms.get_mut(*driver) else {
                continue;
            };
            if !driver.is_changed() {
                continue;
            }
            let own = helper.follow(&LocalTransform {
                translation: driver.translation,
                rotation: driver.rotation,
                scale: driver.scale,
            });
            if let Ok(mut transform) = transforms.get_mut(*joint) {
                transform.set_if_neq(Transform {
                    translation: own.translation,
                    rotation: own.rotation,
                    scale: own.scale,
                });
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

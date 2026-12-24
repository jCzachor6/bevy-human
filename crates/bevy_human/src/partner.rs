//! Two humans whose clips hold hands.
use crate::{
    HumanActionClips, HumanActions, HumanAnimation, HumanGameDriven, HumanHostPose, HumanSkeleton,
};
use bevy::{prelude::*, transform::helper::TransformHelper};
use human_core::{
    animation::{AdaptedClip, clip_time},
    reach::{self, Hold},
    rig::{LocalTransform, UAL1_JOINT_COUNT},
};

/// The partner in a clip for two humans, such as a dance.
///
/// The clips of a pair know when a hand holds one of the partner. In these times the arms of both
/// move in [`HumanPlaybackSet::Ik`](crate::HumanPlaybackSet::Ik) until the hands meet, on any two
/// bodies. Both humans stand at the same place and start their clips together. The component on one
/// of them is enough, and both can have it.
///
/// ```
/// # use bevy::prelude::*;
/// # use bevy_human::{HumanPartner, HumanRequest};
/// fn pair(mut commands: Commands, man: HumanRequest, woman: HumanRequest) {
///     let man = commands.spawn((man, Transform::default())).id();
///     commands.spawn((woman, Transform::default(), HumanPartner(man)));
/// }
/// ```
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumanPartner(pub Entity);

type Human = (
    Option<&'static HumanPartner>,
    &'static HumanSkeleton,
    Option<&'static HumanAnimation>,
    Option<&'static HumanActions>,
    Option<&'static HumanActionClips>,
    Has<HumanGameDriven>,
    Has<HumanHostPose>,
);

/// The holds of a clip that count at its time, with their weights.
fn due(clip: &AdaptedClip, time: f32, looping: bool) -> Vec<(Hold, f32)> {
    reach::due(&clip.holds, time, looping.then_some(clip.duration))
}

pub(crate) fn hold_hands(
    humans: Query<Human>,
    pairs: Query<(Entity, &HumanPartner)>,
    mut sets: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (own, partner) in &pairs {
        let Ok([first, second]) = humans.get_many([own, partner.0]) else {
            continue;
        };
        // When both name each other, one of them does the work.
        if second.0.is_some_and(|back| back.0 == own) && partner.0 < own {
            continue;
        }
        let (_, skeleton, animation, actions, clips, driven, hosted) = first;
        // The pose of a host stays as it is.
        if hosted || second.6 {
            continue;
        }
        let action = actions.and_then(HumanActions::current);
        let action = action.as_ref().and_then(|now| {
            let ready = clips?.get(&now.action)?;
            let looping = ready.action.looping;
            let time = clip_time(now.time, ready.clip.duration, looping);
            Some(due(ready.clip, time, looping))
        });
        let holds = match (action, animation) {
            (Some(holds), _) if !holds.is_empty() => holds,
            (_, Some(animation)) if !driven => {
                let playback = &animation.playback;
                due(&animation.clip, playback.time, playback.looping)
            }
            _ => continue,
        };
        if holds.is_empty() {
            continue;
        }
        let skeletons = [skeleton, second.1];
        let helper = sets.p0();
        let roots = skeletons.map(|skeleton| helper.compute_global_transform(skeleton.root));
        let [Ok(first_root), Ok(second_root)] = roots else {
            continue;
        };
        let roots = [first_root, second_root].map(|root| root.to_matrix());
        let mut transforms = sets.p1();
        let [Some(mut a), Some(mut b)] = skeletons.map(|skeleton| pose(skeleton, &transforms))
        else {
            continue;
        };
        for (hold, weight) in holds {
            let sides = [hold.own, hold.other];
            reach::join(
                [&mut a, &mut b],
                [&roots[0], &roots[1]],
                sides,
                hold.grip,
                weight,
            );
        }
        for (skeleton, pose) in skeletons.iter().zip([a, b]) {
            for joint in reach::joints() {
                if let Ok(mut transform) = transforms.get_mut(skeleton.joints[joint]) {
                    let turned = transform.with_rotation(pose[joint].rotation);
                    transform.set_if_neq(turned);
                }
            }
        }
    }
}

/// The canonical joints of a skeleton. `None` when one of them is missing.
fn pose(
    skeleton: &HumanSkeleton,
    transforms: &Query<&mut Transform>,
) -> Option<Vec<LocalTransform>> {
    if skeleton.canonical_joints != UAL1_JOINT_COUNT {
        return None;
    }
    let joints = skeleton.joints.iter().take(UAL1_JOINT_COUNT);
    joints
        .map(|joint| {
            transforms.get(*joint).ok().map(|joint| LocalTransform {
                translation: joint.translation,
                rotation: joint.rotation,
                scale: joint.scale,
            })
        })
        .collect()
}

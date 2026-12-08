//! Bone lines for the canonical and supplementary skeleton joints.
use crate::inspection::{InspectionStrategy, ModeDrawCtx};
use bevy::prelude::*;

pub struct Skeleton;

impl InspectionStrategy for Skeleton {
    fn key(&self) -> Option<KeyCode> {
        Some(KeyCode::KeyK)
    }

    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos) {
        let generated = &ctx.inspection.generated;
        let (Some(rig), Some(skeleton)) = (generated.rig.as_ref(), ctx.skeleton) else {
            return;
        };
        for (index, bone) in rig.bones.iter().enumerate() {
            let Some(parent) = bone.parent else {
                continue;
            };
            let (Some(joint), Some(parent_joint)) = (
                skeleton.joints.get(index),
                skeleton.joints.get(parent as usize),
            ) else {
                continue;
            };
            let (Some(joint), Some(parent_joint)) =
                ((ctx.joints)(*joint), (ctx.joints)(*parent_joint))
            else {
                continue;
            };
            let color = if index < skeleton.canonical_joints {
                Color::srgb(0.0, 0.85, 1.0)
            } else {
                Color::srgb(1.0, 0.65, 0.15)
            };
            gizmos.line(parent_joint.translation(), joint.translation(), color);
        }
    }
}

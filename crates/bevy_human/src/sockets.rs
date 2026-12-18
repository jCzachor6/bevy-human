//! Placement of game items at the joints of a human.
use crate::{HumanJointRoles, HumanSkeleton, HumanSocket, HumanSocketBinding};
use bevy::{prelude::*, transform::helper::TransformHelper};
use human_core::rig::UAL1_ROLES;

/// Set the `Transform` of every item with a `HumanSocket` so that its world transform is the
/// joint times the grip. The joints are not propagated yet, so the world transforms come from
/// the local transforms up the hierarchy.
pub(crate) fn place_sockets(
    mut sockets: Query<(Entity, &mut HumanSocket, Option<&ChildOf>)>,
    skeletons: Query<(&HumanSkeleton, Option<&HumanJointRoles>)>,
    mut transforms: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (item, mut socket, parent) in &mut sockets {
        // A skeleton without installed roles, for example one that a test builds, has the UAL1 roles.
        let actor = skeletons.get(socket.actor).ok();
        let map = actor
            .and_then(|(_, roles)| roles.map(HumanJointRoles::map))
            .unwrap_or(&UAL1_ROLES);
        let (binding, resolved, missing) = socket.resolve(actor.map(|(skeleton, _)| skeleton), map);
        let local = match binding {
            HumanSocketBinding::Bound { joint, .. } => {
                local_transform(&transforms.p0(), joint, &socket.grip, parent)
            }
            HumanSocketBinding::Unbound => None,
        };
        // A joint without a transform cannot hold an item, so the item is not attached.
        let (binding, missing) = match (local, binding) {
            (None, HumanSocketBinding::Bound { .. }) => {
                (HumanSocketBinding::Unbound, Some(socket.missing_joint()))
            }
            _ => (binding, missing),
        };
        HumanSocket::remember(
            &mut socket,
            binding,
            resolved.filter(|_| local.is_some()),
            missing,
        );
        if let Some(local) = local
            && let Ok(mut transform) = transforms.p1().get_mut(item)
        {
            transform.set_if_neq(local);
        }
    }
}

/// The transform of an item in the space of its parent, or `None` while a world transform
/// cannot be computed or the result is not a finite transform.
fn local_transform(
    helper: &TransformHelper,
    joint: Entity,
    grip: &Transform,
    parent: Option<&ChildOf>,
) -> Option<Transform> {
    let target = helper.compute_global_transform(joint).ok()? * *grip;
    let local = match parent {
        Some(parent) => {
            target.reparented_to(&helper.compute_global_transform(parent.parent()).ok()?)
        }
        None => target.compute_transform(),
    };
    (local.translation.is_finite() && local.rotation.is_finite() && local.scale.is_finite())
        .then_some(local)
}

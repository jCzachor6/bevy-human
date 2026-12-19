//! Placement of game items at the joints of a human.
use crate::{HumanJointRoles, HumanSkeleton, HumanSocket, HumanSocketBinding};
use bevy::{prelude::*, transform::helper::TransformHelper};
use human_core::{
    profile::RigProfile,
    rig::{JointRoleMap, UAL1_ROLES},
};

/// Installed profiles have priority. Recognize a host's compact skeleton as
/// well as legacy partial UAL skeletons that have no role component.
fn role_map(
    skeleton: Option<&HumanSkeleton>,
    roles: Option<&HumanJointRoles>,
) -> &'static JointRoleMap {
    roles
        .filter(|r| skeleton.is_some_and(|s| s.generation == r.generation && s.root == r.root))
        .map(HumanJointRoles::map)
        .or_else(|| RigProfile::for_names(&skeleton?.names).map(|p| p.roles))
        .unwrap_or(&UAL1_ROLES)
}

/// Bind every item of `actor` to the joint that its socket names in the skeleton that the actor
/// has now, or leave it without a joint when the actor has none. A rebuild calls this right after
/// it installs the new skeleton and before it despawns the previous joints, so that from then on
/// no socket names a despawned joint. The joint is found as in [`place_sockets`], which keeps the
/// placement of the items in the pose of each frame.
pub(crate) fn rebind_sockets(world: &mut World, actor: Entity) {
    let skeleton = world.get::<HumanSkeleton>(actor).cloned();
    let map = role_map(skeleton.as_ref(), world.get::<HumanJointRoles>(actor));
    let mut sockets = world.query::<&mut HumanSocket>();
    for mut socket in sockets.iter_mut(world) {
        if socket.actor != actor {
            continue;
        }
        let (binding, resolved, missing) = socket.resolve(skeleton.as_ref(), map);
        HumanSocket::remember(&mut socket, binding, resolved, missing);
    }
}

/// Set the `Transform` of every item with a `HumanSocket` so that its world transform is the
/// joint times the grip. The joints are not propagated yet, so the world transforms come from
/// the local transforms up the hierarchy.
pub(crate) fn place_sockets(
    mut sockets: Query<(Entity, &mut HumanSocket, Option<&ChildOf>)>,
    skeletons: Query<(&HumanSkeleton, Option<&HumanJointRoles>)>,
    mut transforms: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (item, mut socket, parent) in &mut sockets {
        let actor = skeletons.get(socket.actor).ok();
        let map = role_map(actor.map(|(s, _)| s), actor.and_then(|(_, roles)| roles));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HumanSocketMissing;
    use human_core::{ContentDigest, rig::JointRole};
    use std::sync::Arc;

    const NAMES: [&str; 4] = ["root", "pelvis", "spine_03", "hand_r"];

    /// A skeleton of `NAMES` for the root, with new joint entities, and no roles.
    fn install(world: &mut World, root: Entity, generation: u64, names: &[&str]) -> Vec<Entity> {
        let joints: Vec<Entity> = names
            .iter()
            .map(|_| world.spawn(Transform::default()).id())
            .collect();
        world.entity_mut(root).insert(HumanSkeleton {
            root,
            generation,
            names: names.iter().map(|name| name.to_string()).collect(),
            joints: joints.clone(),
            inverse_binds: Arc::new(Vec::new()),
            canonical_joints: names.len(),
            signature: ContentDigest::of(b"rig"),
        });
        joints
    }

    fn socket(world: &World, item: Entity) -> HumanSocket {
        world.get::<HumanSocket>(item).unwrap().clone()
    }

    #[test]
    fn g5_compact_skeleton_rebinds_by_role_and_reports_absent_shoulders() {
        use human_core::profile::{COMPACT, UAL1};
        let mut world = World::new();
        let actor = world.spawn_empty().id();
        let item = world
            .spawn(HumanSocket::right_hand(actor, Transform::IDENTITY))
            .id();
        let strap = world
            .spawn(HumanSocket::at_role(
                actor,
                JointRole::LeftShoulder,
                Transform::IDENTITY,
            ))
            .id();
        for (generation, profile) in [(1, &UAL1), (2, &COMPACT)] {
            let joints = install(&mut world, actor, generation, profile.names);
            let skeleton = world.get::<HumanSkeleton>(actor).unwrap();
            let found = RigProfile::for_names(&skeleton.names).unwrap();
            let roles = HumanJointRoles::resolve(found.roles, skeleton);
            let hand = roles.get(JointRole::RightHand).unwrap();
            assert!(joints.contains(&hand));
            world.entity_mut(actor).insert(roles);
            rebind_sockets(&mut world, actor);
            assert_eq!(socket(&world, item).joint(), Some(hand));
            assert_eq!(
                socket(&world, strap).missing(),
                (generation == 2).then_some(HumanSocketMissing::Role(JointRole::LeftShoulder))
            );
        }
        assert!(COMPACT.roles.eyes.is_none());
    }

    #[test]
    fn a_rebuild_binds_the_items_to_the_new_joints_before_the_old_ones_go() {
        let mut world = World::new();
        let root = world.spawn_empty().id();
        let other = world.spawn_empty().id();
        install(&mut world, other, 1, &NAMES);
        let old = install(&mut world, root, 1, &NAMES);
        let by_role = world
            .spawn(HumanSocket::right_hand(root, Transform::IDENTITY))
            .id();
        let by_name = world
            .spawn(HumanSocket::new(root, "spine_03", Transform::IDENTITY))
            .id();
        let theirs = world
            .spawn(HumanSocket::right_hand(other, Transform::IDENTITY))
            .id();
        rebind_sockets(&mut world, root);
        assert_eq!(socket(&world, by_role).joint(), Some(old[3]));
        assert_eq!(socket(&world, by_name).joint(), Some(old[2]));

        // The new skeleton is installed while the old joints are alive. After the rebind no
        // socket of the root names an old joint, and the sockets of another actor stay.
        let new = install(&mut world, root, 2, &NAMES);
        assert!(old.iter().all(|joint| world.get_entity(*joint).is_ok()));
        rebind_sockets(&mut world, root);
        for joint in &old {
            world.despawn(*joint);
        }
        let (a, b) = (socket(&world, by_role), socket(&world, by_name));
        assert_eq!(a.joint(), Some(new[3]));
        assert_eq!(b.joint(), Some(new[2]));
        assert_eq!(
            a.binding(),
            HumanSocketBinding::Bound {
                joint: new[3],
                generation: 2
            }
        );
        assert_eq!(a.missing(), None);
        // Another actor is bound to the skeleton of its own.
        assert_eq!(
            socket(&world, theirs).binding(),
            HumanSocketBinding::Unbound
        );
        assert_eq!(
            socket(&world, theirs).missing(),
            Some(HumanSocketMissing::Skeleton)
        );
    }

    #[test]
    fn a_rebuild_without_a_rig_or_without_the_joint_leaves_the_item_without_a_joint() {
        let mut world = World::new();
        let root = world.spawn(Transform::default()).id();
        let old = install(&mut world, root, 1, &NAMES);
        let item = world
            .spawn((
                HumanSocket::right_hand(root, Transform::IDENTITY),
                Transform::from_xyz(1.0, 2.0, 3.0),
            ))
            .id();
        let named = world
            .spawn(HumanSocket::new(root, "hand_r", Transform::IDENTITY))
            .id();
        rebind_sockets(&mut world, root);
        assert_eq!(socket(&world, item).joint(), Some(old[3]));

        // A rig that lacks the hand: the role is reported as missing, the name as missing.
        install(&mut world, root, 2, &["root", "pelvis"]);
        rebind_sockets(&mut world, root);
        assert_eq!(socket(&world, item).joint(), None);
        assert_eq!(
            socket(&world, item).missing(),
            Some(HumanSocketMissing::Role(JointRole::RightHand))
        );
        assert_eq!(
            socket(&world, named).missing(),
            Some(HumanSocketMissing::Joint)
        );

        // A recipe without a rig has no skeleton at all. The item stays alive where it was.
        install(&mut world, root, 3, &NAMES);
        rebind_sockets(&mut world, root);
        assert!(socket(&world, item).joint().is_some());
        world.entity_mut(root).remove::<HumanSkeleton>();
        rebind_sockets(&mut world, root);
        assert_eq!(
            socket(&world, item).missing(),
            Some(HumanSocketMissing::Skeleton)
        );
        assert_eq!(
            world.get::<Transform>(item).unwrap().translation,
            Vec3::new(1.0, 2.0, 3.0)
        );
    }

    #[test]
    fn a_rebind_without_a_change_writes_nothing() {
        let mut world = World::new();
        let root = world.spawn_empty().id();
        install(&mut world, root, 1, &NAMES);
        let item = world
            .spawn(HumanSocket::right_hand(root, Transform::IDENTITY))
            .id();
        rebind_sockets(&mut world, root);
        world.clear_trackers();
        rebind_sockets(&mut world, root);
        let mut changed = world.query_filtered::<(), Changed<HumanSocket>>();
        assert_eq!(changed.iter(&world).count(), 0);
        assert!(socket(&world, item).joint().is_some());
    }
}

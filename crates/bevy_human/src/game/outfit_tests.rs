//! What the game layer keeps of an actor when its skeleton is replaced, which is what an outfit
//! change does to the joints. The tests build the app in code, with skeletons of 65 joints and clips
//! made in code, so they need no package. A swapped actor walks next to a twin that keeps its
//! skeleton, and an actor that loses its skeleton stands until it has one again.
use super::{
    HumanAction, HumanActionClips, HumanActionSet, HumanActions, HumanAnimationEvent,
    HumanAnimationEventKind as Kind, HumanCharacter, HumanClock, HumanGamePlugin, HumanMotion,
    HumanMotionPlayback, HumanMotionSet, LocomotionRole, prepare::HumanMotionClips,
};
use crate::{
    HumanGameDriven, HumanJointRoles, HumanPlugin, HumanRootMotion, HumanSkeleton, HumanSocket,
    HumanSocketMissing, JointRole,
};
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use human_core::{
    AssetId, ContentDigest,
    animation::{AdaptedClip, ClipVariant},
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS, UAL1_ROLES},
};
use std::{sync::Arc, time::Duration};

const ROLES: usize = LocomotionRole::ALL.len();
/// A step that a float holds exactly: eight of them are a second.
const STEP: f32 = 0.125;

fn index(name: &str) -> usize {
    UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap()
}

fn clip_of(name: &str, duration: f32, samples: [Vec<LocalTransform>; 2]) -> Arc<AdaptedClip> {
    Arc::new(AdaptedClip {
        id: AssetId::new(format!("test.core/animations/in_place/{name}")).unwrap(),
        source_name: name.into(),
        variant: ClipVariant::InPlace,
        source_digest: ContentDigest::of(name.as_bytes()),
        rig_signature: ContentDigest::of(b"rig"),
        adapter_version: 1,
        duration,
        times: vec![0.0, duration],
        samples: samples.to_vec(),
        rest_root: LocalTransform::default(),
        holds: Vec::new(),
    })
}

/// A looping clip in which the right hand turns by `turn` radians during `duration` seconds and
/// the left foot stands on the ground at the start.
fn locomotion(name: &str, duration: f32, turn: f32) -> Arc<AdaptedClip> {
    let (foot, hand) = (index("foot_l"), index("hand_r"));
    let at = |angle: f32| {
        let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
        local[1].translation = Vec3::new(0.0, 1.0, 0.0);
        local[foot].translation.y = 0.1;
        local[hand].rotation = Quat::from_rotation_z(angle);
        local
    };
    clip_of(name, duration, [at(0.0), at(turn)])
}

fn motion_clips() -> HumanMotionClips {
    let mut ready: [Option<Arc<AdaptedClip>>; ROLES] = std::array::from_fn(|_| None);
    ready[LocomotionRole::Idle.index()] = Some(locomotion("Idle", 2.0, 0.1));
    ready[LocomotionRole::Walk.index()] = Some(locomotion("Walk", 1.0, 0.5));
    let mut speeds = [None; ROLES];
    speeds[LocomotionRole::Walk.index()] = Some(1.0);
    HumanMotionClips::from_parts(1, HumanMotionSet::new(), ready, speeds, Vec::new())
}

/// `wave` loops for a second with its marker `beat` at a quarter of a second.
fn wave() -> (HumanActionSet, HumanActionClips) {
    let set = HumanActionSet::new().with(
        HumanAction::new(
            "wave",
            AssetId::new("test.core/animations/in_place/Wave").unwrap(),
        )
        .with_fades(0.0, 0.0)
        .looped()
        .with_marker("beat", 0.25),
    );
    let mut pose = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
    for joint in ["spine_01", "upperarm_l"] {
        pose[index(joint)].rotation = Quat::from_rotation_x(0.8);
    }
    let mask: Arc<[f32]> = UAL1_ROLES
        .upper_body_mask(&UAL1_JOINT_NAMES, &UAL1_JOINT_PARENTS)
        .unwrap()
        .into();
    let clips = HumanActionClips::from_parts(
        1,
        set.clone(),
        vec![Some(clip_of("Wave", 1.0, [pose.clone(), pose]))],
        Some(mask),
    );
    (set, clips)
}

#[derive(Resource, Default)]
struct Log {
    events: Vec<HumanAnimationEvent>,
}

fn record(mut log: ResMut<Log>, mut events: MessageReader<HumanAnimationEvent>) {
    log.events.extend(events.read().cloned());
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        STEP,
    )))
    .init_resource::<Log>()
    .add_systems(Last, record);
    app
}

/// Gives the root a skeleton of new joint entities, as a rebuild does, with the roles of UAL1.
/// The old joints stay alive. Returns the new joints.
fn install(app: &mut App, root: Entity, generation: u64) -> Vec<Entity> {
    let joints = (0..UAL1_JOINT_COUNT)
        .map(|_| app.world_mut().spawn(Transform::default()).id())
        .collect::<Vec<_>>();
    let skeleton = HumanSkeleton {
        root,
        generation,
        names: UAL1_JOINT_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect(),
        joints: joints.clone(),
        inverse_binds: Arc::new(Vec::new()),
        canonical_joints: UAL1_JOINT_COUNT,
        signature: ContentDigest::of(b"rig"),
    };
    let roles = HumanJointRoles::resolve(&UAL1_ROLES, &skeleton);
    app.world_mut().entity_mut(root).insert((skeleton, roles));
    joints
}

/// A game actor with a manual clock, ready clips and the `wave` action, which walks.
fn game_actor(app: &mut App) -> Entity {
    let (set, clips) = wave();
    let root = app
        .world_mut()
        .spawn((
            Transform::default(),
            HumanCharacter::player(),
            HumanClock::manual(),
            HumanMotionSet::new(),
            motion_clips(),
            set,
            clips,
            HumanMotion {
                velocity: Vec3::new(0.0, 0.0, 1.0),
                grounded: true,
                ..HumanMotion::default()
            },
        ))
        .id();
    install(app, root, 1);
    root
}

fn step(app: &mut App, roots: &[Entity]) {
    for root in roots {
        app.world_mut()
            .get_mut::<HumanClock>(*root)
            .unwrap()
            .advance(STEP);
    }
    app.update();
}

fn joints(app: &App, root: Entity) -> Vec<Transform> {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    skeleton.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| *app.world().get::<Transform>(*joint).unwrap())
        .collect()
}

/// The events of an actor, without the actor.
fn events(app: &App, actor: Entity) -> Vec<(u64, u64, Kind)> {
    app.world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.actor == actor)
        .map(|event| (event.instance.0, event.tick, event.kind.clone()))
        .collect()
}

/// The state of the simulation of an actor that a swap of the skeleton must not change.
fn state(app: &App, root: Entity) -> String {
    let world = app.world();
    let clock = world.get::<HumanClock>(root).unwrap();
    let playback = world.get::<HumanMotionPlayback>(root).unwrap();
    let actions = world.get::<HumanActions>(root).unwrap();
    format!(
        "{} {} {} {:?} {:?} {:?} {:?}",
        clock.tick(),
        clock.time(),
        clock.phase(),
        playback.current(),
        LocomotionRole::ALL.map(|role| (playback.time(role), playback.weight(role))),
        actions.current(),
        actions.last_instance(),
    )
}

#[test]
fn a_new_skeleton_of_the_same_joints_changes_neither_the_game_state_nor_the_pose() {
    let mut app = app();
    let swapped = game_actor(&mut app);
    let twin = game_actor(&mut app);
    let both = [swapped, twin];
    let sword = app
        .world_mut()
        .spawn(HumanSocket::right_hand(swapped, Transform::IDENTITY))
        .id();
    for _ in 0..3 {
        step(&mut app, &both);
    }
    let instance = both.map(|root| {
        app.world_mut()
            .get_mut::<HumanActions>(root)
            .unwrap()
            .play("wave")
    });
    for _ in 0..2 {
        step(&mut app, &both);
    }
    assert_eq!(joints(&app, swapped), joints(&app, twin));
    assert!(
        app.world()
            .get::<HumanSocket>(sword)
            .unwrap()
            .joint()
            .is_some()
    );

    // A rebuild: new joints in the build pose, the old ones despawned, the game state untouched.
    let old = app
        .world()
        .get::<HumanSkeleton>(swapped)
        .unwrap()
        .joints
        .clone();
    let new = install(&mut app, swapped, 2);
    crate::sockets::rebind_sockets(app.world_mut(), swapped);
    for joint in old {
        app.world_mut().despawn(joint);
    }
    // The sword names a joint of the new skeleton before any system runs.
    let hand = app
        .world()
        .get::<HumanJointRoles>(swapped)
        .unwrap()
        .get(JointRole::RightHand)
        .unwrap();
    assert_eq!(hand, new[index("hand_r")]);
    assert_eq!(
        app.world().get::<HumanSocket>(sword).unwrap().joint(),
        Some(hand)
    );
    assert_eq!(state(&app, swapped), state(&app, twin));
    for frame in 0..24 {
        step(&mut app, &both);
        // The new joints show the pose of the walk and the action as the joints of the twin do,
        // in the frame of the swap too, and the state is the same in each frame.
        assert_eq!(joints(&app, swapped), joints(&app, twin), "frame {frame}");
        assert_eq!(state(&app, swapped), state(&app, twin), "frame {frame}");
        assert_eq!(
            app.world().get::<HumanSocket>(sword).unwrap().joint(),
            Some(hand)
        );
    }
    let playback = app.world().get::<HumanMotionPlayback>(swapped).unwrap();
    assert!(!playback.fading());
    let actions = app.world().get::<HumanActions>(swapped).unwrap();
    assert_eq!(actions.current().unwrap().instance, instance[0]);
    // The markers of the loop came once for each crossing, and as often as on the twin.
    let swapped_events = events(&app, swapped);
    assert_eq!(swapped_events, events(&app, twin));
    let beats = swapped_events
        .iter()
        .filter(|(id, _, kind)| *id == instance[0].0 && matches!(kind, Kind::Marker { .. }))
        .count();
    // 26 steps of an eighth of a second: the marker at 0.25 s of the loop of a second is crossed
    // at 0.25 s, 1.25 s and 2.25 s, and not yet at 3.25 s.
    assert_eq!(beats, 3);
}

#[test]
fn an_actor_without_a_skeleton_stands_while_its_actions_go_on() {
    let mut app = app();
    let actor = game_actor(&mut app);
    let twin = game_actor(&mut app);
    let sword = app
        .world_mut()
        .spawn(HumanSocket::right_hand(
            actor,
            Transform::from_xyz(1.0, 2.0, 3.0),
        ))
        .id();
    for _ in 0..3 {
        step(&mut app, &[actor, twin]);
    }

    let instance = [actor, twin].map(|root| {
        app.world_mut()
            .get_mut::<HumanActions>(root)
            .unwrap()
            .play("wave")
    });
    step(&mut app, &[actor, twin]);
    let before = app.world().get::<HumanClock>(actor).unwrap().phase();
    assert!(before > 0.0);
    // The item is in the hand, at a place that the plugin wrote: not the default of a transform.
    let held = *app.world().get::<Transform>(sword).unwrap();
    assert!(held.translation.distance(Vec3::new(1.0, 2.0, 3.0)) < 1e-4);

    // A recipe without a rig: the skeleton, its roles and the root motion that the install
    // removes are gone, and the item has no joint.
    let old = app
        .world()
        .get::<HumanSkeleton>(actor)
        .unwrap()
        .joints
        .clone();
    app.world_mut()
        .entity_mut(actor)
        .remove::<(HumanSkeleton, HumanJointRoles, HumanRootMotion)>();
    crate::sockets::rebind_sockets(app.world_mut(), actor);
    for joint in old {
        app.world_mut().despawn(joint);
    }
    let socket = app.world().get::<HumanSocket>(sword).unwrap();
    assert_eq!(socket.joint(), None);
    assert_eq!(socket.missing(), Some(HumanSocketMissing::Skeleton));

    // The actor stands: nothing shows a pose and the phase of the walk stays. The clock and the
    // action go on, as the game owns them, and the markers keep arriving.
    for _ in 0..6 {
        step(&mut app, &[actor, twin]);
    }
    let world = app.world();
    assert!(world.get::<HumanGameDriven>(actor).is_some());
    assert_eq!(world.get::<HumanClock>(actor).unwrap().phase(), before);
    assert_eq!(
        world.get::<HumanClock>(actor).unwrap().tick(),
        world.get::<HumanClock>(twin).unwrap().tick()
    );
    assert_eq!(
        world.get::<HumanActions>(actor).unwrap().current(),
        world.get::<HumanActions>(twin).unwrap().current()
    );
    assert_eq!(
        *world.get::<Transform>(sword).unwrap(),
        held,
        "the item keeps its last transform"
    );
    let beats = |root| {
        events(&app, root)
            .iter()
            .filter(|(_, _, kind)| matches!(kind, Kind::Marker { .. }))
            .count()
    };
    assert_eq!(beats(actor), beats(twin));
    assert!(
        events(&app, actor)
            .iter()
            .all(|(id, _, kind)| *id != instance[0].0 || !matches!(kind, Kind::Cancelled { .. }))
    );

    // A skeleton again: the walk goes on from the phase where it stood, with the action that
    // never stopped, in the frame in which the skeleton is back.
    install(&mut app, actor, 2);
    crate::sockets::rebind_sockets(app.world_mut(), actor);
    assert!(
        app.world()
            .get::<HumanSocket>(sword)
            .unwrap()
            .joint()
            .is_some()
    );
    step(&mut app, &[actor, twin]);
    let world = app.world();
    let phase = world.get::<HumanClock>(actor).unwrap().phase();
    assert!(
        phase > before && phase < before + 0.2,
        "{phase} after {before}"
    );
    assert!(
        world
            .get::<HumanRootMotion>(actor)
            .is_some_and(|motion| motion.step.is_identity())
    );
    assert!(!world.get::<HumanMotionPlayback>(actor).unwrap().fading());
    assert_eq!(
        world
            .get::<HumanActions>(actor)
            .unwrap()
            .current()
            .unwrap()
            .instance,
        instance[0]
    );
    let shown = joints(&app, actor);
    let spine = shown[index("spine_01")].rotation;
    assert!(
        spine.angle_between(Quat::IDENTITY) > 0.1,
        "the action shows again"
    );
}

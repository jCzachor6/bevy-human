//! The ownership of the pose and the order of the corrections in an app: the plugins, skeletons
//! of 65 joints and clips made in code, so the tests need no package. A host takes the pose of an
//! actor over and gives it back, next to a twin that the host never touches; a correction of the
//! host in `HumanPlaybackSet::Corrections` applies once in each frame.
use super::{
    HumanAction, HumanActionClips, HumanActionSet, HumanActions, HumanAnimationEvent,
    HumanAnimationEventKind as Kind, HumanCharacter, HumanClock, HumanGamePlugin, HumanMotion,
    HumanMotionPlayback, HumanMotionSet, LocomotionRole, prepare::HumanMotionClips,
};
use crate::{
    HumanAnimation, HumanGameDriven, HumanHostPose, HumanPlaybackSet, HumanPlugin, HumanRootMotion,
    HumanSkeleton,
};
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use human_core::{
    AssetId, ContentDigest,
    animation::{AdaptedClip, ClipPlayback, ClipVariant},
    recipe::RootMotion,
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS, UAL1_ROLES},
};
use std::{sync::Arc, time::Duration};

const ROLES: usize = LocomotionRole::ALL.len();
/// A step that a float holds exactly: eight of them are a second.
const STEP: f32 = 0.125;
/// The turn that the correction of the tests adds to a joint in each frame.
const TURN: f32 = 0.2;

fn index(name: &str) -> usize {
    UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap()
}

fn clip_of(
    name: &str,
    duration: f32,
    times: Vec<f32>,
    samples: Vec<Vec<LocalTransform>>,
) -> Arc<AdaptedClip> {
    Arc::new(AdaptedClip {
        id: AssetId::new(format!("test.core/animations/in_place/{name}")).unwrap(),
        source_name: name.into(),
        variant: ClipVariant::InPlace,
        source_digest: ContentDigest::of(name.as_bytes()),
        rig_signature: ContentDigest::of(b"rig"),
        adapter_version: 1,
        duration,
        times,
        samples,
        rest_root: LocalTransform::default(),
        holds: Vec::new(),
    })
}

/// A looping clip in which the feet step, the left foot lowest at `lowest` of the cycle, and the
/// right hand turns with the time.
fn locomotion(name: &str, duration: f32, lowest: f32) -> Arc<AdaptedClip> {
    let (left, right, hand) = (index("foot_l"), index("foot_r"), index("hand_r"));
    let count = 24;
    let times: Vec<f32> = (0..=count)
        .map(|step| duration * step as f32 / count as f32)
        .collect();
    let samples = times
        .iter()
        .map(|time| {
            let angle = std::f32::consts::TAU * (time / duration - lowest);
            let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
            local[1].translation = Vec3::new(0.0, 1.0, 0.0);
            local[left].translation.y = 0.1 - 0.05 * angle.cos();
            local[right].translation.y = 0.1 + 0.05 * angle.cos();
            local[hand].rotation = Quat::from_rotation_z(0.3 * angle.sin());
            local
        })
        .collect();
    clip_of(name, duration, times, samples)
}

/// A clip that turns the spine and the left arm by 0.8 radians for `duration` seconds.
fn gesture(name: &str, duration: f32) -> Arc<AdaptedClip> {
    let mut pose = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
    for joint in ["spine_01", "upperarm_l"] {
        pose[index(joint)].rotation = Quat::from_rotation_x(0.8);
    }
    clip_of(
        name,
        duration,
        vec![0.0, duration],
        vec![pose.clone(), pose],
    )
}

/// A clip whose root joint goes forward by a metre in each second, for `extract`, and whose right
/// hand turns by 0.2 radians in each second.
fn forward(duration: f32) -> Arc<AdaptedClip> {
    let samples = [0.0, duration]
        .map(|time| {
            let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
            local[0].translation = Vec3::new(0.0, 0.0, time);
            local[index("hand_r")].rotation = Quat::from_rotation_y(0.2 * time);
            local
        })
        .to_vec();
    clip_of("Forward", duration, vec![0.0, duration], samples)
}

fn motion_clips() -> HumanMotionClips {
    let mut ready: [Option<Arc<AdaptedClip>>; ROLES] = std::array::from_fn(|_| None);
    ready[LocomotionRole::Idle.index()] = Some(locomotion("Idle", 2.0, 0.0));
    ready[LocomotionRole::Walk.index()] = Some(locomotion("Walk", 1.0, 0.3));
    ready[LocomotionRole::Run.index()] = Some(locomotion("Run", 0.5, 0.6));
    let mut speeds = [None; ROLES];
    speeds[LocomotionRole::Walk.index()] = Some(1.0);
    speeds[LocomotionRole::Run.index()] = Some(3.0);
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
    let mask: Arc<[f32]> = UAL1_ROLES
        .upper_body_mask(&UAL1_JOINT_NAMES, &UAL1_JOINT_PARENTS)
        .unwrap()
        .into();
    let clips =
        HumanActionClips::from_parts(1, set.clone(), vec![Some(gesture("Wave", 1.0))], Some(mask));
    (set, clips)
}

#[derive(Resource, Default)]
struct Log {
    events: Vec<HumanAnimationEvent>,
}

fn record(mut log: ResMut<Log>, mut events: MessageReader<HumanAnimationEvent>) {
    log.events.extend(events.read().cloned());
}

/// Marks a root whose right hand the correction of the host turns by [`TURN`] in each frame.
#[derive(Component)]
struct Corrected;

fn correct(roots: Query<&HumanSkeleton, With<Corrected>>, mut transforms: Query<&mut Transform>) {
    for skeleton in &roots {
        let mut hand = transforms
            .get_mut(skeleton.joints[index("hand_r")])
            .unwrap();
        hand.rotation *= Quat::from_rotation_x(TURN);
    }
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
    .add_systems(PostUpdate, correct.in_set(HumanPlaybackSet::Corrections))
    .add_systems(Last, record);
    app
}

fn skeleton(app: &mut App, root: Entity) -> Vec<Entity> {
    let joints = (0..UAL1_JOINT_COUNT)
        .map(|_| app.world_mut().spawn(Transform::default()).id())
        .collect::<Vec<_>>();
    app.world_mut().entity_mut(root).insert(HumanSkeleton {
        root,
        generation: 1,
        names: UAL1_JOINT_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect(),
        joints: joints.clone(),
        inverse_binds: Arc::new(Vec::new()),
        canonical_joints: UAL1_JOINT_COUNT,
        signature: ContentDigest::of(b"rig"),
    });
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
    skeleton(app, root);
    root
}

/// A plain actor that plays `clip` through `HumanAnimation`, with no game layer.
fn plain_actor(app: &mut App, clip: Arc<AdaptedClip>, playback: ClipPlayback) -> Entity {
    let root = app.world_mut().spawn(Transform::default()).id();
    let joints = skeleton(app, root);
    let animation = HumanAnimation::new(
        root,
        joints,
        clip,
        playback,
        vec![LocalTransform::default(); UAL1_JOINT_COUNT],
    );
    app.world_mut()
        .entity_mut(root)
        .insert((animation, HumanRootMotion::default()));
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

/// The pose of the host in a frame: every canonical joint differs from the clips and from the
/// frame before.
fn host_pose(frame: usize) -> Vec<Transform> {
    (0..UAL1_JOINT_COUNT)
        .map(|joint| {
            Transform::from_xyz(frame as f32 * 0.01, joint as f32 * 0.001, 0.5).with_rotation(
                Quat::from_rotation_y(0.05 * frame as f32 + 0.01 * joint as f32),
            )
        })
        .collect()
}

/// Writes the pose of the host to the joints, as a system of the host in `Update` would.
fn write_host(app: &mut App, root: Entity, pose: &[Transform]) {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap().clone();
    for (joint, transform) in skeleton.joints.iter().zip(pose) {
        *app.world_mut().get_mut::<Transform>(*joint).unwrap() = *transform;
    }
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

/// The angle between two rotations, precise for small angles too.
fn apart(a: Quat, b: Quat) -> f32 {
    2.0 * (a.conjugate() * b).xyz().length().min(1.0).asin()
}

fn near(a: &Transform, b: &Transform) -> bool {
    a.translation.distance(b.translation) < 1e-5 && apart(a.rotation, b.rotation) < 1e-5
}

/// The state of the simulation of an actor that the ownership must not change.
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
fn a_host_owns_every_canonical_joint_while_the_game_runs_on_and_fades_back() {
    let mut app = app();
    let hosted = game_actor(&mut app);
    let twin = game_actor(&mut app);
    let both = [hosted, twin];
    for _ in 0..3 {
        step(&mut app, &both);
    }
    let instance = [hosted, twin].map(|root| {
        app.world_mut()
            .get_mut::<HumanActions>(root)
            .unwrap()
            .play("wave")
    });
    step(&mut app, &both);
    assert!(app.world().get::<HumanGameDriven>(hosted).is_some());
    assert_eq!(joints(&app, hosted), joints(&app, twin));
    let before = events(&app, hosted).len();

    // The host takes the pose: in each frame the joints are what it wrote, bit for bit, while the
    // clock, the locomotion and the action run on as on the twin.
    app.world_mut().entity_mut(hosted).insert(HumanHostPose);
    let mut last = Vec::new();
    for frame in 0..10 {
        let pose = host_pose(frame);
        write_host(&mut app, hosted, &pose);
        let tick = app.world().get::<HumanClock>(hosted).unwrap().tick();
        step(&mut app, &both);
        assert_eq!(joints(&app, hosted), pose, "frame {frame}");
        assert_eq!(
            app.world().get::<HumanClock>(hosted).unwrap().tick(),
            tick + 1
        );
        assert_eq!(state(&app, hosted), state(&app, twin), "frame {frame}");
        let root_motion = app.world().get::<HumanRootMotion>(hosted).unwrap();
        assert!(root_motion.delta.is_identity() && root_motion.step.is_identity());
        last = pose;
    }
    // The contacts and the marker of the action arrived while the host owned the pose, with the
    // same instances and ticks as on the twin.
    let hosted_events = events(&app, hosted);
    let during = &hosted_events[before..];
    assert!(
        during
            .iter()
            .any(|(instance, _, kind)| *instance == 0 && matches!(kind, Kind::Contact(_)))
    );
    assert!(during.iter().any(|(id, _, kind)| *id == instance[0].0
        && *kind
            == Kind::Marker {
                action: "wave".into(),
                marker: "beat".into()
            }));
    assert_eq!(hosted_events, events(&app, twin));

    // The host gives the pose back: the frame shows its last pose, the next fades, and from the
    // end of the fade the pose is that of the twin. Nothing started again.
    app.world_mut().entity_mut(hosted).remove::<HumanHostPose>();
    step(&mut app, &both);
    assert!(
        joints(&app, hosted)
            .iter()
            .zip(&last)
            .all(|(a, b)| near(a, b))
    );
    assert!(
        app.world()
            .get::<HumanMotionPlayback>(hosted)
            .unwrap()
            .returning()
    );
    step(&mut app, &both);
    let (now, target) = (joints(&app, hosted), joints(&app, twin));
    let spine = index("spine_01");
    let (from_host, to_twin) = (
        apart(now[spine].rotation, last[spine].rotation),
        apart(now[spine].rotation, target[spine].rotation),
    );
    assert!(from_host > 1e-3 && to_twin > 1e-3, "{from_host} {to_twin}");
    step(&mut app, &both);
    assert!(
        !app.world()
            .get::<HumanMotionPlayback>(hosted)
            .unwrap()
            .fading()
    );
    assert_eq!(joints(&app, hosted), joints(&app, twin));
    assert_eq!(state(&app, hosted), state(&app, twin));
    let actions = app.world().get::<HumanActions>(hosted).unwrap();
    assert_eq!(actions.current().unwrap().instance, instance[0]);
    assert_eq!(events(&app, hosted), events(&app, twin));
}

#[test]
fn a_host_that_takes_the_pose_again_during_the_fade_keeps_it() {
    let mut app = app();
    let hosted = game_actor(&mut app);
    for _ in 0..3 {
        step(&mut app, &[hosted]);
    }
    app.world_mut().entity_mut(hosted).insert(HumanHostPose);
    write_host(&mut app, hosted, &host_pose(1));
    step(&mut app, &[hosted]);
    app.world_mut().entity_mut(hosted).remove::<HumanHostPose>();
    step(&mut app, &[hosted]);
    // Back again before the fade ends: the joints are those of the host, and no fade is left.
    app.world_mut().entity_mut(hosted).insert(HumanHostPose);
    write_host(&mut app, hosted, &host_pose(2));
    step(&mut app, &[hosted]);
    assert_eq!(joints(&app, hosted), host_pose(2));
    let playback = app.world().get::<HumanMotionPlayback>(hosted).unwrap();
    assert!(!playback.returning());
    // A clock that does not advance holds the fade at the pose of the host.
    app.world_mut().entity_mut(hosted).remove::<HumanHostPose>();
    for _ in 0..3 {
        app.update();
        assert!(
            joints(&app, hosted)
                .iter()
                .zip(&host_pose(2))
                .all(|(a, b)| near(a, b))
        );
    }
}

#[test]
fn a_plain_clip_stands_while_the_host_owns_the_pose_and_goes_on_without_a_jump() {
    let mut app = app();
    let playback = ClipPlayback::new(0.0, 1.0, true, false, RootMotion::Extract);
    let root = plain_actor(&mut app, forward(4.0), playback);
    for _ in 0..3 {
        app.update();
    }
    let motion = *app.world().get::<HumanRootMotion>(root).unwrap();
    assert!((motion.step.translation.z - STEP).abs() < 1e-5);
    let time = app
        .world()
        .get::<HumanAnimation>(root)
        .unwrap()
        .playback
        .time;

    app.world_mut().entity_mut(root).insert(HumanHostPose);
    for frame in 0..5 {
        let pose = host_pose(frame);
        write_host(&mut app, root, &pose);
        app.update();
        // The joints are those of the host, bit for bit; the root motion stands.
        assert_eq!(joints(&app, root), pose, "frame {frame}");
        let now = app.world().get::<HumanRootMotion>(root).unwrap();
        assert_eq!(now.step, Default::default());
        assert_eq!(now.delta, motion.delta);
        assert_eq!(
            app.world()
                .get::<HumanAnimation>(root)
                .unwrap()
                .playback
                .time,
            time
        );
    }

    // Back to the clip: it goes on from where it stood, so the first step is one frame of motion.
    app.world_mut().entity_mut(root).remove::<HumanHostPose>();
    app.update();
    let back = app.world().get::<HumanRootMotion>(root).unwrap();
    assert!(
        (back.step.translation - Vec3::new(0.0, 0.0, STEP)).length() < 1e-5,
        "{:?}",
        back.step
    );
    assert!((back.delta.translation.z - motion.delta.translation.z - STEP).abs() < 1e-5);
    let animation = app.world().get::<HumanAnimation>(root).unwrap();
    assert!((animation.playback.time - time - STEP).abs() < 1e-6);
    let hand = joints(&app, root)[index("hand_r")].rotation;
    assert!(apart(hand, Quat::from_rotation_y(0.2 * (time + STEP))) < 1e-5);
}

#[test]
fn a_correction_applies_once_in_each_frame_and_never_adds_up() {
    let mut app = app();
    // A paused clip and a game actor whose clock stands after three ticks.
    let playback = ClipPlayback::new(0.3, 1.0, true, true, RootMotion::InPlace);
    let paused = plain_actor(&mut app, forward(4.0), playback);
    let still = game_actor(&mut app);
    for _ in 0..3 {
        step(&mut app, &[still]);
    }
    app.update();
    let hand = index("hand_r");
    let base = [paused, still].map(|root| joints(&app, root)[hand].rotation);
    assert!(apart(base[0], Quat::from_rotation_y(0.06)) < 1e-5);
    for root in [paused, still] {
        app.world_mut().entity_mut(root).insert(Corrected);
    }
    for frame in 0..6 {
        app.update();
        for (root, base) in [paused, still].into_iter().zip(base) {
            let shown = joints(&app, root)[hand].rotation;
            let once = base * Quat::from_rotation_x(TURN);
            assert!(
                apart(shown, once) < 1e-5,
                "frame {frame}: {} rad from the base and the turn",
                apart(shown, once)
            );
        }
    }
    assert_eq!(app.world().get::<HumanClock>(still).unwrap().tick(), 3);
}

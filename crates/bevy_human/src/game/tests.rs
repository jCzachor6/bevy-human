//! The clock of an actor in an app: the plugins, a skeleton of 65 joints and clips made in code,
//! so the tests need no package.
use super::{
    HumanCharacter, HumanClock, HumanGamePlugin, HumanLocomotion, HumanMotion, HumanMotionPlayback,
    HumanMotionSet, HumanMotionSettings, HumanMotionState, LocomotionRole, playback::show_motion,
    prepare::HumanMotionClips,
};
use crate::{HumanGameDriven, HumanPlugin, HumanSkeleton};
use bevy::{asset::AssetPlugin, ecs::system::RunSystemOnce, prelude::*, time::TimeUpdateStrategy};
use human_core::{
    AssetId, ContentDigest,
    animation::{AdaptedClip, ClipVariant},
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES},
};
use std::{sync::Arc, time::Duration};

const FRAME: f32 = 1.0 / 60.0;
const ROLES: usize = LocomotionRole::ALL.len();

/// A looping clip in which the pelvis swings with the time and the feet step: the left foot is
/// lowest at `lowest` of the cycle.
fn clip(name: &str, duration: f32, lowest: f32) -> Arc<AdaptedClip> {
    let index = |name: &str| UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap();
    let (left, right, thigh) = (index("foot_l"), index("foot_r"), index("thigh_l"));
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
            local[thigh].rotation = Quat::from_rotation_x(0.5 * angle.sin());
            local[left].translation.y = 0.1 - 0.05 * angle.cos();
            local[right].translation.y = 0.1 + 0.05 * angle.cos();
            local
        })
        .collect();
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

fn motion_clips() -> HumanMotionClips {
    let mut ready: [Option<Arc<AdaptedClip>>; ROLES] = std::array::from_fn(|_| None);
    ready[LocomotionRole::Idle.index()] = Some(clip("Idle", 2.0, 0.0));
    ready[LocomotionRole::Walk.index()] = Some(clip("Walk", 1.1, 0.3));
    ready[LocomotionRole::Run.index()] = Some(clip("Run", 0.7, 0.6));
    ready[LocomotionRole::Jump.index()] = Some(clip("Jump", 0.4, 0.0));
    ready[LocomotionRole::Land.index()] = Some(clip("Land", 0.5, 0.0));
    let mut speeds = [None; ROLES];
    speeds[LocomotionRole::Walk.index()] = Some(1.0);
    speeds[LocomotionRole::Run.index()] = Some(3.0);
    HumanMotionClips::from_parts(1, HumanMotionSet::new(), ready, speeds, Vec::new())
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
        FRAME,
    )));
    app
}

/// An actor with a skeleton and ready clips. The game layer drives it from its first frame.
fn actor(app: &mut App, clock: HumanClock, response: f32) -> Entity {
    let joints = (0..UAL1_JOINT_COUNT)
        .map(|_| app.world_mut().spawn(Transform::default()).id())
        .collect::<Vec<_>>();
    let settings = HumanMotionSettings {
        response,
        ..HumanMotionSettings::PLAYER
    };
    let root = app
        .world_mut()
        .spawn((
            Transform::default(),
            HumanCharacter::player().with_motion(settings),
            clock,
            HumanMotionSet::new(),
            motion_clips(),
        ))
        .id();
    app.world_mut().entity_mut(root).insert(HumanSkeleton {
        root,
        generation: 1,
        names: UAL1_JOINT_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect(),
        joints,
        inverse_binds: Arc::new(Vec::new()),
        canonical_joints: UAL1_JOINT_COUNT,
        signature: ContentDigest::of(b"rig"),
    });
    root
}

fn intend(app: &mut App, root: Entity, velocity: Vec3, grounded: bool) {
    let mut motion = app.world_mut().get_mut::<HumanMotion>(root).unwrap();
    motion.velocity = velocity;
    motion.grounded = grounded;
}

fn advance(app: &mut App, root: Entity, seconds: f32) {
    app.world_mut()
        .get_mut::<HumanClock>(root)
        .unwrap()
        .advance(seconds);
}

fn clock(app: &App, root: Entity) -> HumanClock {
    app.world().get::<HumanClock>(root).unwrap().clone()
}

/// Everything of the simulation of an actor, and the pose of its joints.
fn simulation(app: &App, root: Entity) -> String {
    let world = app.world();
    let clock = world.get::<HumanClock>(root).unwrap();
    format!(
        "{} {} {} {:?} {:?} {:?}",
        clock.tick(),
        clock.time(),
        clock.phase(),
        world.get::<HumanMotionState>(root).unwrap(),
        world.get::<HumanLocomotion>(root).unwrap(),
        world.get::<HumanMotionPlayback>(root).unwrap(),
    )
}

fn joints(app: &App, root: Entity) -> Vec<Transform> {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    skeleton
        .joints
        .iter()
        .map(|joint| *app.world().get::<Transform>(*joint).unwrap())
        .collect()
}

#[test]
fn a_frame_without_a_tick_changes_nothing() {
    let mut app = app();
    let root = actor(
        &mut app,
        HumanClock::manual(),
        HumanMotionSettings::PLAYER.response,
    );
    intend(&mut app, root, Vec3::new(0.0, 0.0, 2.0), true);
    for _ in 0..30 {
        advance(&mut app, root, FRAME);
        app.update();
    }
    assert!(app.world().get::<HumanGameDriven>(root).is_some());
    assert_eq!(clock(&app, root).tick(), 30);
    let walking = app.world().get::<HumanLocomotion>(root).unwrap().playing;
    assert_eq!(walking, Some(LocomotionRole::Walk));
    let (state, pose) = (simulation(&app, root), joints(&app, root));
    // Whatever the intent says, frames without time change neither the simulation nor the pose.
    intend(&mut app, root, Vec3::new(4.0, 6.0, -3.0), false);
    for _ in 0..20 {
        app.update();
        assert!(!clock(&app, root).advanced());
        assert_eq!(simulation(&app, root), state);
        assert_eq!(joints(&app, root), pose);
    }
    // The next step of the host is one tick again, and it sees the new intent.
    advance(&mut app, root, FRAME);
    app.update();
    let clock = clock(&app, root);
    assert!(clock.advanced() && clock.tick() == 31);
    assert_ne!(simulation(&app, root), state);
    assert_eq!(
        app.world()
            .get::<HumanMotionState>(root)
            .unwrap()
            .vertical_speed,
        6.0
    );
}

/// Steps the actors with the marker in pairs of frames: the host gives the time of two frames to
/// its clock at once, in every second frame.
#[derive(Component)]
struct Paired;

fn step_in_pairs(
    time: Res<Time>,
    mut given: Local<(f32, u32)>,
    mut clocks: Query<&mut HumanClock, With<Paired>>,
) {
    given.0 += time.delta_secs();
    given.1 += 1;
    if given.1.is_multiple_of(2) {
        for mut clock in &mut clocks {
            clock.advance(given.0);
        }
        given.0 = 0.0;
    }
}

#[test]
fn a_clock_of_the_host_matches_the_frame_clock_for_the_same_time() {
    let mut app = app();
    app.add_systems(Update, step_in_pairs);
    // An instant response keeps the intent constant over a tick, whatever its length.
    let framed = actor(&mut app, HumanClock::default(), 0.0);
    let hosted = actor(&mut app, HumanClock::manual(), 0.0);
    app.world_mut().entity_mut(hosted).insert(Paired);
    for root in [framed, hosted] {
        // Between the walk at 1 m/s and the run at 3 m/s.
        intend(&mut app, root, Vec3::new(0.0, 0.0, 2.2), true);
    }
    for _ in 0..90 {
        app.update();
    }
    let (a, b) = (clock(&app, framed), clock(&app, hosted));
    assert!(a.tick() > 80 && b.tick() > 40 && b.tick() < a.tick());
    assert!(
        (a.time() - b.time()).abs() < 1e-6,
        "{} {}",
        a.time(),
        b.time()
    );
    let apart = (a.phase() - b.phase()).rem_euclid(1.0);
    assert!(apart.min(1.0 - apart) < 1e-4, "{} {}", a.phase(), b.phase());
    assert!(a.phase() > 0.0);
    let playback = |root| app.world().get::<HumanMotionPlayback>(root).unwrap();
    for role in LocomotionRole::ALL {
        assert!((playback(framed).weight(role) - playback(hosted).weight(role)).abs() < 1e-5);
        assert!((playback(framed).time(role) - playback(hosted).time(role)).abs() < 1e-4);
    }
    assert!(playback(framed).weight(LocomotionRole::Run) > 0.5);
    let locomotion = |root| app.world().get::<HumanLocomotion>(root).unwrap().clone();
    assert_eq!(locomotion(framed).playing, locomotion(hosted).playing);
    assert!((locomotion(framed).elapsed - locomotion(hosted).elapsed).abs() < 1e-5);
    for (a, b) in joints(&app, framed).iter().zip(joints(&app, hosted)) {
        assert!(a.rotation.angle_between(b.rotation) < 2e-3);
        assert!((a.translation - b.translation).length() < 1e-4);
    }
}

#[test]
fn showing_the_pose_twice_changes_no_clock() {
    let mut app = app();
    let root = actor(
        &mut app,
        HumanClock::default(),
        HumanMotionSettings::PLAYER.response,
    );
    intend(&mut app, root, Vec3::new(0.0, 0.0, 1.5), true);
    for _ in 0..20 {
        app.update();
    }
    let (state, pose) = (simulation(&app, root), joints(&app, root));
    for _ in 0..2 {
        app.world_mut().run_system_once(show_motion).unwrap();
        assert_eq!(simulation(&app, root), state);
        assert_eq!(joints(&app, root), pose);
    }
    // The next frame still makes one tick of one frame.
    let before = clock(&app, root);
    app.update();
    let after = clock(&app, root);
    assert_eq!(after.tick(), before.tick() + 1);
    assert!((after.time() - before.time() - f64::from(FRAME)).abs() < 1e-6);
}

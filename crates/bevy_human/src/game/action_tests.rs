//! The actions of an actor in an app: the plugins, a skeleton of 65 joints and clips made in
//! code, so the tests need no package. The clocks are manual and the steps are fractions of a
//! second that a float holds exactly, so the ticks of the markers are exact.
use super::{
    HumanAction, HumanActionCancel, HumanActionClips, HumanActionMask, HumanActionSet,
    HumanActions, HumanAnimationEvent, HumanAnimationEventKind as Kind, HumanCharacter, HumanClock,
    HumanFoot, HumanGamePlugin, HumanMotion, HumanMotionPlayback, HumanMotionSet,
    HumanPlayInstance, LocomotionRole, action_prepare::HumanActionProblemKind,
    prepare::HumanMotionClips,
};
use crate::{HumanGameDriven, HumanPlugin, HumanSkeleton};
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

/// A looping clip in which the feet step: the left foot is lowest at `lowest` of the cycle.
fn locomotion(name: &str, duration: f32, lowest: f32) -> Arc<AdaptedClip> {
    let (left, right) = (index("foot_l"), index("foot_r"));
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
            local
        })
        .collect();
    clip_of(name, duration, times, samples)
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

/// A clip that turns the spine, the left arm and the head by 0.8 radians, and the left thigh and
/// the right foot by 0.5, for `duration` seconds.
fn gesture(name: &str, duration: f32) -> Arc<AdaptedClip> {
    let mut pose = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
    for joint in ["spine_01", "upperarm_l", "Head"] {
        pose[index(joint)].rotation = Quat::from_rotation_x(0.8);
    }
    for joint in ["thigh_l", "foot_r"] {
        pose[index(joint)].rotation = Quat::from_rotation_z(0.5);
    }
    clip_of(
        name,
        duration,
        vec![0.0, duration],
        vec![pose.clone(), pose],
    )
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

/// What the app heard of the animation of its actors.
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

fn skeleton(app: &mut App, root: Entity, generation: u64) {
    let joints = (0..UAL1_JOINT_COUNT)
        .map(|_| app.world_mut().spawn(Transform::default()).id())
        .collect::<Vec<_>>();
    app.world_mut().entity_mut(root).insert(HumanSkeleton {
        root,
        generation,
        names: UAL1_JOINT_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect(),
        joints,
        inverse_binds: Arc::new(Vec::new()),
        canonical_joints: UAL1_JOINT_COUNT,
        signature: ContentDigest::of(b"rig"),
    });
}

fn upper_mask() -> Arc<[f32]> {
    UAL1_ROLES
        .upper_body_mask(&UAL1_JOINT_NAMES, &UAL1_JOINT_PARENTS)
        .unwrap()
        .into()
}

/// The actions of the tests, and the clip of each in the order of the set: `slash` plays once for
/// a second with its marker `hit` at half a second, `wave` loops for a second with its marker
/// `beat` at a quarter of a second, `bow` plays once for 0.5 s and has no clip, and `slow` has a
/// marker beyond the end of its clip.
fn actions(fade_in: f32, fade_out: f32) -> (HumanActionSet, Vec<Option<Arc<AdaptedClip>>>) {
    let set = HumanActionSet::new()
        .with(
            HumanAction::new(
                "slash",
                AssetId::new("test.core/animations/in_place/Slash").unwrap(),
            )
            .with_fades(fade_in, fade_out)
            .with_marker("hit", 0.5),
        )
        .with(
            HumanAction::new(
                "wave",
                AssetId::new("test.core/animations/in_place/Wave").unwrap(),
            )
            .with_fades(fade_in, fade_out)
            .looped()
            .with_marker("beat", 0.25),
        )
        .with(HumanAction::new(
            "bow",
            AssetId::new("test.core/animations/in_place/Bow").unwrap(),
        ))
        .with(
            HumanAction::new(
                "slow",
                AssetId::new("test.core/animations/in_place/Slow").unwrap(),
            )
            .with_marker("never", 3.0)
            .with_marker("end", 1.0),
        );
    let clips = vec![
        Some(gesture("Slash", 1.0)),
        Some(gesture("Wave", 1.0)),
        None,
        Some(gesture("Slow", 1.0)),
    ];
    (set, clips)
}

/// An actor with a manual clock, a skeleton and ready clips. With `with_actions` it has the
/// actions of [`actions`] too, and the game layer drives it from its first frame.
fn actor(app: &mut App, with_actions: Option<(f32, f32)>) -> Entity {
    let root = app
        .world_mut()
        .spawn((
            Transform::default(),
            HumanCharacter::player(),
            HumanClock::manual(),
            HumanMotionSet::new(),
            motion_clips(),
        ))
        .id();
    skeleton(app, root, 1);
    if let Some((fade_in, fade_out)) = with_actions {
        let (set, clips) = actions(fade_in, fade_out);
        let prepared = HumanActionClips::from_parts(1, set.clone(), clips, Some(upper_mask()));
        app.world_mut().entity_mut(root).insert((set, prepared));
    }
    root
}

fn walk(app: &mut App, root: Entity, speed: f32) {
    let mut motion = app.world_mut().get_mut::<HumanMotion>(root).unwrap();
    motion.velocity = Vec3::new(0.0, 0.0, speed);
    motion.grounded = true;
}

fn step(app: &mut App, roots: &[Entity], seconds: f32) {
    for root in roots {
        app.world_mut()
            .get_mut::<HumanClock>(*root)
            .unwrap()
            .advance(seconds);
    }
    app.update();
}

fn play(app: &mut App, root: Entity, action: &str) -> HumanPlayInstance {
    app.world_mut()
        .get_mut::<HumanActions>(root)
        .unwrap()
        .play(action)
}

fn actions_of(app: &mut App, root: Entity) -> Mut<'_, HumanActions> {
    app.world_mut().get_mut::<HumanActions>(root).unwrap()
}

fn tick(app: &App, root: Entity) -> u64 {
    app.world().get::<HumanClock>(root).unwrap().tick()
}

fn events(app: &App, instance: HumanPlayInstance) -> Vec<HumanAnimationEvent> {
    app.world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.instance == instance)
        .cloned()
        .collect()
}

fn kinds(app: &App, instance: HumanPlayInstance) -> Vec<Kind> {
    events(app, instance)
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

fn joints(app: &App, root: Entity) -> Vec<Transform> {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    skeleton.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| *app.world().get::<Transform>(*joint).unwrap())
        .collect()
}

fn marker(action: &str, name: &str) -> Kind {
    Kind::Marker {
        action: action.into(),
        marker: name.into(),
    }
}

fn completed(action: &str) -> Kind {
    Kind::Completed {
        action: action.into(),
    }
}

fn cancelled(action: &str, reason: HumanActionCancel) -> Kind {
    Kind::Cancelled {
        action: action.into(),
        reason,
    }
}

#[test]
fn an_upper_body_action_leaves_the_lower_body_on_the_locomotion() {
    let mut app = app();
    let acting = actor(&mut app, Some((0.0, 0.0)));
    let twin = actor(&mut app, None);
    for root in [acting, twin] {
        walk(&mut app, root, 1.0);
    }
    for _ in 0..4 {
        step(&mut app, &[acting, twin], STEP);
    }
    // Before the action both show the locomotion, bit for bit.
    assert_eq!(joints(&app, acting), joints(&app, twin));
    let slash = play(&mut app, acting, "slash");
    for _ in 0..3 {
        step(&mut app, &[acting, twin], STEP);
    }
    assert!(app.world().get::<HumanGameDriven>(acting).is_some());
    assert!(actions_of(&mut app, acting).is_playing(slash));
    let (with, without) = (joints(&app, acting), joints(&app, twin));
    let mask = upper_mask();
    for joint in 0..UAL1_JOINT_COUNT {
        if mask[joint] == 0.0 {
            assert_eq!(with[joint], without[joint], "{}", UAL1_JOINT_NAMES[joint]);
        }
    }
    for name in ["spine_01", "upperarm_l", "Head"] {
        let (a, b) = (with[index(name)].rotation, without[index(name)].rotation);
        assert!(a.angle_between(b) > 0.79, "{name}");
        assert!((a.angle_between(Quat::from_rotation_x(0.8))) < 1e-5);
    }
    // The clip moves the left thigh and the right foot too, and the mask keeps them out.
    assert_eq!(with[index("thigh_l")], without[index("thigh_l")]);
    assert_eq!(with[index("foot_r")], without[index("foot_r")]);
    // A whole-body action moves them as well.
    let mut whole = actions(0.0, 0.0);
    whole.0.get_mut("slash").unwrap().mask = HumanActionMask::WholeBody;
    let prepared = HumanActionClips::from_parts(1, whole.0.clone(), whole.1, Some(upper_mask()));
    app.world_mut()
        .entity_mut(acting)
        .insert((whole.0, prepared));
    actions_of(&mut app, acting).interrupt();
    let again = play(&mut app, acting, "slash");
    step(&mut app, &[acting, twin], STEP);
    assert!(actions_of(&mut app, acting).is_playing(again));
    let (with, without) = (joints(&app, acting), joints(&app, twin));
    assert_ne!(with[index("thigh_l")], without[index("thigh_l")]);
    assert_ne!(with[index("foot_r")], without[index("foot_r")]);
    // The root stays over the actor.
    assert_eq!(with[0].translation, without[0].translation);
}

#[test]
fn an_interrupt_before_the_hit_cancels_the_play_and_delivers_no_later_hit() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let slash = play(&mut app, root, "slash");
    // 0.375 s: before the hit at 0.5 s.
    for _ in 0..3 {
        step(&mut app, &[root], STEP);
    }
    assert!(events(&app, slash).is_empty());
    assert!(actions_of(&mut app, root).is_playing(slash));
    actions_of(&mut app, root).interrupt();
    // The interrupt is a request: it is done at the start of the next tick.
    assert_eq!(actions_of(&mut app, root).pending(), 1);
    step(&mut app, &[root], STEP);
    assert_eq!(tick(&app, root), 4);
    let heard = events(&app, slash);
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].actor, root);
    assert_eq!(heard[0].tick, 4);
    assert_eq!(
        heard[0].kind,
        cancelled("slash", HumanActionCancel::Interrupted)
    );
    // The time of the hit, and the end of the clip, pass.
    for _ in 0..20 {
        step(&mut app, &[root], STEP);
    }
    assert_eq!(kinds(&app, slash).len(), 1, "{:?}", kinds(&app, slash));
    assert!(actions_of(&mut app, root).current().is_none());
    // A play queued after the interrupt in the same frame starts: the interrupt does not hit it.
    let other = play(&mut app, root, "slash");
    actions_of(&mut app, root).interrupt();
    let last = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, other),
        [cancelled("slash", HumanActionCancel::Interrupted)]
    );
    assert!(actions_of(&mut app, root).is_playing(last));
}

#[test]
fn a_cancel_ends_only_the_play_that_it_names() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let first = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    let stale = HumanPlayInstance(first.0 + 5);
    actions_of(&mut app, root).cancel(stale);
    step(&mut app, &[root], STEP);
    assert!(actions_of(&mut app, root).is_playing(first));
    actions_of(&mut app, root).cancel(first);
    step(&mut app, &[root], STEP);
    assert!(actions_of(&mut app, root).current().is_none());
    assert_eq!(
        kinds(&app, first),
        [cancelled("slash", HumanActionCancel::Interrupted)]
    );
    // A cancel of a play that is over does nothing, and sends nothing.
    actions_of(&mut app, root).cancel(first);
    step(&mut app, &[root], STEP);
    assert_eq!(kinds(&app, first).len(), 1);
}

#[test]
fn an_action_that_plays_to_its_end_delivers_its_hit_once_and_then_completes_once() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    walk(&mut app, root, 1.0);
    let slash = play(&mut app, root, "slash");
    for _ in 0..30 {
        step(&mut app, &[root], STEP);
    }
    let heard = events(&app, slash);
    assert_eq!(
        heard
            .iter()
            .map(|event| event.kind.clone())
            .collect::<Vec<_>>(),
        [marker("slash", "hit"), completed("slash")]
    );
    // The step k covers [(k - 1) / 8, k / 8) s. The hit at 0.5 s is in the step 5, and the clip of
    // 1 s ends in the step 8.
    assert_eq!(heard[0].tick, 5);
    assert_eq!(heard[1].tick, 8);
    assert!(heard.iter().all(|event| event.actor == root));
    assert!(actions_of(&mut app, root).current().is_none());
    // The layer is out at the end, so the locomotion shows alone again.
    assert!(
        joints(&app, root)[index("Head")]
            .rotation
            .angle_between(Quat::IDENTITY)
            < 1e-6
    );
}

#[test]
fn the_instances_of_an_actor_are_unique_and_those_of_each_actor_start_at_one() {
    let mut app = app();
    let (a, b) = (
        actor(&mut app, Some((0.1, 0.2))),
        actor(&mut app, Some((0.1, 0.2))),
    );
    let first = play(&mut app, a, "slash");
    let second = play(&mut app, a, "wave");
    let third = play(&mut app, a, "slash");
    assert_eq!([first.0, second.0, third.0], [1, 2, 3]);
    assert_eq!(actions_of(&mut app, a).last_instance(), Some(third));
    assert_eq!(play(&mut app, b, "slash"), HumanPlayInstance(1));
    assert!(!first.is_locomotion() && HumanPlayInstance::LOCOMOTION.is_locomotion());
    step(&mut app, &[a, b], STEP);
    // The first two never started: each got its cancellation, in the order of the requests; the
    // third plays.
    assert_eq!(
        kinds(&app, first),
        [cancelled("slash", HumanActionCancel::Replaced)]
    );
    assert_eq!(
        kinds(&app, second),
        [cancelled("wave", HumanActionCancel::Replaced)]
    );
    assert!(actions_of(&mut app, a).is_playing(third));
    // The events of the two actors with the same number are told apart by the actor.
    let ones = app
        .world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.instance == HumanPlayInstance(1))
        .map(|event| event.actor)
        .collect::<Vec<_>>();
    assert_eq!(ones, [a]);
    assert!(actions_of(&mut app, b).is_playing(HumanPlayInstance(1)));
}

#[test]
fn another_action_replaces_the_one_that_plays_and_the_old_one_delivers_nothing_more() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let slash = play(&mut app, root, "slash");
    for _ in 0..2 {
        step(&mut app, &[root], STEP);
    }
    let wave = play(&mut app, root, "wave");
    for _ in 0..40 {
        step(&mut app, &[root], STEP);
    }
    // The hit of the slash at 0.5 s never came: it was replaced at 0.25 s.
    assert_eq!(
        kinds(&app, slash),
        [cancelled("slash", HumanActionCancel::Replaced)]
    );
    // The wave loops: its beat comes once for each second, and it never completes.
    let beats = kinds(&app, wave);
    assert!(beats.iter().all(|kind| *kind == marker("wave", "beat")));
    assert_eq!(beats.len(), 5, "{beats:?}");
    assert!(actions_of(&mut app, root).is_playing(wave));
    actions_of(&mut app, root).interrupt();
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, wave).last(),
        Some(&cancelled("wave", HumanActionCancel::Interrupted))
    );
}

#[test]
fn a_play_that_cannot_start_is_refused_and_the_action_that_plays_goes_on() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let slash = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    let unknown = play(&mut app, root, "dance");
    let not_ready = play(&mut app, root, "bow");
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, unknown),
        [cancelled("dance", HumanActionCancel::Unknown)]
    );
    assert_eq!(
        kinds(&app, not_ready),
        [cancelled("bow", HumanActionCancel::NotReady)]
    );
    // Both refusals left the slash alone: it plays to its hit and its end.
    assert!(actions_of(&mut app, root).is_playing(slash));
    for _ in 0..10 {
        step(&mut app, &[root], STEP);
    }
    assert_eq!(
        kinds(&app, slash),
        [marker("slash", "hit"), completed("slash")]
    );
    // An action that is in the set but not prepared yet is not ready, and one that is in neither
    // is unknown.
    let prepared = HumanActionClips::from_parts(0, HumanActionSet::new(), Vec::new(), None);
    let mut set = actions(0.1, 0.2).0;
    set.set(HumanAction::new(
        "fresh",
        AssetId::new("test.core/animations/in_place/Fresh").unwrap(),
    ));
    app.world_mut().entity_mut(root).insert((set, prepared));
    let fresh = play(&mut app, root, "fresh");
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, fresh),
        [cancelled("fresh", HumanActionCancel::NotReady)]
    );
}

#[test]
fn the_markers_of_a_clip_are_checked_and_a_marker_at_the_end_comes_with_the_completion() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let prepared = app.world().get::<HumanActionClips>(root).unwrap();
    // The marker at 3 s is beyond the clip of 1 s and is listed; the marker at 1 s is its end.
    let problems = prepared.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(&*problems[0].action, "slow");
    assert_eq!(
        problems[0].kind,
        HumanActionProblemKind::Marker("never".into())
    );
    assert!(prepared.is_ready("slow") && prepared.is_ready("slash"));
    assert!(!prepared.is_ready("bow") && !prepared.is_ready("dance"));
    assert!(prepared.clip("slow").is_some() && prepared.clip("bow").is_none());
    let slow = play(&mut app, root, "slow");
    for _ in 0..10 {
        step(&mut app, &[root], STEP);
    }
    let heard = events(&app, slow);
    assert_eq!(
        heard
            .iter()
            .map(|event| event.kind.clone())
            .collect::<Vec<_>>(),
        [marker("slow", "end"), completed("slow")]
    );
    // Both come in the last step, in that order.
    assert_eq!((heard[0].tick, heard[1].tick), (8, 8));
}

#[test]
fn the_tick_of_an_event_is_the_final_tick_of_a_step_that_merges_host_steps() {
    let mut app = app();
    let root = actor(&mut app, Some((0.0, 0.0)));
    let slash = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    assert_eq!(tick(&app, root), 1);
    // Three host steps in one frame: the tick jumps from 1 to 4, and the step covers 0.375 s.
    for _ in 0..3 {
        app.world_mut()
            .get_mut::<HumanClock>(root)
            .unwrap()
            .advance(STEP);
    }
    app.update();
    assert_eq!(tick(&app, root), 4);
    // 0.5 s is next; one large step of 0.25 s, merged from two, crosses it.
    for _ in 0..2 {
        app.world_mut()
            .get_mut::<HumanClock>(root)
            .unwrap()
            .advance(STEP);
    }
    app.update();
    assert_eq!(tick(&app, root), 6);
    let heard = events(&app, slash);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].kind, marker("slash", "hit"));
    assert_eq!(heard[0].tick, 6);
    // A step that merges the end of the clip and its marker gives both the final tick.
    for _ in 0..4 {
        app.world_mut()
            .get_mut::<HumanClock>(root)
            .unwrap()
            .advance(STEP);
    }
    app.update();
    let heard = events(&app, slash);
    assert_eq!(heard.len(), 2);
    assert_eq!(
        (heard[1].kind.clone(), heard[1].tick),
        (completed("slash"), 10)
    );
}

#[test]
fn a_frame_without_a_tick_queues_the_requests_and_sends_nothing() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    step(&mut app, &[root], STEP);
    let slash = play(&mut app, root, "slash");
    for _ in 0..5 {
        app.update();
        assert_eq!(actions_of(&mut app, root).pending(), 1);
        assert!(actions_of(&mut app, root).current().is_none());
        assert!(app.world().resource::<Log>().events.is_empty());
    }
    step(&mut app, &[root], STEP);
    assert!(actions_of(&mut app, root).is_playing(slash));
    assert_eq!(actions_of(&mut app, root).pending(), 0);
    // The same for an interrupt, and the pose of the last tick stays while the clock stands.
    let shown = joints(&app, root);
    actions_of(&mut app, root).interrupt();
    for _ in 0..3 {
        app.update();
        assert!(actions_of(&mut app, root).is_playing(slash));
        assert_eq!(joints(&app, root), shown);
    }
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, slash),
        [cancelled("slash", HumanActionCancel::Interrupted)]
    );
}

#[test]
fn a_rebuild_keeps_the_running_action_its_time_and_its_instance() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let slash = play(&mut app, root, "slash");
    for _ in 0..3 {
        step(&mut app, &[root], STEP);
    }
    let before = actions_of(&mut app, root).current().unwrap();
    assert_eq!(before.instance, slash);
    assert_eq!(before.time, 0.375);
    // A rebuild: a new skeleton with new joint entities. Until the clips for it are ready the old
    // clips go on, and the action goes on with them.
    skeleton(&mut app, root, 2);
    step(&mut app, &[root], STEP);
    let during = actions_of(&mut app, root).current().unwrap();
    assert_eq!((during.instance, during.time), (slash, 0.5));
    assert_eq!(
        app.world().get::<HumanSkeleton>(root).unwrap().generation,
        2
    );
    assert!(events(&app, slash).is_empty());
    // The clips of the new generation are ready: the action rebinds by its name.
    let (set, clips) = actions(0.1, 0.2);
    let prepared = HumanActionClips::from_parts(2, set, clips, Some(upper_mask()));
    app.world_mut().entity_mut(root).insert(prepared);
    step(&mut app, &[root], STEP);
    let head = joints(&app, root)[index("Head")].rotation;
    assert!(head.angle_between(Quat::from_rotation_x(0.8)) < 1e-5);
    for _ in 0..10 {
        step(&mut app, &[root], STEP);
    }
    assert_eq!(
        kinds(&app, slash),
        [marker("slash", "hit"), completed("slash")]
    );
}

#[test]
fn an_action_that_leaves_the_set_ends_as_removed() {
    let mut app = app();
    let root = actor(&mut app, Some((0.1, 0.2)));
    let slash = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    // The set is prepared again without the action.
    let set = HumanActionSet::new();
    let prepared = HumanActionClips::from_parts(1, set.clone(), Vec::new(), None);
    app.world_mut().entity_mut(root).insert((set, prepared));
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, slash),
        [cancelled("slash", HumanActionCancel::Removed)]
    );
    // The actor that loses its set loses its clips, and a play ends as removed too.
    let (set, clips) = actions(0.1, 0.2);
    let prepared = HumanActionClips::from_parts(1, set.clone(), clips, Some(upper_mask()));
    app.world_mut().entity_mut(root).insert((set, prepared));
    let again = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    app.world_mut().entity_mut(root).remove::<HumanActionSet>();
    step(&mut app, &[root], STEP);
    assert!(app.world().get::<HumanActionClips>(root).is_none());
    assert_eq!(
        kinds(&app, again),
        [cancelled("slash", HumanActionCancel::Removed)]
    );
    // The state is still there, and a new play of it is refused.
    let refused = play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    assert_eq!(
        kinds(&app, refused),
        [cancelled("slash", HumanActionCancel::Unknown)]
    );
}

#[test]
fn the_layer_comes_in_over_its_fade_and_goes_out_over_the_fade_of_an_interrupt() {
    let mut app = app();
    let root = actor(&mut app, Some((0.5, 0.5)));
    let head = |app: &App| {
        joints(app, root)[index("Head")]
            .rotation
            .angle_between(Quat::IDENTITY)
    };
    assert!(head(&app) < 1e-6);
    play(&mut app, root, "slash");
    step(&mut app, &[root], STEP);
    // A quarter of the fade in: the smooth step of 0.25 is 0.15625, of a turn of 0.8.
    assert!((head(&app) - 0.8 * 0.15625).abs() < 1e-4, "{}", head(&app));
    step(&mut app, &[root], STEP);
    assert!((head(&app) - 0.8 * 0.5).abs() < 1e-4, "{}", head(&app));
    step(&mut app, &[root], STEP);
    step(&mut app, &[root], STEP);
    assert!((head(&app) - 0.8).abs() < 1e-4, "{}", head(&app));
    // The interrupt fades the layer out over 0.5 s, from its weight, without a marker.
    actions_of(&mut app, root).interrupt();
    let sent = app.world().resource::<Log>().events.len();
    step(&mut app, &[root], STEP);
    let first = head(&app);
    assert!(first < 0.8 && first > 0.0, "{first}");
    step(&mut app, &[root], STEP);
    assert!(head(&app) < first);
    for _ in 0..4 {
        step(&mut app, &[root], STEP);
    }
    assert!(head(&app) < 1e-6);
    // Only the cancellation came.
    assert_eq!(app.world().resource::<Log>().events.len(), sent + 1);
    // The end of a clip that plays once fades out before its end: the layer is out at the
    // completion.
    play(&mut app, root, "slash");
    for _ in 0..8 {
        step(&mut app, &[root], STEP);
    }
    assert!(actions_of(&mut app, root).current().is_none());
    assert!(head(&app) < 1e-6, "{}", head(&app));
}

/// The feet of the contacts that an actor sent, in order.
fn contacts(app: &App, root: Entity) -> Vec<HumanFoot> {
    app.world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.actor == root)
        .filter_map(|event| match event.kind {
            Kind::Contact(foot) => {
                assert_eq!(event.instance, HumanPlayInstance::LOCOMOTION);
                Some(foot)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_feet_come_down_once_for_each_crossing_of_the_phase_and_never_while_standing() {
    let mut app = app();
    let root = actor(&mut app, None);
    // Standing: no phase, no contact.
    for _ in 0..20 {
        step(&mut app, &[root], 1.0 / 64.0);
    }
    assert!(contacts(&app, root).is_empty());
    walk(&mut app, root, 1.0);
    let mut phase = app.world().get::<HumanClock>(root).unwrap().phase();
    let mut cycles = 0.0f64;
    let mut ticks = Vec::new();
    for _ in 0..300 {
        step(&mut app, &[root], 1.0 / 64.0);
        let now = app.world().get::<HumanClock>(root).unwrap().phase();
        cycles += f64::from((now - phase).rem_euclid(1.0));
        phase = now;
        ticks.push(contacts(&app, root).len());
    }
    let feet = contacts(&app, root);
    // The blend from the idle takes 0.15 s, in which the contacts do not count yet.
    assert!(
        feet.len() as f64 >= 2.0 * cycles - 3.0,
        "{} {cycles}",
        feet.len()
    );
    assert!(
        feet.len() as f64 <= 2.0 * cycles + 1.0,
        "{} {cycles}",
        feet.len()
    );
    assert!(feet.len() > 6);
    for pair in feet.windows(2) {
        assert_ne!(pair[0], pair[1], "the feet alternate: {feet:?}");
    }
    // One crossing at most for each tick at this pace, and each was sent with its tick.
    assert!(ticks.windows(2).all(|pair| pair[1] - pair[0] <= 1));
    let log = &app.world().resource::<Log>().events;
    assert!(log.windows(2).all(|pair| pair[0].tick <= pair[1].tick));
    // The actor stops: the phase stands and nothing comes down.
    walk(&mut app, root, 0.0);
    for _ in 0..40 {
        step(&mut app, &[root], 1.0 / 64.0);
    }
    let stopped = contacts(&app, root).len();
    for _ in 0..40 {
        step(&mut app, &[root], 1.0 / 64.0);
    }
    assert_eq!(contacts(&app, root).len(), stopped);
}

#[test]
fn a_large_tick_sends_each_contact_it_crossed_once_with_the_final_tick() {
    let mut app = app();
    let root = actor(&mut app, None);
    walk(&mut app, root, 1.0);
    for _ in 0..40 {
        step(&mut app, &[root], 1.0 / 64.0);
    }
    let before = contacts(&app, root).len();
    // Two seconds at a walking pace are two cycles of the walk: about four contacts, in one tick
    // of two steps.
    for _ in 0..2 {
        app.world_mut()
            .get_mut::<HumanClock>(root)
            .unwrap()
            .advance(1.0);
    }
    app.update();
    let final_tick = tick(&app, root);
    let after = contacts(&app, root);
    assert!(
        (3..=4).contains(&(after.len() - before)),
        "{}",
        after.len() - before
    );
    let new = app
        .world()
        .resource::<Log>()
        .events
        .iter()
        .skip(before)
        .filter(|event| matches!(event.kind, Kind::Contact(_)))
        .collect::<Vec<_>>();
    assert_eq!(new.len(), after.len() - before);
    assert!(new.iter().all(|event| event.tick == final_tick));
    assert_ne!(after[after.len() - 1], after[after.len() - 2]);
}

#[test]
fn a_phase_that_starts_again_crosses_nothing_and_a_foreign_clock_is_followed() {
    use super::playback::PhaseMove;
    let mut actions = HumanActions::default();
    let step = |cycles: f64, reset: bool| Some(PhaseMove { cycles, reset });
    // A cursor that starts at 0 crosses the left foot at 0 when it moves on, as a new actor does.
    assert_eq!(
        actions.contacts(step(0.25, false), 1.0, 0.25),
        [HumanFoot::Left]
    );
    // Then the half cycle to 0.75: the right foot at 0.5 comes down once.
    assert_eq!(
        actions.contacts(step(0.5, false), 1.0, 0.75),
        [HumanFoot::Right]
    );
    // The phase starts again from 0 (a set replaced a clip): the cycle that was left is not a
    // crossing, and the left foot at the new 0 comes down when the phase moves on.
    assert_eq!(
        actions.contacts(step(0.125, true), 1.0, 0.125),
        [HumanFoot::Left]
    );
    assert_eq!(
        actions.contacts(step(0.5, false), 1.0, 0.625),
        [HumanFoot::Right]
    );
    // Below the weight the cursor passes the feet and nothing is sent, now or later.
    assert!(actions.contacts(step(0.75, false), 0.2, 0.375).is_empty());
    assert_eq!(
        actions.contacts(step(0.25, false), 1.0, 0.625),
        [HumanFoot::Right]
    );
    // No move, no crossing.
    assert!(actions.contacts(None, 1.0, 0.0).is_empty());
    // A clock that is another one (its phase is far from the cursor) is followed with no event.
    assert!(actions.contacts(step(0.125, false), 1.0, 0.1).is_empty());
    assert_eq!(
        actions.contacts(step(0.5, false), 1.0, 0.6),
        [HumanFoot::Right]
    );
}

#[test]
fn nothing_changes_for_an_actor_without_actions() {
    let mut app = app();
    let (plain, acting) = (actor(&mut app, None), actor(&mut app, Some((0.1, 0.2))));
    for root in [plain, acting] {
        walk(&mut app, root, 1.0);
    }
    for _ in 0..30 {
        step(&mut app, &[plain, acting], STEP);
    }
    // An actor with a set that plays nothing shows the locomotion, bit for bit.
    assert_eq!(joints(&app, plain), joints(&app, acting));
    let playback = |root| {
        app.world()
            .get::<HumanMotionPlayback>(root)
            .unwrap()
            .weight(LocomotionRole::Walk)
    };
    assert_eq!(playback(plain), playback(acting));
    assert!(app.world().get::<HumanActions>(plain).is_some());
}

//! A walking actor plays `Sword_Attack` of the real UAL package as an upper-body action with a
//! host marker `hit`, next to a twin that only walks. An action that is interrupted before its
//! hit delivers its cancellation and no hit; one that plays to its end delivers one hit and one
//! completion; and the feet come down once for each crossing, left and right in turn. The checks
//! run with and without the `render` feature; the recipe skins on the GPU, so the many updates
//! stay cheap.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanAction, HumanActionCancel, HumanActionClips, HumanActionSet, HumanActions,
    HumanAnimationEvent, HumanAnimationEventKind, HumanBuildState, HumanCharacter, HumanClock,
    HumanDiagnostics, HumanFailed, HumanFoot, HumanGameDriven, HumanGamePlugin, HumanMotion,
    HumanMotionClips, HumanMotionSet, HumanPackageRegistry, HumanPlayInstance, HumanPlugin,
    HumanRecipe, HumanRequest, HumanSkeleton, LocomotionRole,
};
use human_core::rig::{UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS, UAL1_ROLES};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const TICK: f32 = 1.0 / 60.0;
/// The time of the host marker in the clip, in seconds.
const HIT: f32 = 0.4;

#[derive(Resource, Default)]
struct Log {
    failed: Vec<HumanFailed>,
    events: Vec<HumanAnimationEvent>,
}

fn record(
    mut log: ResMut<Log>,
    mut failed: MessageReader<HumanFailed>,
    mut events: MessageReader<HumanAnimationEvent>,
) {
    log.failed.extend(failed.read().cloned());
    log.events.extend(events.read().cloned());
}

fn test_app() -> App {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let registry = HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        root.join("human.motion/people-v1/manifest.human.pack.json"),
        root.join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
    ])
    .unwrap();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        TICK,
    )))
    .init_resource::<Log>()
    .add_systems(Last, record);
    app
}

/// The walking recipe with GPU skinning.
fn request() -> HumanRequest {
    let mut recipe: serde_json::Value = serde_json::from_str(WALK).unwrap();
    assert_eq!(recipe["rig"]["skinning"], "cpu_full");
    recipe["rig"]["skinning"] = serde_json::json!("gpu4");
    HumanRequest::from_recipe(
        HumanRecipe::from_json(&recipe.to_string())
            .unwrap()
            .into_recipe(),
    )
}

fn built(app: &App, root: Entity) -> bool {
    app.world()
        .get::<HumanDiagnostics>(root)
        .is_some_and(|diagnostics| diagnostics.in_flight == 0)
        && matches!(
            app.world().get::<HumanBuildState>(root),
            Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
        )
}

/// Whether the clips of the motion set and, when it has one, of the action set are ready for the
/// skeleton that the actor has now.
fn prepared(app: &App, root: Entity) -> bool {
    let world = app.world();
    let Some(skeleton) = world.get::<HumanSkeleton>(root) else {
        return false;
    };
    let motion = world
        .get::<HumanMotionClips>(root)
        .is_some_and(|clips| clips.generation == skeleton.generation)
        && world.get::<HumanGameDriven>(root).is_some();
    let actions = world.get::<HumanActionSet>(root).is_none()
        || world
            .get::<HumanActionClips>(root)
            .is_some_and(|clips| clips.generation == skeleton.generation);
    motion && actions
}

fn joints(app: &App, root: Entity) -> Vec<Transform> {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    skeleton.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| *app.world().get::<Transform>(*joint).unwrap())
        .collect()
}

/// The largest turn in radians of a joint of the upper body from the pose of the twin, and the
/// largest difference of a joint of the lower body.
fn difference(app: &App, acting: Entity, twin: Entity, mask: &[f32]) -> (f32, f32) {
    let (a, b) = (joints(app, acting), joints(app, twin));
    let (mut upper, mut lower) = (0.0f32, 0.0f32);
    for joint in 0..UAL1_JOINT_COUNT {
        // The angle of two equal rotations is not exactly 0 in floats.
        if a[joint] == b[joint] {
            continue;
        }
        let turn = a[joint].rotation.angle_between(b[joint].rotation);
        let moved = (a[joint].translation - b[joint].translation).length();
        if mask[joint] == 0.0 {
            lower = lower.max(turn).max(moved);
        } else {
            upper = upper.max(turn);
        }
    }
    (upper, lower)
}

fn events_of(app: &App, actor: Entity, instance: HumanPlayInstance) -> Vec<HumanAnimationEvent> {
    app.world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.actor == actor && event.instance == instance)
        .cloned()
        .collect()
}

fn contacts(app: &App, actor: Entity) -> Vec<HumanFoot> {
    app.world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.actor == actor)
        .filter_map(|event| match event.kind {
            HumanAnimationEventKind::Contact(foot) => {
                assert_eq!(event.instance, HumanPlayInstance::LOCOMOTION);
                Some(foot)
            }
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_walker_plays_a_sword_attack_with_a_hit_that_an_interrupt_cancels() {
    let started = Instant::now();
    let mut app = test_app();
    let attack = HumanAction::ual("attack", "Sword_Attack").with_marker("hit", HIT);
    let acting = app
        .world_mut()
        .spawn((
            request(),
            HumanCharacter::player(),
            HumanMotionSet::people(),
            HumanActionSet::new().with(attack),
        ))
        .id();
    let twin = app
        .world_mut()
        .spawn((
            request(),
            HumanCharacter::player(),
            HumanMotionSet::people(),
        ))
        .id();
    let deadline = Duration::from_secs(120);
    while !(built(&app, acting)
        && built(&app, twin)
        && prepared(&app, acting)
        && prepared(&app, twin))
    {
        app.update();
        assert!(started.elapsed() < deadline, "the preparation timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().resource::<Log>().failed.is_empty());
    let prepared_at = started.elapsed();
    let (duration, walk_speed, offset) = {
        let clips = app.world().get::<HumanActionClips>(acting).unwrap();
        assert!(clips.problems().is_empty(), "{:?}", clips.problems());
        let duration = clips
            .clip("attack")
            .expect("Sword_Attack is ready")
            .duration;
        let motion = app.world().get::<HumanMotionClips>(acting).unwrap();
        let walk = motion.clip(LocomotionRole::Walk).unwrap();
        let foot = |name: &str| UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap();
        let (left, right) = (
            walk.contact_phase(foot("foot_l")).unwrap(),
            walk.contact_phase(foot("foot_r")).unwrap(),
        );
        (
            duration,
            motion.speed(LocomotionRole::Walk).unwrap(),
            (right - left).rem_euclid(1.0),
        )
    };
    eprintln!(
        "Sword_Attack: {duration:.3} s, hit at {HIT} s; the right foot is {offset:.3} of a cycle after the left"
    );
    assert!(
        duration > HIT + 0.4,
        "the hit is partway through the clip: {duration}"
    );
    assert!(
        (0.4..0.6).contains(&offset),
        "the right foot is about half a cycle after the left: {offset}"
    );
    let mask = UAL1_ROLES
        .upper_body_mask(&UAL1_JOINT_NAMES, &UAL1_JOINT_PARENTS)
        .unwrap();
    for root in [acting, twin] {
        app.world_mut()
            .get_mut::<HumanMotion>(root)
            .unwrap()
            .velocity = Vec3::new(0.0, 0.0, walk_speed);
    }
    let mut walked = Walked::default();
    // Both walk and settle into the gait: the same pose, bit for bit.
    for _ in 0..90 {
        walked.update(&mut app, acting);
    }
    assert_eq!(difference(&app, acting, twin, &mask), (0.0, 0.0));
    assert!(contacts(&app, acting).len() >= 2);

    // Run 1: the action is interrupted before its hit at 0.4 s.
    let first = play(&mut app, acting);
    let tick_at_play = app.world().get::<HumanClock>(acting).unwrap().tick();
    let mut frames = 0;
    while !app
        .world()
        .get::<HumanActions>(acting)
        .unwrap()
        .current()
        .is_some_and(|playing| playing.time >= 0.25)
    {
        walked.update(&mut app, acting);
        frames += 1;
        assert!(frames < 120, "the action did not start");
    }
    // The spine and the arms follow the clip; the legs and the pelvis walk on, bit for bit.
    let (upper, lower) = difference(&app, acting, twin, &mask);
    eprintln!("mid-action: the upper body differs by {upper:.3} rad, the lower body by {lower}");
    assert!(upper > 0.05, "{upper}");
    assert_eq!(lower, 0.0);
    app.world_mut()
        .get_mut::<HumanActions>(acting)
        .unwrap()
        .interrupt();
    walked.update(&mut app, acting);
    let heard = events_of(&app, acting, first);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(matches!(
        &heard[0].kind,
        HumanAnimationEventKind::Cancelled {
            reason: HumanActionCancel::Interrupted,
            ..
        }
    ));
    assert!(heard[0].tick > tick_at_play);
    // The time of the hit and the end of the clip go by: no marker, no completion.
    for _ in 0..((duration + 0.5) / TICK) as usize {
        walked.update(&mut app, acting);
    }
    assert_eq!(events_of(&app, acting, first).len(), 1);
    assert!(
        app.world()
            .get::<HumanActions>(acting)
            .unwrap()
            .current()
            .is_none()
    );
    // The layer has gone out, and the walker shows the locomotion again.
    assert_eq!(difference(&app, acting, twin, &mask), (0.0, 0.0));

    // Run 2: the action plays to its end.
    let second = play(&mut app, acting);
    let tick_at_play = app.world().get::<HumanClock>(acting).unwrap().tick();
    let mut frames = 0;
    while !events_of(&app, acting, second)
        .iter()
        .any(|event| matches!(event.kind, HumanAnimationEventKind::Completed { .. }))
    {
        walked.update(&mut app, acting);
        frames += 1;
        assert!(frames < 600, "the action did not complete");
    }
    let heard = events_of(&app, acting, second);
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(matches!(
        &heard[0].kind,
        HumanAnimationEventKind::Marker { action, marker }
            if &**action == "attack" && &**marker == "hit"
    ));
    assert!(
        matches!(&heard[1].kind, HumanAnimationEventKind::Completed { action } if &**action == "attack")
    );
    // The hit comes about 0.4 s after the play, and the completion after the clip.
    let after_hit = (heard[0].tick - tick_at_play) as f32 * TICK;
    let after_end = (heard[1].tick - tick_at_play) as f32 * TICK;
    eprintln!("hit after {after_hit:.3} s, completed after {after_end:.3} s of {duration:.3}");
    assert!((after_hit - HIT).abs() < 4.0 * TICK, "{after_hit}");
    assert!((after_end - duration).abs() < 4.0 * TICK, "{after_end}");
    assert!(heard.iter().all(|event| event.actor == acting));
    assert!(second > first);
    for _ in 0..60 {
        walked.update(&mut app, acting);
    }
    assert_eq!(events_of(&app, acting, second).len(), 2);
    assert_eq!(difference(&app, acting, twin, &mask), (0.0, 0.0));

    // The feet came down once for each crossing, left and right in turn, with and without the
    // action: the twin heard the same.
    let feet = contacts(&app, acting);
    eprintln!(
        "{} contacts in {:.2} cycles of the phase",
        feet.len(),
        walked.cycles
    );
    for pair in feet.windows(2) {
        assert_ne!(pair[0], pair[1], "the feet alternate: {feet:?}");
    }
    assert!(feet.len() as f64 >= 2.0 * walked.cycles - 3.0);
    assert!(feet.len() as f64 <= 2.0 * walked.cycles + 1.0);
    assert_eq!(feet, contacts(&app, twin));
    assert!(
        app.world()
            .resource::<Log>()
            .events
            .iter()
            .filter(|event| event.instance.is_locomotion())
            .all(|event| matches!(event.kind, HumanAnimationEventKind::Contact(_)))
    );
    assert!(app.world().resource::<Log>().failed.is_empty());
    eprintln!(
        "prepared after {prepared_at:?}, all after {:?}",
        started.elapsed()
    );
}

/// The cycles that the phase of an actor has run.
#[derive(Default)]
struct Walked {
    phase: f32,
    cycles: f64,
}

impl Walked {
    /// Updates the app and counts the move of the phase of the actor, less than a cycle a frame.
    fn update(&mut self, app: &mut App, actor: Entity) {
        app.update();
        let phase = app.world().get::<HumanClock>(actor).unwrap().phase();
        self.cycles += f64::from((phase - self.phase).rem_euclid(1.0));
        self.phase = phase;
    }
}

fn play(app: &mut App, actor: Entity) -> HumanPlayInstance {
    app.world_mut()
        .get_mut::<HumanActions>(actor)
        .unwrap()
        .play("attack")
}

#[test]
#[cfg(feature = "render")]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08 and UAL"]
fn hidden_l3_action_finishes_once_before_a_portrait_cut() {
    use bevy_human::{
        HumanLod,
        HumanLodLevel::{L0, L3},
        HumanLodState,
    };
    let mut app = test_app();
    let HumanRequest::Recipe(mut recipe) = request() else {
        unreachable!()
    };
    recipe.surface.material = Some("human.core/materials/skin-default".parse().unwrap());
    let actor = app
        .world_mut()
        .spawn((
            HumanRequest::Recipe(recipe),
            HumanCharacter::npc(),
            HumanLod::Fixed(L3),
            HumanMotionSet::people(),
            HumanActionSet::new()
                .with(HumanAction::ual("attack", "Sword_Attack").with_marker("hit", HIT)),
        ))
        .id();
    let start = Instant::now();
    while !prepared(&app, actor) {
        app.update();
        assert!(app.world().resource::<Log>().failed.is_empty());
        assert!(start.elapsed() < Duration::from_secs(90));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.world().get::<HumanLodState>(actor).unwrap().active, L3);
    let joints = app
        .world()
        .get::<HumanSkeleton>(actor)
        .unwrap()
        .joints
        .clone();
    let instance = play(&mut app, actor);
    app.world_mut().entity_mut(actor).insert(Visibility::Hidden);
    for _ in 0..600 {
        app.update();
        if events_of(&app, actor, instance).len() == 2 {
            break;
        }
    }
    let heard = events_of(&app, actor, instance);
    assert_eq!(heard.len(), 2);
    assert!(matches!(
        heard[0].kind,
        HumanAnimationEventKind::Marker { .. }
    ));
    assert!(matches!(
        heard[1].kind,
        HumanAnimationEventKind::Completed { .. }
    ));
    app.world_mut()
        .entity_mut(actor)
        .insert((Visibility::Inherited, HumanLod::Fixed(L0)));
    while app.world().get::<HumanLodState>(actor).unwrap().active != L0 {
        app.update();
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        app.world().get::<HumanSkeleton>(actor).unwrap().joints,
        joints
    );
    assert_eq!(events_of(&app, actor, instance).len(), 2);
}

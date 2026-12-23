//! Two actors with a motion set play their own clips through the game layer. The checks use the
//! real hm08 and UAL packages and run with and without the `render` feature. The recipe skins
//! on the GPU, so the many updates stay cheap.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanCharacter, HumanDiagnostics, HumanFailed,
    HumanGameDriven, HumanGamePlugin, HumanLocomotion, HumanMotion, HumanMotionClip,
    HumanMotionClips, HumanMotionPlayback, HumanMotionProblemKind, HumanMotionSet,
    HumanPackageRegistry, HumanPlugin, HumanReady, HumanRecipe, HumanRequest, HumanRootMotion,
    HumanSkeleton, LocomotionRole,
};
use human_core::AssetId;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const TICK: f32 = 1.0 / 60.0;
/// The step of the checks: large steps keep the number of updates low.
const STEP: f32 = 0.1;

#[derive(Resource, Default)]
struct Log {
    ready: Vec<HumanReady>,
    failed: Vec<HumanFailed>,
}

fn record(
    mut log: ResMut<Log>,
    mut ready: MessageReader<HumanReady>,
    mut failed: MessageReader<HumanFailed>,
) {
    log.ready.extend(ready.read().copied());
    log.failed.extend(failed.read().cloned());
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

/// The walking recipe with GPU skinning. `speed` changes the recipe, so the root builds again.
fn request(speed: f64) -> HumanRequest {
    let mut recipe: serde_json::Value = serde_json::from_str(WALK).unwrap();
    assert_eq!(recipe["rig"]["skinning"], "cpu_full");
    recipe["rig"]["skinning"] = serde_json::json!("gpu4");
    recipe["pose"]["animation"]["speed"] = serde_json::json!(speed);
    HumanRequest::from_recipe(
        HumanRecipe::from_json(&recipe.to_string())
            .unwrap()
            .into_recipe(),
    )
}

fn set_step(app: &mut App, seconds: f32) {
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        seconds,
    )));
}

/// Update until `done` holds. The build and the preparation run on tasks.
fn wait(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    let started = Instant::now();
    while !done(app) {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "{what} timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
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

/// The clips of the root are prepared for the generation that it shows, and the game layer
/// drives the root.
fn prepared(app: &App, root: Entity) -> bool {
    let world = app.world();
    match (
        world.get::<HumanMotionClips>(root),
        world.get::<HumanSkeleton>(root),
    ) {
        (Some(clips), Some(skeleton)) => {
            clips.generation == skeleton.generation && world.get::<HumanGameDriven>(root).is_some()
        }
        _ => false,
    }
}

fn joint(app: &App, root: Entity, name: &str) -> Entity {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    let index = skeleton
        .names
        .iter()
        .position(|candidate| candidate.as_str() == name)
        .unwrap();
    skeleton.joints[index]
}

fn rotation(app: &App, root: Entity, name: &str) -> Quat {
    app.world()
        .get::<Transform>(joint(app, root, name))
        .unwrap()
        .rotation
}

fn drive(app: &mut App, roots: &[Entity], velocity: Vec3, grounded: bool) {
    for root in roots {
        let mut motion = app.world_mut().get_mut::<HumanMotion>(*root).unwrap();
        motion.velocity = velocity;
        motion.grounded = grounded;
    }
}

fn locomotion(app: &App, root: Entity) -> HumanLocomotion {
    app.world().get::<HumanLocomotion>(root).unwrap().clone()
}

/// The id of the clip that an actor shows.
fn shown(app: &App, root: Entity) -> AssetId {
    let role = locomotion(app, root).playing.expect("a clip plays");
    let clips = app.world().get::<HumanMotionClips>(root).unwrap();
    clips.clip(role).unwrap().id.clone()
}

fn time_of(app: &App, root: Entity, role: LocomotionRole) -> f32 {
    app.world()
        .get::<HumanMotionPlayback>(root)
        .unwrap()
        .time(role)
}

fn recipe_time(app: &App, root: Entity) -> f32 {
    app.world()
        .get::<HumanAnimation>(root)
        .unwrap()
        .playback
        .time
}

/// How far a looping cursor went from `before` to `after`, in seconds, for a clip of `duration`.
fn travelled(before: f32, after: f32, duration: f32) -> f32 {
    (after - before).rem_euclid(duration)
}

/// Updates for `frames` frames and returns the roles that each root wanted, without repeats.
fn roles(app: &mut App, root: Entity, frames: usize) -> Vec<LocomotionRole> {
    let mut seen: Vec<LocomotionRole> = Vec::new();
    for _ in 0..frames {
        app.update();
        let wanted = locomotion(app, root).wanted;
        if seen.last() != Some(&wanted) {
            seen.push(wanted);
        }
    }
    seen
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn two_actors_switch_between_ready_clips_independently() {
    let started = Instant::now();
    let mut app = test_app();
    let a = app
        .world_mut()
        .spawn((
            request(1.0),
            HumanCharacter::player(),
            HumanMotionSet::people(),
        ))
        .id();
    let b = app
        .world_mut()
        .spawn((
            request(1.0),
            HumanCharacter::player(),
            HumanMotionSet::people(),
        ))
        .id();
    // A plain recipe in the same app: no opt-in, no motion set.
    let plain = app.world_mut().spawn(request(1.0)).id();
    wait(&mut app, "the builds", |app| {
        [a, b, plain].iter().all(|root| built(app, *root))
    });
    let built_at = started.elapsed();
    wait(&mut app, "the clips", |app| {
        prepared(app, a) && prepared(app, b)
    });
    let prepared_at = started.elapsed();
    assert!(app.world().resource::<Log>().failed.is_empty());

    // Every role of the UAL set is ready with its gait speed, and nothing is reported.
    {
        let clips = app.world().get::<HumanMotionClips>(a).unwrap();
        assert_eq!(clips.missing().count(), 0);
        assert!(clips.problems().is_empty(), "{:?}", clips.problems());
        let speed = |role| clips.speed(role).unwrap();
        let (walk, run, sprint) = (
            speed(LocomotionRole::Walk),
            speed(LocomotionRole::Run),
            speed(LocomotionRole::Sprint),
        );
        eprintln!(
            "speeds walk {walk:.2} run {run:.2} sprint {sprint:.2} left {:.2} back {:.2}",
            speed(LocomotionRole::StrafeLeft),
            speed(LocomotionRole::Back)
        );
        assert!(0.5 < walk && walk < run && run < sprint && sprint < 12.0);
        assert!(clips.speed(LocomotionRole::Idle).is_none());
        assert!(clips.shots().jump > 0.0 && clips.shots().land > 0.0);
    }
    // The game layer drives the two actors, and the plain recipe is left alone.
    assert!(app.world().get::<HumanGameDriven>(plain).is_none());
    assert!(app.world().get::<HumanMotionClips>(plain).is_none());
    assert!(app.world().get::<HumanRootMotion>(a).is_some());

    // The recipe clip of a driven actor does not advance: `update_animations` skips it.
    set_step(&mut app, STEP);
    app.update();
    let (recipe_a, recipe_b, recipe_plain) = (
        recipe_time(&app, a),
        recipe_time(&app, b),
        recipe_time(&app, plain),
    );
    let (walk_speed, run_speed) = {
        let clips = app.world().get::<HumanMotionClips>(a).unwrap();
        (
            clips.speed(LocomotionRole::Walk).unwrap(),
            clips.speed(LocomotionRole::Run).unwrap(),
        )
    };
    // The recipe clip of a driven actor does not advance, and the plain recipe plays on.
    app.update();
    assert_eq!(recipe_time(&app, a), recipe_a);
    assert_eq!(recipe_time(&app, b), recipe_b);
    assert_ne!(recipe_time(&app, plain), recipe_plain);
    // One walks and the other runs, along the facing.
    drive(&mut app, &[a], Vec3::new(0.0, 0.0, walk_speed), true);
    drive(&mut app, &[b], Vec3::new(0.0, 0.0, run_speed), true);
    for _ in 0..12 {
        app.update();
    }
    assert_eq!(locomotion(&app, a).wanted, LocomotionRole::Walk);
    assert_eq!(locomotion(&app, b).wanted, LocomotionRole::Run);
    assert_eq!(locomotion(&app, a).playing, Some(LocomotionRole::Walk));
    assert_eq!(locomotion(&app, b).playing, Some(LocomotionRole::Run));
    let (clip_a, clip_b) = (shown(&app, a), shown(&app, b));
    assert!(clip_a.as_str().ends_with("/in_place/Walk_Loop"), "{clip_a}");
    assert!(
        clip_b.as_str().ends_with("/in_place/Jog_Fwd_Loop"),
        "{clip_b}"
    );
    assert_eq!(
        app.world().get::<HumanMotionPlayback>(a).unwrap().current(),
        Some(LocomotionRole::Walk)
    );
    // The two poses differ, and so do the cursors.
    let difference = rotation(&app, a, "thigh_l").angle_between(rotation(&app, b, "thigh_l"))
        + rotation(&app, a, "upperarm_l").angle_between(rotation(&app, b, "upperarm_l"));
    assert!(difference > 1e-3, "the poses are the same: {difference}");
    assert_ne!(
        time_of(&app, a, LocomotionRole::Walk),
        time_of(&app, b, LocomotionRole::Run)
    );
    assert_eq!(recipe_time(&app, a), recipe_a);
    assert_eq!(recipe_time(&app, b), recipe_b);
    // The game layer writes the root motion of a driven actor: the clips are in place.
    let root_motion = app.world().get::<HumanRootMotion>(a).unwrap();
    assert!(root_motion.delta.is_identity() && root_motion.step.is_identity());

    // Each cursor advances on its own, by the time that went by, in the clip of its role.
    let duration = |root: Entity, role| {
        app.world()
            .get::<HumanMotionClips>(root)
            .unwrap()
            .clip(role)
            .unwrap()
            .duration
    };
    let (walk_before, run_before) = (
        time_of(&app, a, LocomotionRole::Walk),
        time_of(&app, b, LocomotionRole::Run),
    );
    let (walk_length, run_length) = (
        duration(a, LocomotionRole::Walk),
        duration(b, LocomotionRole::Run),
    );
    for _ in 0..3 {
        app.update();
    }
    let walked = travelled(
        walk_before,
        time_of(&app, a, LocomotionRole::Walk),
        walk_length,
    );
    let ran = travelled(
        run_before,
        time_of(&app, b, LocomotionRole::Run),
        run_length,
    );
    assert!((walked - 3.0 * STEP).abs() < 1e-3, "{walked}");
    assert!((ran - 3.0 * STEP).abs() < 1e-3, "{ran}");

    // A strafe to the left: +X is the left of an actor that faces +Z.
    drive(&mut app, &[a], Vec3::new(run_speed, 0.0, 0.0), true);
    for _ in 0..12 {
        app.update();
    }
    assert_eq!(
        locomotion(&app, a).playing,
        Some(LocomotionRole::StrafeLeft)
    );
    assert!(shown(&app, a).as_str().ends_with("/in_place/Jog_Left_Loop"));
    assert_eq!(locomotion(&app, b).playing, Some(LocomotionRole::Run));

    // Stop one actor while the other continues. The cursor of the stopped actor leaves the
    // clip that it does not play, and the other cursor goes on.
    drive(&mut app, &[a], Vec3::ZERO, true);
    for _ in 0..12 {
        app.update();
    }
    assert_eq!(locomotion(&app, a).playing, Some(LocomotionRole::Idle));
    assert_eq!(locomotion(&app, b).playing, Some(LocomotionRole::Run));
    let stopped = time_of(&app, a, LocomotionRole::StrafeLeft);
    let idle_before = time_of(&app, a, LocomotionRole::Idle);
    let run_before = time_of(&app, b, LocomotionRole::Run);
    for _ in 0..2 {
        app.update();
    }
    assert_eq!(time_of(&app, a, LocomotionRole::StrafeLeft), stopped);
    assert_ne!(time_of(&app, a, LocomotionRole::Idle), idle_before);
    assert_ne!(time_of(&app, b, LocomotionRole::Run), run_before);
    // The joints of the stopped actor show the pose of its idle clip at the time of its cursor,
    // not the pose that its recipe clip (Walk_Loop) has: `update_animations` writes nothing.
    {
        let index = {
            let skeleton = app.world().get::<HumanSkeleton>(a).unwrap();
            skeleton
                .names
                .iter()
                .position(|name| name == "thigh_l")
                .unwrap()
        };
        let idle = app.world().get::<HumanMotionClips>(a).unwrap();
        let pose =
            idle.clip(LocomotionRole::Idle)
                .unwrap()
                .sample(time_of(&app, a, LocomotionRole::Idle));
        let written = rotation(&app, a, "thigh_l");
        assert!(written.angle_between(pose.local[index].rotation) < 1e-3);
        let animation = app.world().get::<HumanAnimation>(a).unwrap();
        let recipe = animation.clip.sample(animation.playback.time);
        assert!(
            written.angle_between(recipe.local[index].rotation) > 1e-2,
            "the joints show the recipe clip"
        );
    }

    // A jump, the fall and the landing of one actor, from its motion intent.
    drive(&mut app, &[a], Vec3::new(0.0, 4.0, 0.0), false);
    let mut sequence = roles(&mut app, a, 6);
    // Stay in the air until the actor falls.
    let mut frames = 0;
    while locomotion(&app, a).wanted != LocomotionRole::Fall && frames < 60 {
        app.update();
        frames += 1;
    }
    sequence.push(locomotion(&app, a).wanted);
    drive(&mut app, &[a], Vec3::ZERO, true);
    sequence.extend(roles(&mut app, a, 20));
    sequence.dedup();
    assert_eq!(
        sequence,
        vec![
            LocomotionRole::Jump,
            LocomotionRole::Fall,
            LocomotionRole::Land,
            LocomotionRole::Idle
        ],
        "the order of the roles"
    );
    assert_eq!(locomotion(&app, a).playing, Some(LocomotionRole::Idle));
    assert_eq!(locomotion(&app, b).playing, Some(LocomotionRole::Run));

    // An absent role: the set of one actor has a run clip that the package does not have.
    let missing_id = |family: &str| -> AssetId {
        format!("ual.core/animations/{family}/No_Such_Loop")
            .parse()
            .unwrap()
    };
    let broken = HumanMotionSet::people().with(
        LocomotionRole::Run,
        HumanMotionClip::measured(missing_id("in_place"), missing_id("root_motion")),
    );
    *app.world_mut().get_mut::<HumanMotionSet>(b).unwrap() = broken.clone();
    // The actor keeps playing and stays driven while the new set is prepared.
    let mut pose_at = rotation(&app, b, "thigh_l");
    let mut still_playing = true;
    wait(&mut app, "the new set", |app| {
        app.world()
            .get::<HumanMotionClips>(b)
            .is_some_and(|clips| clips.set() == &broken)
    });
    {
        // The wait ended at once or after some frames; at least the last frame played.
        still_playing &= app.world().get::<HumanGameDriven>(b).is_some();
        app.update();
        let now = rotation(&app, b, "thigh_l");
        still_playing &= now.angle_between(pose_at) > 0.0;
        pose_at = now;
    }
    assert!(
        still_playing,
        "the actor stopped while the clips were prepared {pose_at:?}"
    );
    drive(&mut app, &[b], Vec3::new(0.0, 0.0, 4.5), true);
    for _ in 0..12 {
        app.update();
    }
    let clips = app.world().get::<HumanMotionClips>(b).unwrap();
    assert_eq!(
        clips.missing().collect::<Vec<_>>(),
        vec![LocomotionRole::Run]
    );
    let problem = clips
        .problems()
        .iter()
        .find(|problem| problem.role == LocomotionRole::Run)
        .expect("the missing role is reported");
    assert!(
        matches!(&problem.kind, HumanMotionProblemKind::Clip(error) if error.contains("No_Such_Loop")),
        "{problem:?}"
    );
    assert_eq!(clips.problems().len(), 1);
    // The run falls back to the walk: it is wanted, and the walk clip plays.
    let state = locomotion(&app, b);
    assert_eq!(state.wanted, LocomotionRole::Run);
    assert_eq!(state.playing, Some(LocomotionRole::Walk));
    assert!(shown(&app, b).as_str().ends_with("/in_place/Walk_Loop"));
    assert_eq!(
        app.world().get::<HumanMotionPlayback>(b).unwrap().current(),
        Some(LocomotionRole::Walk)
    );
    // The other actor is not affected.
    assert!(
        app.world()
            .get::<HumanMotionClips>(a)
            .unwrap()
            .problems()
            .is_empty()
    );

    // A speed change advances the request generation and keeps the fitted rig and clips.
    let walk = app
        .world()
        .get::<HumanMotionClips>(b)
        .unwrap()
        .clip(LocomotionRole::Walk)
        .unwrap()
        .clone();
    let old_generation = app.world().get::<HumanSkeleton>(b).unwrap().generation;
    let old_joint = joint(&app, b, "thigh_l");
    app.world_mut().entity_mut(b).insert(request(1.25));
    let mut driven_throughout = true;
    wait(&mut app, "the rebuild", |app| {
        let skeleton = app.world().get::<HumanSkeleton>(b).unwrap();
        let again = skeleton.generation != old_generation;
        let clips = app.world().get::<HumanMotionClips>(b).unwrap();
        driven_throughout &= app.world().get::<HumanGameDriven>(b).is_some();
        again && clips.generation == skeleton.generation
    });
    assert!(driven_throughout);
    assert_eq!(joint(&app, b, "thigh_l"), old_joint);
    assert!(std::sync::Arc::ptr_eq(
        &walk,
        app.world()
            .get::<HumanMotionClips>(b)
            .unwrap()
            .clip(LocomotionRole::Walk)
            .unwrap()
    ));
    assert_eq!(app.world().get::<HumanMotionSet>(b).unwrap(), &broken);
    assert_eq!(locomotion(&app, b).playing, Some(LocomotionRole::Walk));
    let before = rotation(&app, b, "thigh_l");
    for _ in 0..3 {
        app.update();
    }
    assert!(rotation(&app, b, "thigh_l").angle_between(before) > 1e-4);
    assert!(app.world().get::<HumanRootMotion>(b).is_some());

    // Without its set an actor plays its recipe clip again; the other actors do not change.
    let b_before = time_of(&app, b, LocomotionRole::Walk);
    let recipe_before = recipe_time(&app, a);
    app.world_mut().entity_mut(a).remove::<HumanMotionSet>();
    for _ in 0..3 {
        app.update();
    }
    assert!(app.world().get::<HumanGameDriven>(a).is_none());
    assert!(app.world().get::<HumanMotionClips>(a).is_none());
    assert_ne!(recipe_time(&app, a), recipe_before);
    assert_ne!(time_of(&app, b, LocomotionRole::Walk), b_before);
    assert!(app.world().get::<HumanGameDriven>(b).is_some());
    assert!(app.world().resource::<Log>().failed.is_empty());
    eprintln!(
        "built after {built_at:?}, prepared after {prepared_at:?}, all after {:?}",
        started.elapsed()
    );
}

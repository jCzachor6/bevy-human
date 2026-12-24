//! A walking root moves once: the offset of `extract` goes to a stored origin, and the step of
//! each frame goes to a controller. The checks use the real hm08 and UAL packages.
//! They run with and without the `render` feature.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanActive, HumanAnimation, HumanBuildState, HumanDiagnostics, HumanPackageRegistry,
    HumanPlugin, HumanRecipe, HumanRequest, HumanRootMotion, HumanSkeleton,
    human_core::{animation::RootMotionDelta, recipe::RootMotion},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/ual-walk-root-motion.human.json"
);
const TICK: f32 = 1.0 / 60.0;

/// The controller of the host: it applies the step of each frame once.
#[derive(Resource)]
struct Host {
    apply: bool,
    /// Where the controller started. The offset of a frame applies to it.
    origin: Transform,
    /// Every step that the host applied, in order.
    steps: Vec<RootMotionDelta>,
    /// The largest distance between the controller and `origin` with the offset of the frame.
    translation_error: f32,
    turn_error: f32,
}

impl Host {
    fn new() -> Self {
        Self {
            apply: false,
            origin: Transform::IDENTITY,
            steps: Vec::new(),
            translation_error: 0.0,
            turn_error: 0.0,
        }
    }

    /// The controller now moves from `origin`, and the errors and the steps start again.
    fn restart(&mut self, origin: Transform) {
        self.origin = origin;
        self.steps.clear();
        self.translation_error = 0.0;
        self.turn_error = 0.0;
    }
}

/// A host system of `Update`. It runs once per frame, before the playback of this frame, so it
/// applies the step of the previous frame. Then the controller is at the offset of that frame.
fn apply_step(mut host: ResMut<Host>, mut roots: Query<(&HumanRootMotion, &mut Transform)>) {
    if !host.apply {
        return;
    }
    for (motion, mut transform) in &mut roots {
        let rotation = transform.rotation;
        transform.translation += rotation * motion.step.translation;
        transform.rotation = (rotation * motion.step.rotation).normalize();
        let origin = host.origin;
        let translation = origin.translation + origin.rotation * motion.delta.translation;
        let expected = origin.rotation * motion.delta.rotation;
        let error = transform.translation.distance(translation);
        let turn = (transform.rotation - expected)
            .length()
            .min((transform.rotation + expected).length());
        host.translation_error = host.translation_error.max(error);
        host.turn_error = host.turn_error.max(turn);
        host.steps.push(motion.step);
    }
}

fn test_app() -> App {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let registry = HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        root.join("human.wardrobe/generated-hm08-v3/manifest.human.pack.json"),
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
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        TICK,
    )))
    .insert_resource(Host::new())
    .add_systems(Update, apply_step);
    app
}

fn request(json: &str) -> HumanRequest {
    HumanRequest::from_recipe(HumanRecipe::from_json(json).unwrap().into_recipe())
}

/// Update until the root is `Ready` or `Failed` and no build is in flight.
fn pump(app: &mut App, root: Entity) {
    let started = Instant::now();
    loop {
        app.update();
        let settled = app
            .world()
            .get::<HumanDiagnostics>(root)
            .is_some_and(|diagnostics| diagnostics.in_flight == 0)
            && matches!(
                app.world().get::<HumanBuildState>(root),
                Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
            );
        if settled {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        app.update();
    }
}

/// A ready walking root that the host has not moved yet.
fn walking_root(app: &mut App) -> Entity {
    let root = app.world_mut().spawn(request(&walk_json())).id();
    pump(app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    root
}

fn walk_json() -> String {
    std::fs::read_to_string(WALK).unwrap()
}

fn animation(app: &App, root: Entity) -> &HumanAnimation {
    app.world().get::<HumanAnimation>(root).unwrap()
}

fn motion(app: &App, root: Entity) -> HumanRootMotion {
    *app.world().get::<HumanRootMotion>(root).unwrap()
}

/// Put the root at `origin`, restart its playback from the clip start and clear the pending
/// step, in one edit between two updates. The host controller starts from `origin`.
fn start_walk(app: &mut App, root: Entity, origin: Transform) {
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .seek(0.0);
    app.world_mut()
        .entity_mut(root)
        .insert((origin, HumanRootMotion::default()));
    let mut host = app.world_mut().resource_mut::<Host>();
    host.restart(origin);
    host.apply = true;
}

fn run(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

/// The length that the clip moves in one tick at its average speed, in metres.
fn average_tick(app: &App, root: Entity) -> f32 {
    let clip = &animation(app, root).clip;
    let cycle = clip.root_at(clip.duration).translation - clip.root_at(0.0).translation;
    cycle.length() / clip.duration * TICK
}

fn longest(steps: &[RootMotionDelta]) -> f32 {
    steps
        .iter()
        .map(|step| step.translation.length())
        .fold(0.0, f32::max)
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn composing_the_steps_of_sixty_ticks_gives_the_offset_not_the_sum_of_offsets() {
    let mut app = test_app();
    let root = walking_root(&mut app);
    assert_eq!(
        animation(&app, root).playback.root_motion,
        RootMotion::Extract
    );
    let mut replay = animation(&app, root).clone();
    replay.seek(0.0);
    let mut translation = Vec3::ZERO;
    let mut rotation = Quat::IDENTITY;
    let mut sum_of_offsets = Vec3::ZERO;
    let mut last = RootMotionDelta::default();
    let mut longest_step = 0.0f32;
    for _ in 0..60 {
        let sample = replay.advance(TICK);
        let (offset, step) = (sample.root_motion.unwrap(), sample.step.unwrap());
        translation += rotation * step.translation;
        rotation = (rotation * step.rotation).normalize();
        sum_of_offsets += offset.translation;
        longest_step = longest_step.max(step.translation.length());
        last = offset;
    }
    eprintln!(
        "F05 replay: offset {:?}, composed steps {translation:?}, sum of offsets {sum_of_offsets:?}, longest step {longest_step}",
        last.translation
    );
    // The walk of one second moves 0.975 m along +Z: the steps have the scale of the legs.
    assert!(
        (last.translation.z - 0.9745).abs() < 1e-3 && last.translation.x.abs() < 1e-3,
        "the walk goes +Z: {last:?}"
    );
    assert!((translation.z - 0.9745).abs() < 1e-3, "{translation:?}");
    assert!(
        (translation - last.translation).length() < 1e-3,
        "the steps compose to {translation:?}, the offset is {:?}",
        last.translation
    );
    assert!((rotation - last.rotation).length() < 1e-3);
    // The old reading of the offset as a frame value gives about 30 times the walk.
    assert!(sum_of_offsets.length() > 10.0 * last.translation.length());
    assert!(longest_step < 3.0 * average_tick(&app, root));

    // A pause gives identity steps and keeps the offset.
    replay.set_paused(true);
    for _ in 0..10 {
        let sample = replay.advance(TICK);
        assert_eq!(sample.step, Some(RootMotionDelta::default()));
        assert_eq!(sample.root_motion, Some(last));
    }
    replay.set_paused(false);
    let step = replay.advance(TICK).step.unwrap();
    assert!(step.translation.length() < 3.0 * average_tick(&app, root));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_host_that_applies_the_step_once_per_frame_moves_the_root_once() {
    let mut app = test_app();
    let root = walking_root(&mut app);
    let origin = Transform::from_translation(Vec3::new(3.0, 0.5, -2.0))
        .with_rotation(Quat::from_rotation_y(0.9));
    start_walk(&mut app, root, origin);
    let duration = animation(&app, root).clip.duration;
    let frames = (2.6 * duration / TICK).ceil() as usize;
    run(&mut app, frames);

    let host = app.world().resource::<Host>();
    let transform = *app.world().get::<Transform>(root).unwrap();
    let offset = motion(&app, root).delta;
    eprintln!(
        "walk of {frames} frames: offset {:?}, root moved {:?}, longest step {}, errors {} {}",
        offset.translation,
        transform.translation - origin.translation,
        longest(&host.steps),
        host.translation_error,
        host.turn_error
    );
    assert_eq!(host.steps.len(), frames);
    // The controller was at origin + the offset of the frame, whenever the host applied a step.
    assert!(host.translation_error < 1e-3, "{}", host.translation_error);
    assert!(host.turn_error < 1e-3, "{}", host.turn_error);
    // The root moved by the offset, turned by the start rotation, and by no more than that.
    // It lags the offset of the last frame by the step that the next frame applies.
    let expected = origin.translation + origin.rotation * offset.translation;
    assert!(transform.translation.distance(expected) <= longest(&host.steps) + 1e-3);
    let cycle_length = {
        let clip = &animation(&app, root).clip;
        (clip.root_at(clip.duration).translation - clip.root_at(0.0).translation).length()
    };
    let moved = (transform.translation - origin.translation).length();
    assert!(
        moved > 2.0 * cycle_length && moved < 3.2 * cycle_length,
        "{moved} m after 2.6 clips of {cycle_length} m"
    );
    // No frame was a jump: a step stays near the average speed of the clip.
    let tick = average_tick(&app, root);
    assert!(
        longest(&host.steps) < 3.0 * tick,
        "the longest step is {} m, the average tick is {tick} m",
        longest(&host.steps)
    );
}

/// The local transform of the rig root. `extract` keeps it at the baseline of the clip.
fn rig_root(app: &App, root: Entity) -> Transform {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    *app.world().get::<Transform>(skeleton.joints[0]).unwrap()
}

/// Walk for more than a clip, run `action` between two updates, walk for a while and check that
/// no step was a jump. The controller starts again from the root after the first frame, because
/// that frame still applies the step of the tick before `action`.
fn check_reset(label: &str, pose_stays: bool, action: impl FnOnce(&mut App, Entity)) {
    let mut app = test_app();
    let root = walking_root(&mut app);
    let origin = Transform::from_translation(Vec3::new(-4.0, 0.0, 1.0))
        .with_rotation(Quat::from_rotation_y(-0.6));
    start_walk(&mut app, root, origin);
    let duration = animation(&app, root).clip.duration;
    run(&mut app, (1.7 * duration / TICK) as usize);
    let before = motion(&app, root).delta;
    assert!(before.translation.length() > 1.2, "{label}: {before:?}");
    let tick = average_tick(&app, root);

    app.world_mut().resource_mut::<Host>().steps.clear();
    let pose_before = rig_root(&app, root);
    action(&mut app, root);
    run(&mut app, 1);
    let pose_after = rig_root(&app, root);
    let current = *app.world().get::<Transform>(root).unwrap();
    app.world_mut().resource_mut::<Host>().restart(current);
    run(&mut app, 80);

    let host = app.world().resource::<Host>();
    let after = motion(&app, root).delta;
    eprintln!(
        "{label}: offset {:?} -> {:?}, longest step {}, tick {tick}, rig root {:?} -> {:?}",
        before.translation,
        after.translation,
        longest(&host.steps),
        pose_before.translation,
        pose_after.translation
    );
    assert!(
        longest(&host.steps) < 3.0 * tick,
        "{label}: a step of {} m after the reset",
        longest(&host.steps)
    );
    assert!(
        host.translation_error < 1e-3 && host.turn_error < 1e-3,
        "{label}"
    );
    // A teleport moves the character of the host, not the pose: the rig root stays where it is.
    // A seek moves it to the clip root of the new time.
    assert_eq!(
        pose_stays,
        pose_after.translation.distance(pose_before.translation) < 1e-5,
        "{label}: the rig root went from {:?} to {:?}",
        pose_before.translation,
        pose_after.translation
    );
    // The offset restarted: it holds the walk since the reset only.
    assert!(
        after.translation.length() < 81.0 * 1.5 * tick,
        "{label}: the offset kept the old walk: {after:?}"
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_seek_never_puts_a_jump_into_a_step() {
    check_reset("seek", false, |app, root| {
        let duration = animation(app, root).clip.duration;
        app.world_mut()
            .get_mut::<HumanAnimation>(root)
            .unwrap()
            .seek(duration * 0.4);
    });
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_policy_change_away_from_extract_and_back_never_puts_a_jump_into_a_step() {
    check_reset("policy", false, |app, root| {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
        animation.set_root_motion(RootMotion::Preserve);
        for _ in 0..5 {
            app.update();
            // Only `extract` has root motion for the host.
            assert_eq!(motion(app, root).step, RootMotionDelta::default());
            assert_eq!(motion(app, root).delta, RootMotionDelta::default());
        }
        app.world_mut()
            .get_mut::<HumanAnimation>(root)
            .unwrap()
            .set_root_motion(RootMotion::Extract);
    });
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_teleport_with_reset_root_motion_never_puts_a_jump_into_a_step() {
    check_reset("teleport", true, |app, root| {
        // The host puts the character somewhere else, and tells the playback.
        app.world_mut()
            .get_mut::<Transform>(root)
            .unwrap()
            .translation = Vec3::new(120.0, 0.0, -80.0);
        app.world_mut()
            .get_mut::<HumanAnimation>(root)
            .unwrap()
            .reset_root_motion();
    });
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_rebuild_never_puts_a_jump_into_a_step() {
    let mut app = test_app();
    let root = walking_root(&mut app);
    let origin = Transform::from_translation(Vec3::new(1.0, 0.0, 2.0))
        .with_rotation(Quat::from_rotation_y(2.0));
    start_walk(&mut app, root, origin);
    let duration = animation(&app, root).clip.duration;
    run(&mut app, (1.7 * duration / TICK) as usize);
    assert!(motion(&app, root).delta.translation.length() > 1.2);
    let tick = average_tick(&app, root);
    let before = app.world().get::<HumanActive>(root).unwrap().generation;
    app.world_mut().resource_mut::<Host>().steps.clear();

    let mut changed: serde_json::Value = serde_json::from_str(&walk_json()).unwrap();
    changed["body"] = serde_json::json!({"weight": 0.6});
    app.world_mut()
        .entity_mut(root)
        .insert(request(&changed.to_string()));
    let started = Instant::now();
    while app.world().get::<HumanActive>(root).unwrap().generation == before {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "rebuild timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        app.world().get::<HumanActive>(root).unwrap().generation,
        before + 1
    );
    // The fresh playback and root motion start from zero: one tick of motion, no jump.
    let fresh = motion(&app, root);
    eprintln!("rebuild: fresh {:?}", fresh);
    assert!(fresh.delta.translation.length() < 3.0 * tick, "{fresh:?}");
    assert!(fresh.step.translation.length() < 3.0 * tick, "{fresh:?}");
    run(&mut app, 40);
    let host = app.world().resource::<Host>();
    eprintln!(
        "rebuild: {} frames, longest step {}, tick {tick}",
        host.steps.len(),
        longest(&host.steps)
    );
    assert!(
        longest(&host.steps) < 3.0 * tick,
        "a step of {} m during the rebuild",
        longest(&host.steps)
    );
    // The new playback walks from its own start: about 40 ticks since the install.
    let after = motion(&app, root).delta;
    assert!(after.translation.length() < 45.0 * 1.5 * tick, "{after:?}");
}

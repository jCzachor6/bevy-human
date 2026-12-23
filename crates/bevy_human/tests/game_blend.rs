//! One actor goes from idle to a walk, a run, a walk and a stop on the real hm08 and UAL
//! packages, and a second actor stands on a clock that its host never advances. The checks run
//! with and without the `render` feature; the recipe skins on the GPU, so the many updates stay
//! cheap.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanBuildState, HumanCharacter, HumanClock, HumanDiagnostics, HumanFailed, HumanGameDriven,
    HumanGamePlugin, HumanLocomotion, HumanMotion, HumanMotionClips, HumanMotionPlayback,
    HumanMotionSet, HumanMotionState, HumanPackageRegistry, HumanPlugin, HumanRecipe, HumanRequest,
    HumanRootMotion, HumanSkeleton, LocomotionRole,
};
use human_core::{
    locomotion::{QUICKEST_CYCLES, phase_time},
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const TICK: f32 = 1.0 / 60.0;
/// The largest turn in radians of any canonical joint from one frame of 1/60 s to the next, in a
/// stage. The clips and the fades stay below it; a cut between two of the poses would pass it.
/// The fastest joint of the jog, the left knee, turns 0.53 rad in one such frame by itself, so
/// the run and the walk that follows it have a wider bound. A cut from the recipe walk to the
/// idle, or from the walk to the run, turns a joint by more than 1 rad.
fn bound(stage: &str) -> f32 {
    match stage {
        "run" | "walk again" => 0.8,
        _ => 0.35,
    }
}

#[derive(Resource, Default)]
struct Log {
    failed: Vec<HumanFailed>,
}

fn record(mut log: ResMut<Log>, mut failed: MessageReader<HumanFailed>) {
    log.failed.extend(failed.read().cloned());
}

/// The host moves the actor with this marker: its own controller integrates the intent into the
/// root `Transform`, and keeps where it put the root.
#[derive(Component)]
struct Moved(Vec3);

fn move_roots(time: Res<Time>, mut roots: Query<(&HumanMotion, &mut Transform, &mut Moved)>) {
    for (motion, mut transform, mut moved) in &mut roots {
        moved.0 += Vec3::new(motion.velocity.x, 0.0, motion.velocity.z) * time.delta_secs();
        transform.translation = moved.0;
    }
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
    .add_systems(Update, move_roots)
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

/// The rotations of the canonical joints, or `None` before the skeleton.
fn rotations(app: &App, root: Entity) -> Option<Vec<Quat>> {
    let skeleton = app.world().get::<HumanSkeleton>(root)?;
    skeleton.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| app.world().get::<Transform>(*joint).map(|t| t.rotation))
        .collect()
}

/// The largest turn of a joint between two poses, and the joint.
fn largest_turn(a: &[Quat], b: &[Quat]) -> (f32, usize) {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.angle_between(*b))
        .enumerate()
        .fold((0.0, 0), |(most, at), (index, turn)| {
            if turn > most {
                (turn, index)
            } else {
                (most, at)
            }
        })
}

/// The height of a canonical joint in the space of the clip root.
fn height(local: &[LocalTransform], joint: usize) -> f32 {
    let mut model = Mat4::IDENTITY;
    let mut chain = Vec::new();
    let mut current = Some(joint);
    while let Some(index) = current {
        chain.push(local[index]);
        current = UAL1_JOINT_PARENTS[index].map(|parent| parent as usize);
    }
    for transform in chain.iter().rev() {
        model *= transform.matrix();
    }
    model.transform_point3(Vec3::ZERO).y
}

/// Each moving clip, sampled at a phase plus its lead, has its left foot in the air just before
/// the phase 0 and on the ground just after it, and its right foot so half a cycle later.
fn assert_feet_in_step(clips: &HumanMotionClips) {
    let joint = |name: &str| UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap();
    for role in LocomotionRole::ALL.into_iter().filter(|role| role.moving()) {
        let clip = clips.clip(role).unwrap();
        for (foot, contact) in [(joint("foot_l"), 0.0), (joint("foot_r"), 0.5)] {
            let at = |phase: f32| {
                let time = phase_time(contact + phase, clips.lead(role), clip.duration);
                height(&clip.sample(time).local, foot)
            };
            let heights = (0..64)
                .map(|step| at(step as f32 / 64.0))
                .collect::<Vec<_>>();
            let lowest = heights.iter().copied().fold(f32::INFINITY, f32::min);
            let highest = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let down = |phase: f32| (at(phase) - lowest) / (highest - lowest) < 0.25;
            assert!(
                !down(-0.08) && down(0.05),
                "{}: the foot {foot} is not down at its contact",
                role.name()
            );
        }
    }
}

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

/// What the frames of the moving actor showed.
#[derive(Default)]
struct Watch {
    previous: Option<Vec<Quat>>,
    phase: Option<f32>,
    /// The largest turn of a joint in one frame of each stage, and the joint.
    largest: Vec<(&'static str, f32, usize)>,
}

impl Watch {
    fn frame(&mut self, app: &App, root: Entity, stage: &'static str) {
        let Some(now) = rotations(app, root) else {
            return;
        };
        if let Some(previous) = &self.previous {
            let (turn, joint) = largest_turn(previous, &now);
            assert!(
                turn < bound(stage),
                "{stage}: joint {joint} turned {turn} rad in one frame"
            );
            match self.largest.last_mut() {
                Some(last) if last.0 == stage => {
                    if turn > last.1 {
                        *last = (stage, turn, joint);
                    }
                }
                _ => self.largest.push((stage, turn, joint)),
            }
        }
        self.previous = Some(now);
        if let Some(clock) = app.world().get::<HumanClock>(root) {
            if let Some(previous) = self.phase {
                let moved = (clock.phase() - previous).rem_euclid(1.0);
                assert!(
                    moved <= QUICKEST_CYCLES * TICK + 1e-5,
                    "{stage}: the phase jumped from {previous} to {}",
                    clock.phase()
                );
            }
            self.phase = Some(clock.phase());
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn idle_walk_run_walk_stop_blend_on_one_clock() {
    let started = Instant::now();
    let mut app = test_app();
    let mover = app
        .world_mut()
        .spawn((
            request(),
            HumanCharacter::player(),
            HumanMotionSet::people(),
            Moved(Vec3::ZERO),
        ))
        .id();
    // A second actor on a clock that its host does not advance, though its intent walks.
    let still = app
        .world_mut()
        .spawn((
            request(),
            HumanCharacter::player(),
            HumanMotionSet::people(),
            HumanClock::manual(),
            HumanMotion {
                velocity: Vec3::new(0.0, 0.0, 1.5),
                ..HumanMotion::default()
            },
        ))
        .id();
    let mut watch = Watch::default();
    let mut takeover = None;
    let deadline = Duration::from_secs(120);
    while !(built(&app, mover)
        && built(&app, still)
        && prepared(&app, mover)
        && prepared(&app, still))
    {
        let before = rotations(&app, mover);
        let driven = app.world().get::<HumanGameDriven>(mover).is_some();
        app.update();
        watch.frame(&app, mover, "takeover");
        if !driven && app.world().get::<HumanGameDriven>(mover).is_some() {
            takeover = before;
        }
        assert!(started.elapsed() < deadline, "the preparation timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().resource::<Log>().failed.is_empty());
    let recipe_pose = takeover.expect("the game layer took the actor over");
    let prepared_at = started.elapsed();
    let (walk_speed, run_speed) = {
        let clips = app.world().get::<HumanMotionClips>(mover).unwrap();
        for role in LocomotionRole::ALL {
            if let Some(clip) = clips.clip(role) {
                eprintln!(
                    "{:>12}: {:.3} s, speed {:?}, lead {:.3}",
                    role.name(),
                    clip.duration,
                    clips.speed(role),
                    clips.lead(role)
                );
            }
        }
        assert_feet_in_step(clips);
        (
            clips.speed(LocomotionRole::Walk).unwrap(),
            clips.speed(LocomotionRole::Run).unwrap(),
        )
    };
    let still_state = simulation(&app, still);
    let still_pose = rotations(&app, still).unwrap();
    assert_eq!(app.world().get::<HumanClock>(still).unwrap().tick(), 0);

    let stages = [
        ("idle", 0.0, 30),
        ("walk", walk_speed, 90),
        ("run", run_speed, 90),
        ("walk again", walk_speed, 90),
        ("stop", 0.0, 90),
    ];
    let mut cut_at_switch = 0.0f32;
    for (stage, speed, frames) in stages {
        // The switch would cut from the pose of the last stage to the clip of this one.
        if stage == "run" {
            let clips = app.world().get::<HumanMotionClips>(mover).unwrap();
            let phase = app.world().get::<HumanClock>(mover).unwrap().phase();
            let at = |role: LocomotionRole| {
                let clip = clips.clip(role).unwrap();
                clip.sample(phase_time(phase, clips.lead(role), clip.duration))
                    .local
                    .iter()
                    .map(|local| local.rotation)
                    .collect::<Vec<_>>()
            };
            cut_at_switch = largest_turn(&at(LocomotionRole::Walk), &at(LocomotionRole::Run)).0;
        }
        app.world_mut()
            .get_mut::<HumanMotion>(mover)
            .unwrap()
            .velocity = Vec3::new(0.0, 0.0, speed);
        let mut moved = 0.0;
        for _ in 0..frames {
            let phase = app.world().get::<HumanClock>(mover).unwrap().phase();
            app.update();
            watch.frame(&app, mover, stage);
            moved +=
                (app.world().get::<HumanClock>(mover).unwrap().phase() - phase).rem_euclid(1.0);
            // The host moves the root, and the plugin adds nothing to it.
            let expected = app.world().get::<Moved>(mover).unwrap().0;
            let root = app.world().get::<Transform>(mover).unwrap();
            assert_eq!(root.translation, expected, "{stage}");
            assert_eq!(root.rotation, Quat::IDENTITY);
            let root_motion = app.world().get::<HumanRootMotion>(mover).unwrap();
            assert!(root_motion.delta.is_identity() && root_motion.step.is_identity());
        }
        let locomotion = app.world().get::<HumanLocomotion>(mover).unwrap();
        let playback = app.world().get::<HumanMotionPlayback>(mover).unwrap();
        eprintln!(
            "{stage}: {:?}, {moved:.2} cycles, walk {:.2} run {:.2} idle {:.2}",
            locomotion.playing,
            playback.weight(LocomotionRole::Walk),
            playback.weight(LocomotionRole::Run),
            playback.weight(LocomotionRole::Idle)
        );
        match stage {
            "walk" | "walk again" => {
                assert_eq!(locomotion.playing, Some(LocomotionRole::Walk));
                assert!(moved > 0.5, "{stage}: {moved}");
            }
            "run" => {
                assert_eq!(locomotion.playing, Some(LocomotionRole::Run));
                assert!(moved > 1.0, "{stage}: {moved}");
            }
            _ => assert_eq!(locomotion.playing, Some(LocomotionRole::Idle)),
        }
    }
    // After the stop the phase stands, and the idle plays.
    let held = app.world().get::<HumanClock>(mover).unwrap().phase();
    app.update();
    assert_eq!(app.world().get::<HumanClock>(mover).unwrap().phase(), held);
    assert_eq!(
        app.world()
            .get::<HumanMotionPlayback>(mover)
            .unwrap()
            .weight(LocomotionRole::Idle),
        1.0
    );

    // A cut at the takeover or at the switch to the run would pass the bound.
    let settled = rotations(&app, mover).unwrap();
    let cut_at_takeover = largest_turn(&recipe_pose, &settled).0;
    for (stage, turn, joint) in &watch.largest {
        eprintln!("{stage}: largest turn in a frame {turn:.3} rad, joint {joint}");
    }
    eprintln!(
        "a cut would turn {cut_at_takeover:.3} rad at the takeover and {cut_at_switch:.3} rad \
         at the run"
    );
    assert!(cut_at_takeover > bound("takeover") && cut_at_switch > bound("run"));

    // The actor on its own clock did not change, and moves on with the first step of its host.
    assert_eq!(simulation(&app, still), still_state);
    assert_eq!(rotations(&app, still).unwrap(), still_pose);
    assert_eq!(
        app.world().get::<Transform>(still).unwrap().translation,
        Vec3::ZERO
    );
    app.world_mut()
        .get_mut::<HumanClock>(still)
        .unwrap()
        .advance(TICK);
    app.update();
    let clock = app.world().get::<HumanClock>(still).unwrap();
    assert_eq!(clock.tick(), 1);
    assert!(app.world().get::<HumanMotionState>(still).unwrap().speed > 0.0);
    eprintln!(
        "prepared after {prepared_at:?}, all after {:?}",
        started.elapsed()
    );
}

//! Changing clothes during play, on the real hm08, wardrobe and UAL packages. A walking actor that
//! the game layer drives, with a sword in its hand, a light on the sword and an action that
//! loops, changes its shirt and then the tint of its shirt: the stride, the action, the markers,
//! the sword and the dimensions go on through each install. A change that cannot be built keeps
//! the last valid outfit and all that goes with it. A plain actor that plays a clip through
//! `HumanAnimation` keeps its clip time. A host that owns the pose through a rebuild writes the
//! new joints in the frame of the rebuild and gives the pose back on them.
//!
//! The recipes skin on the GPU, so the many updates stay cheap. The checks run with and without
//! the `render` feature.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanAction, HumanActionClips, HumanActionSet, HumanActions, HumanActive, HumanAnimation,
    HumanAnimationEvent, HumanAnimationEventKind, HumanBuildState, HumanCharacter, HumanClock,
    HumanDiagnostics, HumanDimensions, HumanDimensionsOverride, HumanFailed, HumanFittedDimensions,
    HumanGameDriven, HumanGamePlugin, HumanHostPose, HumanInspection, HumanJoint, HumanJointRoles,
    HumanMotion, HumanMotionClips, HumanMotionPlayback, HumanMotionSet, HumanPackageRegistry,
    HumanPlayInstance, HumanPlaybackSet, HumanPlugin, HumanReady, HumanRecipe, HumanRequest,
    HumanRigChange, HumanRootMotion, HumanSet, HumanSkeleton, HumanSocket, HumanSocketBinding,
    JointRole, LocomotionRole,
};
use human_core::rig::UAL1_JOINT_COUNT;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const WALK_ROOT_MOTION: &str =
    include_str!("../../../assets/humans/ual-walk-root-motion.human.json");
const TICK: f32 = 1.0 / 60.0;
/// The largest turn in radians of any canonical joint from one frame of 1/60 s to the next while
/// the actor walks and swings its sword at half pace, as in `game_pose.rs`.
const WALK_BOUND: f32 = 0.35;
/// The rate of the looping action: at rate 1 the swing alone turns a joint by more than the bound.
const RATE: f32 = 0.5;
/// The markers of the action, in seconds of its clip.
const MARKERS: [(&str, f32); 3] = [("first", 0.1), ("second", 0.5), ("third", 0.9)];
/// The radius that the host gives the collider of the actor instead of the fitted one.
const RADIUS: f32 = 0.3;
const EYE_HEIGHT: f32 = 1.55;

/// The shirt of the actor: the one change that the tests make to the recipe.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shirt {
    /// The tunic as it is.
    Worn,
    /// The tunic is disabled: the shirt is off.
    Off,
    /// The tunic is back, with the material of the trousers: another tint.
    Tinted,
    /// A garment that the package does not have: a request that cannot be built.
    Cape,
}

/// The recipe `base` with the trousers, the shirt and GPU skinning, as a request. The package
/// pin of the wardrobe is added to the pins of the recipe.
fn request(base: &str, shirt: Shirt) -> HumanRequest {
    let mut recipe: serde_json::Value = serde_json::from_str(base).unwrap();
    recipe["packages"].as_array_mut().unwrap().push(json!({
        "id": "human.wardrobe",
        "revision": "generated-hm08-v3",
    }));
    recipe["rig"]["skinning"] = json!("gpu4");
    let garment = |asset: &str| json!({"slot": "clothes", "asset": format!("human.wardrobe/clothes/{asset}")});
    let mut clothes = vec![garment("trousers")];
    clothes.push(match shirt {
        Shirt::Worn => garment("tunic"),
        Shirt::Off => {
            let mut tunic = garment("tunic");
            tunic["enabled"] = json!(false);
            tunic
        }
        Shirt::Tinted => {
            let mut tunic = garment("tunic");
            tunic["material"] = json!("human.wardrobe/materials/trousers");
            tunic
        }
        Shirt::Cape => garment("cape"),
    });
    recipe["attachments"] = json!(clothes);
    HumanRequest::from_recipe(
        HumanRecipe::from_json(&recipe.to_string())
            .unwrap()
            .into_recipe(),
    )
}

#[derive(Resource, Default)]
struct Log {
    failed: Vec<HumanFailed>,
    ready: Vec<HumanReady>,
    events: Vec<HumanAnimationEvent>,
}

fn record(
    mut log: ResMut<Log>,
    mut failed: MessageReader<HumanFailed>,
    mut ready: MessageReader<HumanReady>,
    mut events: MessageReader<HumanAnimationEvent>,
) {
    log.failed.extend(failed.read().cloned());
    log.ready.extend(ready.read().copied());
    log.events.extend(events.read().cloned());
}

/// Whether the host advances the clocks of its actors by one frame in each frame.
#[derive(Resource, Default)]
struct Ticking(bool);

fn tick_clocks(ticking: Res<Ticking>, mut clocks: Query<&mut HumanClock>) {
    if ticking.0 {
        for mut clock in &mut clocks {
            clock.advance(TICK);
        }
    }
}

/// What a system right after `HumanSet::Commit` sees of each install. The install frame is the
/// only frame in which the previous joints are gone and the sockets must already name the new ones.
#[derive(Resource, Default)]
struct Commits {
    /// Every socket whose joint is not a joint of the current skeleton of its actor.
    violations: Vec<String>,
    installs: Vec<Install>,
    /// The sockets checked after a commit that installed a skeleton.
    checked: usize,
}

struct Install {
    generation: u64,
    /// The rotations that the new canonical joints show when they are installed: the pose of the
    /// build, the pose that a restart would show.
    build_pose: Vec<Quat>,
    dimensions: Option<HumanDimensions>,
}

fn check_commit(
    mut commits: ResMut<Commits>,
    actors: Query<(Entity, Ref<HumanSkeleton>, Option<&HumanDimensions>)>,
    sockets: Query<(Entity, &HumanSocket)>,
    joints: Query<(&HumanJoint, &Transform)>,
) {
    for (actor, skeleton, dimensions) in &actors {
        let installed = skeleton.is_changed();
        for (item, socket) in &sockets {
            if socket.actor != actor || !installed {
                continue;
            }
            commits.checked += 1;
            let bound = match socket.binding() {
                HumanSocketBinding::Bound { joint, generation } => {
                    generation == skeleton.generation
                        && skeleton.joints.contains(&joint)
                        && joints.get(joint).is_ok()
                }
                HumanSocketBinding::Unbound => false,
            };
            if !bound {
                commits.violations.push(format!(
                    "{item}: {:?} after the commit of generation {}",
                    socket.binding(),
                    skeleton.generation
                ));
            }
        }
        if installed {
            let build_pose = skeleton.joints[..UAL1_JOINT_COUNT]
                .iter()
                .map(|joint| joints.get(*joint).unwrap().1.rotation)
                .collect();
            commits.installs.push(Install {
                generation: skeleton.generation,
                build_pose,
                dimensions: dimensions.copied(),
            });
        }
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
        HumanGamePlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        TICK,
    )))
    .init_resource::<Log>()
    .init_resource::<Ticking>()
    .init_resource::<Commits>()
    .add_systems(Update, (tick_clocks, check_commit.after(HumanSet::Commit)))
    .add_systems(Last, record);
    app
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

/// Whether the game layer drives the root with the clips of its current skeleton, and the
/// action `name`, if any, is ready for it.
fn prepared(app: &App, root: Entity, action: Option<&str>) -> bool {
    let world = app.world();
    let motion = match (
        world.get::<HumanMotionClips>(root),
        world.get::<HumanSkeleton>(root),
    ) {
        (Some(clips), Some(skeleton)) => {
            clips.generation == skeleton.generation && world.get::<HumanGameDriven>(root).is_some()
        }
        _ => false,
    };
    motion
        && action.is_none_or(|name| {
            world
                .get::<HumanActionClips>(root)
                .is_some_and(|clips| clips.is_ready(name))
        })
}

/// Updates until every root is built and the game layer drives it.
fn wait(app: &mut App, roots: &[Entity], action: Option<&str>) {
    let started = Instant::now();
    while !roots
        .iter()
        .all(|root| built(app, *root) && prepared(app, *root, action))
    {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the preparation timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().resource::<Log>().failed.is_empty());
}

fn generation(app: &App, root: Entity) -> u64 {
    app.world().get::<HumanActive>(root).unwrap().generation
}

fn global(app: &App, entity: Entity) -> GlobalTransform {
    *app.world().get::<GlobalTransform>(entity).unwrap()
}

/// The largest difference of two world transforms, over the columns of their matrices.
fn difference(a: &GlobalTransform, b: &GlobalTransform) -> f32 {
    let (a, b) = (a.to_matrix(), b.to_matrix());
    (0..4)
        .map(|column| (a.col(column) - b.col(column)).abs().max_element())
        .fold(0.0, f32::max)
}

/// The rotations of the canonical joints of the current skeleton.
fn rotations(app: &App, root: Entity) -> Vec<Quat> {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    skeleton.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| app.world().get::<Transform>(*joint).unwrap().rotation)
        .collect()
}

fn local_pose(app: &App, root: Entity) -> Vec<Transform> {
    let skeleton = app.world().get::<HumanSkeleton>(root).unwrap();
    skeleton.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| *app.world().get::<Transform>(*joint).unwrap())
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

/// The angle between two rotations, precise for small angles too.
fn apart(a: Quat, b: Quat) -> f32 {
    2.0 * (a.conjugate() * b).xyz().length().min(1.0).asin()
}

fn walking(speed: f32) -> HumanMotion {
    HumanMotion {
        velocity: Vec3::new(0.0, 0.0, speed),
        grounded: true,
        ..HumanMotion::default()
    }
}

/// The actor with its sword, its light and its action: what the game keeps through an outfit
/// change, and what each frame is checked against.
struct Scene {
    actor: Entity,
    sword: Entity,
    light: Entity,
    grip: Transform,
    light_local: Transform,
    /// The action that plays, once it has been played.
    instance: Option<HumanPlayInstance>,
    /// The steady phase step of a tick, in cycles, once the actor walks.
    phase_step: f32,
    /// The dimensions of the root, which no outfit changes.
    dimensions: Option<HumanDimensions>,
    fitted: Option<HumanFittedDimensions>,
    /// The largest turn of a canonical joint in one frame of a ticking clock so far.
    largest: f32,
}

/// What a frame shows of the actor.
struct Snapshot {
    generation: u64,
    joints: Vec<Entity>,
    tick: u64,
    phase: f32,
    rotations: Vec<Quat>,
    action_time: Option<f64>,
}

impl Scene {
    fn spawn(app: &mut App, shirt: Shirt) -> Self {
        let actions = HumanActionSet::new().with(
            MARKERS.iter().fold(
                // At half its pace the swing of the sword turns the joints by less than the walk bound.
                HumanAction::ual("attack", "Sword_Attack")
                    .looped()
                    .with_rate(RATE),
                |action, (name, time)| action.with_marker(*name, *time),
            ),
        );
        let actor = app
            .world_mut()
            .spawn((
                request(WALK, shirt),
                HumanCharacter::player(),
                HumanClock::manual(),
                HumanMotionSet::people(),
                actions,
                walking(0.0),
                HumanDimensionsOverride {
                    capsule_radius: Some(RADIUS),
                    eye_height: Some(EYE_HEIGHT),
                    ..default()
                },
            ))
            .id();
        let grip = Transform::from_xyz(0.02, 0.08, 0.03)
            .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2));
        let sword = app
            .world_mut()
            .spawn((HumanSocket::right_hand(actor, grip), ChildOf(actor)))
            .id();
        let light_local =
            Transform::from_xyz(0.0, 0.35, 0.05).with_rotation(Quat::from_rotation_z(0.4));
        let light = app.world_mut().spawn((light_local, ChildOf(sword))).id();
        Self {
            actor,
            sword,
            light,
            grip,
            light_local,
            instance: None,
            phase_step: 0.0,
            dimensions: None,
            fitted: None,
            largest: 0.0,
        }
    }

    /// Wait for the build and the clips, then walk and swing the sword until the state is steady.
    fn start(&mut self, app: &mut App) {
        wait(app, &[self.actor], Some("attack"));
        let speed = app
            .world()
            .get::<HumanMotionClips>(self.actor)
            .unwrap()
            .speed(LocomotionRole::Walk)
            .unwrap();
        *app.world_mut().get_mut::<HumanMotion>(self.actor).unwrap() = walking(speed);
        app.world_mut().resource_mut::<Ticking>().0 = true;
        for _ in 0..40 {
            app.update();
        }
        self.instance = Some(
            app.world_mut()
                .get_mut::<HumanActions>(self.actor)
                .unwrap()
                .play("attack"),
        );
        for _ in 0..10 {
            app.update();
        }
        let before = self.snapshot(app);
        app.update();
        let after = self.snapshot(app);
        self.phase_step = (after.phase - before.phase).rem_euclid(1.0);
        assert!(
            self.phase_step > 0.005,
            "the actor walks: {}",
            self.phase_step
        );
        self.dimensions = app.world().get::<HumanDimensions>(self.actor).copied();
        self.fitted = app
            .world()
            .get::<HumanFittedDimensions>(self.actor)
            .copied();
        let dimensions = self.dimensions.unwrap();
        assert_eq!(dimensions.capsule.unwrap().radius, RADIUS, "the override");
        assert_eq!(dimensions.eye_height, EYE_HEIGHT);
        let playback = app.world().get::<HumanMotionPlayback>(self.actor).unwrap();
        assert!(!playback.fading(), "the walk is steady");
        assert_eq!(playback.current(), Some(LocomotionRole::Walk));
    }

    fn snapshot(&self, app: &App) -> Snapshot {
        let world = app.world();
        let clock = world.get::<HumanClock>(self.actor).unwrap();
        Snapshot {
            generation: generation(app, self.actor),
            joints: world
                .get::<HumanSkeleton>(self.actor)
                .unwrap()
                .joints
                .clone(),
            tick: clock.tick(),
            phase: clock.phase(),
            rotations: rotations(app, self.actor),
            action_time: world
                .get::<HumanActions>(self.actor)
                .unwrap()
                .current()
                .map(|playing| playing.time),
        }
    }

    /// One frame, and the checks of the frame against the one before it. With `ticking`, the host
    /// advances the clock by one tick. Every frame, and the install frame in particular, must
    /// show the same walk, the same action, the same sword and the same dimensions.
    fn step(&mut self, app: &mut App, ticking: bool, previous: &Snapshot) -> Snapshot {
        app.world_mut().resource_mut::<Ticking>().0 = ticking;
        app.update();
        let now = self.snapshot(app);
        let world = app.world();
        let frame = format!(
            "frame after tick {} (generation {})",
            previous.tick, now.generation
        );

        // One clock, one tick for each frame in which the host advances it, and a phase that runs
        // as it did. A restart of the walk would put the phase back, and the pose with it.
        assert_eq!(now.tick, previous.tick + u64::from(ticking), "{frame}");
        let phase = (now.phase - previous.phase).rem_euclid(1.0);
        let expected = if ticking { self.phase_step } else { 0.0 };
        assert!(
            (phase - expected).abs() < 2e-4,
            "{frame}: the phase moved by {phase}, not {expected}"
        );
        let (turn, joint) = largest_turn(&previous.rotations, &now.rotations);
        if ticking {
            assert!(
                turn < WALK_BOUND,
                "{frame}: joint {joint} turned {turn} rad"
            );
            self.largest = self.largest.max(turn);
        } else {
            assert_eq!(
                previous.rotations, now.rotations,
                "{frame}: a clock that stands moves nothing"
            );
        }
        let playback = world.get::<HumanMotionPlayback>(self.actor).unwrap();
        assert_eq!(playback.current(), Some(LocomotionRole::Walk), "{frame}");
        assert!(!playback.fading(), "{frame}: no fade starts at an install");
        assert!(
            world.get::<HumanGameDriven>(self.actor).is_some(),
            "{frame}"
        );

        // The same play of the same action, which moved by one tick at its rate.
        let actions = world.get::<HumanActions>(self.actor).unwrap();
        let playing = actions.current().expect("the action plays on");
        assert_eq!(Some(playing.instance), self.instance, "{frame}");
        let step = playing.time - previous.action_time.unwrap();
        let expected = if ticking {
            f64::from(TICK) * f64::from(RATE)
        } else {
            0.0
        };
        assert!(
            (step - expected).abs() < 1e-6,
            "{frame}: the action moved by {step} s, not {expected}"
        );

        // The sword is the same entity, in the right hand of the current skeleton, by its grip,
        // and the light is on it, all from the pose of this frame.
        let roles = world.get::<HumanJointRoles>(self.actor).unwrap();
        let hand = roles.get(JointRole::RightHand).unwrap();
        let socket = world.get::<HumanSocket>(self.sword).unwrap();
        assert_eq!(socket.joint(), Some(hand), "{frame}");
        assert!(now.joints.contains(&hand), "{frame}");
        let sword = global(app, self.sword);
        let off = [
            difference(&sword, &(global(app, hand) * self.grip)),
            difference(&global(app, self.light), &(sword * self.light_local)),
        ];
        assert!(off.iter().all(|off| *off < 1e-4), "{frame}: {off:?}");
        assert_eq!(
            world.get::<ChildOf>(self.light).unwrap().parent(),
            self.sword
        );

        // Clothes leave the collision unchanged, and the override of the host stays.
        assert_eq!(
            world.get::<HumanDimensions>(self.actor).copied(),
            self.dimensions,
            "{frame}"
        );
        assert_eq!(
            world.get::<HumanFittedDimensions>(self.actor).copied(),
            self.fitted,
            "{frame}"
        );
        assert!(world.get::<HumanDimensionsOverride>(self.actor).is_some());
        now
    }

    /// Frames of a host that advances the clock, with every check on every frame.
    fn run(&mut self, app: &mut App, frames: usize, mut last: Snapshot) -> Snapshot {
        for _ in 0..frames {
            last = self.step(app, true, &last);
        }
        last
    }

    /// Submit the request and run frames, with every check on every frame, until the generation
    /// is a new one. The frame of the install is the last one. Returns its snapshot.
    fn change(
        &mut self,
        app: &mut App,
        request: HumanRequest,
        ticking: bool,
        mut last: Snapshot,
    ) -> Snapshot {
        let before = last.generation;
        app.world_mut().entity_mut(self.actor).insert(request);
        let started = Instant::now();
        loop {
            let now = self.step(app, ticking, &last);
            let installed = now.generation != before;
            if installed {
                assert!(
                    now.joints.iter().all(|joint| !last.joints.contains(joint)),
                    "every joint is new"
                );
                for joint in &last.joints {
                    assert!(
                        app.world().get_entity(*joint).is_err(),
                        "the old joint is gone"
                    );
                }
            }
            last = now;
            if installed {
                return last;
            }
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "the change timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The marker events of the action `name`, in order, and how many of each the elapsed time
    /// of the action asks for. A marker at `time` of a loop of `duration` is crossed once for
    /// each `time + k * duration` before the time that the action has played.
    fn markers(&self, app: &App) -> Vec<(String, usize, usize)> {
        let world = app.world();
        let played = world
            .get::<HumanActions>(self.actor)
            .unwrap()
            .current()
            .unwrap()
            .time;
        let duration = f64::from(
            world
                .get::<HumanActionClips>(self.actor)
                .unwrap()
                .clip("attack")
                .unwrap()
                .duration,
        );
        let instance = self.instance.unwrap();
        let log = world.resource::<Log>();
        MARKERS
            .iter()
            .map(|(name, time)| {
                let time = f64::from(*time);
                let expected = if played > time {
                    ((played - time) / duration).ceil() as usize
                } else {
                    0
                };
                let delivered = log
                    .events
                    .iter()
                    .filter(|event| event.actor == self.actor && event.instance == instance)
                    .filter(|event| {
                        matches!(&event.kind, HumanAnimationEventKind::Marker { marker, .. } if **marker == **name)
                    })
                    .count();
                (name.to_string(), delivered, expected)
            })
            .collect()
    }

    /// Nothing but markers of the play has ended or been cancelled.
    fn assert_still_playing(&self, app: &App) {
        let instance = self.instance.unwrap();
        let log = app.world().resource::<Log>();
        assert!(!log.events.iter().any(|event| event.actor == self.actor
            && event.instance == instance
            && matches!(
                event.kind,
                HumanAnimationEventKind::Completed { .. }
                    | HumanAnimationEventKind::Cancelled { .. }
            )));
        // Each event of the actor comes once: the ticks of its markers never go back.
        let ticks: Vec<u64> = log
            .events
            .iter()
            .filter(|event| event.actor == self.actor && event.instance == instance)
            .map(|event| event.tick)
            .collect();
        assert!(ticks.windows(2).all(|pair| pair[0] <= pair[1]), "{ticks:?}");
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn changing_a_shirt_during_a_walk_keeps_the_sword_and_the_stride() {
    let started = Instant::now();
    let mut app = test_app();
    let mut scene = Scene::spawn(&mut app, Shirt::Worn);
    scene.start(&mut app);
    let prepared_at = started.elapsed();
    let first = generation(&app, scene.actor);
    let last = scene.snapshot(&app);

    // The shirt comes off. The clock of the host stands while the build runs and the install
    // happens, so that the install frame shows what the new joints are given: the actor is in
    // the middle of its stride, a long way from the pose of the build, and the new joints show
    // that stride, bit for bit.
    let last = scene.change(&mut app, request(WALK, Shirt::Off), false, last);
    assert_eq!(last.generation, first + 1);
    let build_pose = {
        let commits = app.world().resource::<Commits>();
        let install = commits.installs.last().unwrap();
        assert_eq!(install.generation, last.generation);
        install.build_pose.clone()
    };
    let restart = largest_turn(&last.rotations, &build_pose).0;
    assert!(
        restart > WALK_BOUND,
        "a restart of the walk would turn a joint by {restart} rad"
    );
    // Then the walk goes on, a tick in each frame, over the new joints.
    let last = scene.run(&mut app, 30, last);
    eprintln!("shirt off: a restart would turn a joint by {restart:.3} rad");

    // The tint of the shirt changes, with the clock of the host running through the install.
    let last = scene.change(&mut app, request(WALK, Shirt::Tinted), true, last);
    assert_eq!(last.generation, first + 2);
    let last = scene.run(&mut app, 60, last);
    eprintln!(
        "largest turn of a joint in a frame of the walk: {:.3} rad; bound {WALK_BOUND}",
        scene.largest
    );

    // Every install bound the sword before the old joints went: no socket named a dead joint.
    let commits = app.world().resource::<Commits>();
    assert!(commits.violations.is_empty(), "{:?}", commits.violations);
    assert_eq!(commits.checked, 3, "three installs, one socket");
    assert_eq!(commits.installs.len(), 3);
    assert!(
        commits
            .installs
            .iter()
            .all(|install| install.dimensions == scene.dimensions)
    );

    // The clips of the new generation arrive, and the walk does not notice.
    wait(&mut app, &[scene.actor], Some("attack"));
    let last = scene.run(&mut app, 5, last);
    assert_eq!(
        app.world()
            .get::<HumanMotionClips>(scene.actor)
            .unwrap()
            .generation,
        last.generation
    );

    // One play of the action ran through all of it, and each marker came once for each time that
    // the action passed it.
    let actions = app.world().get::<HumanActions>(scene.actor).unwrap();
    assert_eq!(actions.last_instance(), scene.instance);
    let markers = scene.markers(&app);
    let crossings: usize = markers.iter().map(|(_, delivered, _)| delivered).sum();
    for (name, delivered, expected) in &markers {
        eprintln!("marker {name}: {delivered} delivered, {expected} expected");
        assert_eq!(delivered, expected, "marker {name}");
    }
    assert!(crossings >= 3, "{markers:?}");
    scene.assert_still_playing(&app);

    // What the host sees of each rig.
    let active = app.world().get::<HumanActive>(scene.actor).unwrap();
    assert_eq!(active.rig_change, HumanRigChange::Compatible);
    let log = app.world().resource::<Log>();
    assert!(log.failed.is_empty());
    assert_eq!(
        log.ready
            .iter()
            .map(|ready| ready.generation)
            .collect::<Vec<_>>(),
        vec![first, first + 1, first + 2]
    );
    eprintln!(
        "prepared after {prepared_at:?}, all after {:?}",
        started.elapsed()
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn a_change_that_cannot_be_built_keeps_the_last_valid_outfit() {
    let started = Instant::now();
    let mut app = test_app();
    let mut scene = Scene::spawn(&mut app, Shirt::Worn);
    scene.start(&mut app);
    let first = generation(&app, scene.actor);
    let before = {
        let world = app.world();
        (
            world.get::<HumanSkeleton>(scene.actor).unwrap().clone(),
            world.get::<HumanInspection>(scene.actor).unwrap().clone(),
            world.get::<HumanJointRoles>(scene.actor).unwrap().clone(),
        )
    };
    let mut last = scene.snapshot(&app);

    // A garment that the wardrobe does not have. The request is valid, and the build fails.
    app.world_mut()
        .entity_mut(scene.actor)
        .insert(request(WALK, Shirt::Cape));
    let waited = Instant::now();
    while app.world().resource::<Log>().failed.is_empty() {
        last = scene.step(&mut app, true, &last);
        assert!(
            waited.elapsed() < Duration::from_secs(120),
            "the build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let last = scene.run(&mut app, 30, last);
    let log = app.world().resource::<Log>();
    assert_eq!(log.failed.len(), 1, "one report");
    let failed = &log.failed[0];
    assert_eq!(failed.entity, scene.actor);
    assert!(failed.previous_generation_active);
    eprintln!("failed: {}", failed.error);
    assert!(log.ready.iter().all(|ready| ready.generation == first));

    // The last valid outfit is all there: the generation, the joints, the inspection, the roles
    // and the sword, and the state says why the request did not come in. The game layer did not
    // stop: every frame of the failure passed the checks of the walk, the action and the sword.
    let world = app.world();
    assert_eq!(generation(&app, scene.actor), first);
    assert!(matches!(
        world.get::<HumanBuildState>(scene.actor),
        Some(HumanBuildState::Failed(_))
    ));
    assert_eq!(
        world
            .get::<HumanDiagnostics>(scene.actor)
            .unwrap()
            .errors
            .len(),
        1
    );
    let skeleton = world.get::<HumanSkeleton>(scene.actor).unwrap();
    assert_eq!(skeleton.joints, before.0.joints);
    assert!(
        skeleton
            .joints
            .iter()
            .all(|joint| world.get_entity(*joint).is_ok())
    );
    assert!(Arc::ptr_eq(
        &world.get::<HumanInspection>(scene.actor).unwrap().generated,
        &before.1.generated
    ));
    let roles = world.get::<HumanJointRoles>(scene.actor).unwrap();
    assert_eq!(
        roles.get(JointRole::RightHand),
        before.2.get(JointRole::RightHand)
    );
    assert_eq!(
        world.get::<HumanSocket>(scene.sword).unwrap().binding(),
        HumanSocketBinding::Bound {
            joint: roles.get(JointRole::RightHand).unwrap(),
            generation: first
        }
    );
    assert_eq!(
        world.get::<HumanActive>(scene.actor).unwrap().rig_change,
        HumanRigChange::Initial
    );
    assert!(world.resource::<Commits>().violations.is_empty());

    // A valid change succeeds. The failed build took a generation number of its own, and a
    // number is never used again, so the new generation is two after the one that was shown.
    let last = scene.change(&mut app, request(WALK, Shirt::Off), true, last);
    assert_eq!(last.generation, first + 2);
    let _ = scene.run(&mut app, 30, last);
    let world = app.world();
    assert!(matches!(
        world.get::<HumanBuildState>(scene.actor),
        Some(HumanBuildState::Ready)
    ));
    assert!(
        world
            .get::<HumanDiagnostics>(scene.actor)
            .unwrap()
            .errors
            .is_empty()
    );
    assert_eq!(
        world.get::<HumanActive>(scene.actor).unwrap().rig_change,
        HumanRigChange::Compatible
    );
    let log = world.resource::<Log>();
    assert_eq!(log.failed.len(), 1);
    assert_eq!(log.ready.last().unwrap().generation, first + 2);
    let commits = world.resource::<Commits>();
    assert!(commits.violations.is_empty(), "{:?}", commits.violations);
    for (name, delivered, expected) in scene.markers(&app) {
        assert_eq!(delivered, expected, "marker {name}");
    }
    scene.assert_still_playing(&app);
    eprintln!("all after {:?}", started.elapsed());
}

/// The offset of the root of the clip that is playing: how far the offset of the root motion
/// is from the start of the playback.
fn motion(app: &App, root: Entity) -> HumanRootMotion {
    *app.world().get::<HumanRootMotion>(root).unwrap()
}

fn animation_time(app: &App, root: Entity) -> f32 {
    app.world()
        .get::<HumanAnimation>(root)
        .unwrap()
        .playback
        .time
}

/// The time `after` from `before` for a loop of `duration` seconds that moved by `moved`.
fn time_error(before: f32, after: f32, moved: f32, duration: f32) -> f32 {
    let error = (after - before - moved).rem_euclid(duration);
    error.min(duration - error)
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn a_plain_actor_keeps_its_clip_time_through_an_outfit_change() {
    let started = Instant::now();
    let mut app = test_app();
    let root = app
        .world_mut()
        .spawn(request(WALK_ROOT_MOTION, Shirt::Worn))
        .id();
    while !built(&app, root) {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let first = generation(&app, root);
    assert_eq!(
        app.world().get::<HumanActive>(root).unwrap().rig_change,
        HumanRigChange::Initial
    );
    let duration = app
        .world()
        .get::<HumanAnimation>(root)
        .unwrap()
        .clip
        .duration;
    // The host changed the speed while the actor played. The recipe says 1.
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .set_speed(1.5);
    let moved = TICK * 1.5;
    for _ in 0..(1.7 * duration / moved) as usize {
        app.update();
    }
    let walked = motion(&app, root).delta.translation.length();
    assert!(walked > 1.2, "the actor walked {walked} m");
    let tick = motion(&app, root).step.translation.length();
    assert!(tick > 0.005, "{tick}");

    app.world_mut()
        .entity_mut(root)
        .insert(request(WALK_ROOT_MOTION, Shirt::Off));
    let mut time = animation_time(&app, root);
    let mut longest = 0.0f32;
    let mut installed = false;
    let mut frames = 0;
    while !installed || frames < 40 {
        app.update();
        let now = animation_time(&app, root);
        // The clip time moves by one frame at the speed of the host, in every frame, so the
        // install frame restarts nothing. A new playback from the recipe would be at 0 + 1/60.
        let error = time_error(time, now, moved, duration);
        assert!(error < 1e-4, "time {time} to {now}, {moved} expected");
        let step = motion(&app, root).step.translation.length();
        longest = longest.max(step);
        if !installed && generation(&app, root) != first {
            installed = true;
            // The offset starts again at the time that the clip had: a step, no jump.
            let fresh = motion(&app, root);
            assert!(fresh.delta.translation.length() < 3.0 * tick, "{fresh:?}");
            assert!(fresh.step.translation.length() < 3.0 * tick, "{fresh:?}");
            assert_eq!(
                app.world().get::<HumanActive>(root).unwrap().rig_change,
                HumanRigChange::Compatible
            );
            let animation = app.world().get::<HumanAnimation>(root).unwrap();
            assert_eq!(animation.playback.speed, 1.5, "the speed of the host stays");
            assert!(!animation.playback.paused);
        }
        frames += usize::from(installed);
        time = now;
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the rebuild timed out"
        );
        if !installed {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(
        longest < 3.0 * tick,
        "a step of {longest} m, a tick is {tick} m"
    );
    let after = motion(&app, root).delta.translation.length();
    assert!(
        after > 20.0 * tick && after < 45.0 * 1.5 * tick,
        "{after} m after about 40 ticks of {tick} m"
    );
    eprintln!(
        "the clip time went on through the install; the offset was {walked:.2} m and restarted; \
         longest step {longest:.4} m, tick {tick:.4} m; all after {:?}",
        started.elapsed()
    );
}

/// The turn in radians that the host adds to the chest and the right arm of its pose.
const HOST_TURN: f32 = 0.5;

/// The pose of the host in a frame: the pose of the `twin`, an actor of the game layer that the
/// host never touches, with the chest and the right arm turned, by a little more or less in each frame, so
/// that each frame differs from the one before and from the clips. It stands for an animation
/// graph of the game that plays the same walk with an override.
fn host_pose(twin: &[Transform], frame: u32) -> Vec<Transform> {
    let mut pose = twin.to_vec();
    for name in ["upperarm_r", "spine_03"] {
        let joint = human_core::rig::UAL1_JOINT_NAMES
            .iter()
            .position(|n| *n == name)
            .unwrap();
        pose[joint].rotation *=
            Quat::from_rotation_x(HOST_TURN + 0.05 * (0.1 * frame as f32).sin());
    }
    pose
}

/// What the host wrote to the joints of each actor in the last frame.
#[derive(Resource, Default)]
struct Written {
    frame: u32,
    twin: Option<Entity>,
    poses: Vec<HostPose>,
}

struct HostPose {
    root: Entity,
    joints: Vec<Entity>,
    pose: Vec<Transform>,
}

/// The host: while it owns the pose of an actor, it writes the canonical joints of the skeleton
/// that the actor has now, as an animation graph of the game would, in `Corrections`.
fn host_writes(
    mut written: ResMut<Written>,
    actors: Query<(Entity, &HumanSkeleton), With<HumanHostPose>>,
    skeletons: Query<&HumanSkeleton, Without<HumanHostPose>>,
    mut transforms: Query<&mut Transform>,
) {
    written.frame += 1;
    let frame = written.frame;
    let before = std::mem::take(&mut written.poses);
    let Some(twin) = written.twin.and_then(|twin| skeletons.get(twin).ok()) else {
        return;
    };
    let twin: Vec<Transform> = twin.joints[..UAL1_JOINT_COUNT]
        .iter()
        .map(|joint| *transforms.get(*joint).unwrap())
        .collect();
    for (root, skeleton) in &actors {
        let joints = skeleton.joints[..UAL1_JOINT_COUNT].to_vec();
        // Nothing but the host moves a joint of its pose: no clip, no game layer, and no clothes that
        // would push an arm out.
        let last = before
            .iter()
            .find(|last| last.root == root && last.joints == joints);
        for (joint, pose) in last.iter().flat_map(|last| joints.iter().zip(&last.pose)) {
            assert_eq!(transforms.get(*joint).unwrap(), pose);
        }
        let pose = host_pose(&twin, frame);
        for (joint, transform) in joints.iter().zip(&pose) {
            *transforms.get_mut(*joint).unwrap() = *transform;
        }
        written.poses.push(HostPose { root, joints, pose });
    }
}

fn written(app: &App, root: Entity) -> Option<Vec<Transform>> {
    app.world()
        .resource::<Written>()
        .poses
        .iter()
        .find(|own| own.root == root)
        .map(|own| own.pose.clone())
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn a_host_that_owns_the_pose_through_a_rebuild_writes_the_new_joints_and_gives_it_back() {
    let started = Instant::now();
    let mut app = test_app();
    app.init_resource::<Written>().add_systems(
        PostUpdate,
        host_writes.in_set(HumanPlaybackSet::Corrections),
    );
    // A game actor and a plain actor, with the same outfit, and a twin of the game actor that the
    // host never touches. The plain one plays the walk through `HumanAnimation`.
    let [game, twin] = [(); 2].map(|_| {
        app.world_mut()
            .spawn((
                request(WALK, Shirt::Worn),
                HumanCharacter::player(),
                HumanClock::manual(),
                HumanMotionSet::people(),
                walking(0.0),
            ))
            .id()
    });
    let plain = app.world_mut().spawn(request(WALK, Shirt::Worn)).id();
    app.world_mut().resource_mut::<Written>().twin = Some(twin);
    while !(built(&app, game)
        && prepared(&app, game, None)
        && built(&app, twin)
        && prepared(&app, twin, None)
        && built(&app, plain))
    {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().resource::<Log>().failed.is_empty());
    let speed = app
        .world()
        .get::<HumanMotionClips>(game)
        .unwrap()
        .speed(LocomotionRole::Walk)
        .unwrap();
    for root in [game, twin] {
        *app.world_mut().get_mut::<HumanMotion>(root).unwrap() = walking(speed);
    }
    app.world_mut().resource_mut::<Ticking>().0 = true;
    for _ in 0..40 {
        app.update();
    }
    let first = [game, plain].map(|root| generation(&app, root));

    // The host takes both. Its pose is bit for bit in the joints in every frame, also in the
    // frame that installs the new joints. The game layer runs on under it, and the plain clip
    // stands.
    for root in [game, plain] {
        app.world_mut().entity_mut(root).insert(HumanHostPose);
    }
    for _ in 0..5 {
        app.update();
    }
    let time = animation_time(&app, plain);
    let mut phase = app.world().get::<HumanClock>(game).unwrap().phase();
    for root in [game, plain] {
        app.world_mut()
            .entity_mut(root)
            .insert(request(WALK, Shirt::Off));
    }
    let mut installed = [false; 2];
    let waited = Instant::now();
    let mut extra = 0;
    while installed.iter().any(|installed| !installed) || extra < 20 {
        app.update();
        for (index, root) in [game, plain].into_iter().enumerate() {
            let pose = written(&app, root).expect("the host owns the pose");
            assert_eq!(
                local_pose(&app, root),
                pose,
                "the joints of actor {index} in generation {}",
                generation(&app, root)
            );
            installed[index] |= generation(&app, root) != first[index];
        }
        let now = app.world().get::<HumanClock>(game).unwrap().phase();
        assert!((now - phase).rem_euclid(1.0) > 0.005, "the phase runs on");
        assert_eq!(now, app.world().get::<HumanClock>(twin).unwrap().phase());
        phase = now;
        assert_eq!(
            animation_time(&app, plain),
            time,
            "the clip stands under the host"
        );
        assert!(motion(&app, plain).step.is_identity());
        extra += usize::from(installed.iter().all(|installed| *installed));
        assert!(
            waited.elapsed() < Duration::from_secs(120),
            "the rebuild timed out"
        );
        if installed.iter().any(|installed| !installed) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    for root in [game, plain] {
        let world = app.world();
        assert!(
            world.get::<HumanHostPose>(root).is_some(),
            "the component stays"
        );
        let active = world.get::<HumanActive>(root).unwrap();
        assert_eq!(active.rig_change, HumanRigChange::Compatible);
    }
    assert!(
        app.world()
            .get::<HumanMotionPlayback>(game)
            .unwrap()
            .current()
            .is_some()
    );

    // The host gives both back. The plain clip shows the pose of its time in the same frame and
    // goes on from that time. The game actor fades from the last pose of the host over the new
    // joints, in steps below the bound of the walk, where a cut would turn a joint by more.
    let host_last = rotations(&app, game);
    let twin_last = rotations(&app, twin);
    for root in [game, plain] {
        app.world_mut().entity_mut(root).remove::<HumanHostPose>();
    }
    let mut previous = [game, twin].map(|root| rotations(&app, root));
    let mut largest = 0.0f32;
    for frame in 0..20 {
        app.update();
        if frame == 0 {
            let animation = app.world().get::<HumanAnimation>(plain).unwrap();
            assert!((animation.playback.time - (time + TICK)).abs() < 1e-4);
            let clip = animation.clip.sample(animation.playback.time).local;
            for (joint, expected) in local_pose(&app, plain).iter().zip(&clip) {
                let expected = Transform::from_matrix(expected.matrix());
                assert!(joint.translation.distance(expected.translation) < 1e-4);
                assert!(apart(joint.rotation, expected.rotation) < 1e-4);
            }
            assert!(
                app.world()
                    .get::<HumanMotionPlayback>(game)
                    .unwrap()
                    .returning()
            );
        }
        let now = [game, twin].map(|root| rotations(&app, root));
        let (turn, joint) = largest_turn(&previous[0], &now[0]);
        assert!(
            turn < WALK_BOUND,
            "return frame {frame}: joint {joint} turned {turn} rad"
        );
        largest = largest.max(turn);
        previous = now;
    }
    assert!(
        !app.world()
            .get::<HumanMotionPlayback>(game)
            .unwrap()
            .fading()
    );
    // The pose of the actor is the pose of the game layer again, bit for bit, as on the twin. Only
    // the arms can differ: they keep out of the clothes, and the twin still wears its shirt.
    let arm = |joint: usize| {
        ["upperarm", "lowerarm", "hand"]
            .iter()
            .any(|name| human_core::rig::UAL1_JOINT_NAMES[joint].starts_with(name))
    };
    let [own, other] = [game, twin].map(|root| local_pose(&app, root));
    for (joint, (own, other)) in own.iter().zip(&other).enumerate() {
        assert!(
            own == other || arm(joint),
            "joint {joint}: {own:?} {other:?}"
        );
    }
    // Without the shirt the twin has the same arms too.
    let worn = generation(&app, twin);
    app.world_mut()
        .entity_mut(twin)
        .insert(request(WALK, Shirt::Off));
    let waited = Instant::now();
    while generation(&app, twin) == worn {
        app.update();
        assert!(
            waited.elapsed() < Duration::from_secs(120),
            "the rebuild timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    app.update();
    assert_eq!(local_pose(&app, game), local_pose(&app, twin));
    // A cut would turn the joints that the host turned by the turn of the host at once.
    let cut = largest_turn(&host_last, &twin_last).0;
    assert!(cut > WALK_BOUND, "a cut would turn a joint by {cut} rad");
    eprintln!(
        "the return turned a joint by at most {largest:.3} rad in a frame; a cut would turn \
         {cut:.3} rad; all after {:?}",
        started.elapsed()
    );
}

//! The order of the pose in one frame and the ownership of the pose, on the real hm08 and UAL
//! packages. A walking actor reaches a moving target with its right hand in
//! `HumanPlaybackSet::Ik`, and the item in that hand and the light on the item follow in the
//! same frame. A host takes the pose of a walking actor that plays an action over and gives it
//! back, next to a twin that it never touches. With `render`, a correction of a joint reaches
//! the CPU-skinned body in the same update. The game checks run with and without the `render`
//! feature; their recipes skin on the GPU, so the many updates stay cheap.
use bevy::{
    asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy, transform::helper::TransformHelper,
};
use bevy_human::{
    HumanAction, HumanActionClips, HumanActionSet, HumanActions, HumanAnimationEvent,
    HumanAnimationEventKind, HumanBuildState, HumanCharacter, HumanClock, HumanDiagnostics,
    HumanFailed, HumanGameDriven, HumanGamePlugin, HumanHostPose, HumanJointRoles, HumanMotion,
    HumanMotionClips, HumanMotionPlayback, HumanMotionSet, HumanPackageRegistry, HumanPlaybackSet,
    HumanPlugin, HumanRecipe, HumanRequest, HumanSkeleton, HumanSocket, JointRole, LocomotionRole,
};
use human_core::rig::{UAL1_JOINT_COUNT, UAL1_JOINT_NAMES};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WALK: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const TICK: f32 = 1.0 / 60.0;
/// The largest turn in radians of any canonical joint from one frame of 1/60 s to the next while
/// the actor walks, as in `game_blend.rs`.
const WALK_BOUND: f32 = 0.35;
/// The turn that the pose of the host adds to joints of the upper body, in radians.
const HOST_TURN: f32 = 0.7;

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

/// The walking recipe, with GPU skinning when `gpu4`.
fn request(gpu4: bool) -> HumanRequest {
    let mut recipe: serde_json::Value = serde_json::from_str(WALK).unwrap();
    assert_eq!(recipe["rig"]["skinning"], "cpu_full");
    if gpu4 {
        recipe["rig"]["skinning"] = serde_json::json!("gpu4");
    }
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

/// Whether the game layer drives the root with the clips of its current skeleton, and the
/// action `name`, if any, is ready.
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

/// Updates until every root is ready and the game layer drives it.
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

fn walking(speed: f32) -> HumanMotion {
    HumanMotion {
        velocity: Vec3::new(0.0, 0.0, speed),
        grounded: true,
        ..HumanMotion::default()
    }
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

/// The host moves the actor: its own controller integrates the intent into the root.
fn move_roots(time: Res<Time>, mut roots: Query<(&HumanMotion, &mut Transform)>) {
    for (motion, mut transform) in &mut roots {
        transform.translation +=
            Vec3::new(motion.velocity.x, 0.0, motion.velocity.z) * time.delta_secs();
    }
}

/// The target of the right hand of an actor: a point in front of its chest that circles.
#[derive(Component)]
struct Target(Entity);

fn move_targets(
    time: Res<Time>,
    roots: Query<&Transform, Without<Target>>,
    mut targets: Query<(&Target, &mut Transform)>,
) {
    let angle = time.elapsed_secs() * 3.0;
    for (target, mut transform) in &mut targets {
        let root = roots.get(target.0).unwrap();
        let reach = Vec3::new(-0.25 + 0.1 * angle.cos(), 1.15 + 0.1 * angle.sin(), 0.3);
        transform.translation = root.translation + root.rotation * reach;
    }
}

/// The inverse kinematics of the test: the right hand is put on its target, with its rotation
/// kept. A plain write of the local translation from the world transform of the parent is enough
/// here; the test is about the order, not about a solver.
fn reach(
    targets: Query<(Entity, &Target)>,
    actors: Query<&HumanJointRoles>,
    parents: Query<&ChildOf>,
    mut transforms: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (entity, target) in &targets {
        let Some(hand) = actors
            .get(target.0)
            .ok()
            .and_then(|roles| roles.get(JointRole::RightHand))
        else {
            continue;
        };
        let parent = parents.get(hand).unwrap().parent();
        let helper = transforms.p0();
        let goal = helper
            .compute_global_transform(entity)
            .unwrap()
            .translation();
        let local = helper
            .compute_global_transform(parent)
            .unwrap()
            .affine()
            .inverse()
            .transform_point3(goal);
        transforms.p1().get_mut(hand).unwrap().translation = local;
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_hand_target_its_item_and_its_light_follow_one_pose_in_one_frame() {
    let started = Instant::now();
    let mut app = test_app();
    app.add_systems(Update, (move_roots, move_targets).chain())
        .add_systems(PostUpdate, reach.in_set(HumanPlaybackSet::Ik));
    let walk_speed = 0.93;
    let actor = app
        .world_mut()
        .spawn((
            request(true),
            HumanCharacter::player(),
            HumanMotionSet::people(),
            walking(walk_speed),
        ))
        .id();
    let target = app
        .world_mut()
        .spawn((Target(actor), Transform::default()))
        .id();
    let grip = Transform::from_xyz(0.02, 0.08, 0.03)
        .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2));
    let item = app
        .world_mut()
        .spawn((HumanSocket::right_hand(actor, grip), ChildOf(actor)))
        .id();
    let light_local =
        Transform::from_xyz(0.0, 0.35, 0.05).with_rotation(Quat::from_rotation_z(0.4));
    let light = app.world_mut().spawn((light_local, ChildOf(item))).id();
    wait(&mut app, &[actor], None);
    let prepared_at = started.elapsed();

    let hand = app
        .world()
        .get::<HumanJointRoles>(actor)
        .unwrap()
        .get(JointRole::RightHand)
        .unwrap();
    let forearm = app.world().get::<ChildOf>(hand).unwrap().parent();
    let mut previous: Option<(Vec3, Transform)> = None;
    let mut worst = 0.0f32;
    for frame in 0..60 {
        app.update();
        let goal = app.world().get::<Transform>(target).unwrap().translation;
        let (hand_global, item_global, light_global) =
            (global(&app, hand), global(&app, item), global(&app, light));
        // The hand is on the target of this frame, the item is in the hand by its grip, and the
        // light is on the item, all from the pose of this frame.
        let off = [
            hand_global.translation().distance(goal),
            difference(&item_global, &(hand_global * grip)),
            difference(&light_global, &(item_global * light_local)),
        ];
        assert!(off.iter().all(|off| *off < 1e-4), "frame {frame}: {off:?}");
        worst = off.into_iter().fold(worst, f32::max);
        // The target moved, and the walk moved the forearm under the hand in the space of the
        // actor, since the frame before.
        let arm = global(&app, forearm).reparented_to(&global(&app, actor));
        if let Some((last_goal, last_arm)) = previous {
            assert!(goal.distance(last_goal) > 1e-3, "frame {frame}");
            let moved = arm.translation.distance(last_arm.translation)
                + 2.0
                    * (arm.rotation.conjugate() * last_arm.rotation)
                        .xyz()
                        .length();
            assert!(moved > 1e-4, "frame {frame}: {moved}");
        }
        previous = Some((goal, arm));
    }
    eprintln!(
        "largest difference {worst:e}; prepared after {prepared_at:?}, all after {:?}",
        started.elapsed()
    );
}

/// The rotations of the canonical joints.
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

/// The pose of the host: the pose that the twin showed, with the right arm and the chest turned
/// by [`HOST_TURN`]. It stands for an animation graph of the host that plays the same walk with an
/// override of its own.
fn host_pose(app: &App, twin: Entity) -> Vec<Transform> {
    let mut pose = local_pose(app, twin);
    for name in ["upperarm_r", "spine_03"] {
        let joint = UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap();
        pose[joint].rotation *= Quat::from_rotation_x(HOST_TURN);
    }
    pose
}

fn write(app: &mut App, root: Entity, pose: &[Transform]) {
    let joints = app
        .world()
        .get::<HumanSkeleton>(root)
        .unwrap()
        .joints
        .clone();
    for (joint, transform) in joints.iter().zip(pose) {
        *app.world_mut().get_mut::<Transform>(*joint).unwrap() = *transform;
    }
}

/// Whether the host advances the clocks of its actors, by one frame in each frame.
#[derive(Resource, Default)]
struct Ticking(bool);

fn tick_clocks(ticking: Res<Ticking>, mut clocks: Query<&mut HumanClock>) {
    if ticking.0 {
        for mut clock in &mut clocks {
            clock.advance(TICK);
        }
    }
}

/// The events of an actor, without the actor.
fn events(app: &App, actor: Entity) -> Vec<(u64, u64, HumanAnimationEventKind)> {
    app.world()
        .resource::<Log>()
        .events
        .iter()
        .filter(|event| event.actor == actor)
        .map(|event| (event.instance.0, event.tick, event.kind.clone()))
        .collect()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_host_takes_a_walking_pose_over_and_gives_it_back_within_the_bound() {
    let started = Instant::now();
    let mut app = test_app();
    app.init_resource::<Ticking>()
        .add_systems(Update, tick_clocks);
    let actions = HumanActionSet::new().with(
        // At half its pace the swing of the sword turns the joints by less than the walk bound.
        HumanAction::ual("attack", "Sword_Attack")
            .looped()
            .with_rate(0.5)
            .with_marker("hit", 0.4),
    );
    let [hosted, twin] = [(); 2].map(|_| {
        app.world_mut()
            .spawn((
                request(true),
                HumanCharacter::player(),
                HumanClock::manual(),
                HumanMotionSet::people(),
                actions.clone(),
                walking(0.0),
            ))
            .id()
    });
    // The two actors become ready in frames of their own. Their clocks start together after
    // that, so that the twin shows the pose that the other actor would show.
    wait(&mut app, &[hosted, twin], Some("attack"));
    app.world_mut().resource_mut::<Ticking>().0 = true;
    let prepared_at = started.elapsed();
    let walk_speed = app
        .world()
        .get::<HumanMotionClips>(hosted)
        .unwrap()
        .speed(LocomotionRole::Walk)
        .unwrap();
    for root in [hosted, twin] {
        *app.world_mut().get_mut::<HumanMotion>(root).unwrap() = walking(walk_speed);
    }
    for _ in 0..40 {
        app.update();
    }
    let instance = [hosted, twin].map(|root| {
        app.world_mut()
            .get_mut::<HumanActions>(root)
            .unwrap()
            .play("attack")
    });
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(local_pose(&app, hosted), local_pose(&app, twin));
    let before = events(&app, hosted).len();

    // The host owns the pose: the joints are what it wrote, bit for bit, while the clock, the
    // phase, the action and its events run on as on the twin.
    app.world_mut().entity_mut(hosted).insert(HumanHostPose);
    let mut largest_twin = 0.0f32;
    let mut last = rotations(&app, twin);
    let mut host = Vec::new();
    for frame in 0..90 {
        host = host_pose(&app, twin);
        write(&mut app, hosted, &host);
        let tick = app.world().get::<HumanClock>(hosted).unwrap().tick();
        app.update();
        assert_eq!(local_pose(&app, hosted), host, "frame {frame}");
        let clocks = [hosted, twin].map(|root| app.world().get::<HumanClock>(root).unwrap());
        assert_eq!(clocks[0].tick(), tick + 1);
        assert_eq!(clocks[0].phase(), clocks[1].phase());
        let now = rotations(&app, twin);
        largest_twin = largest_twin.max(largest_turn(&last, &now).0);
        last = now;
    }
    let during = events(&app, hosted)[before..].to_vec();
    let kinds = during.iter().map(|(_, _, kind)| kind).collect::<Vec<_>>();
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, HumanAnimationEventKind::Contact(_)))
    );
    assert!(during.iter().any(|(id, _, kind)| *id == instance[0].0
        && matches!(kind, HumanAnimationEventKind::Marker { marker, .. } if &**marker == "hit")));
    assert_eq!(events(&app, hosted), events(&app, twin));

    // The host gives the pose back. A cut would turn the joints by the override at once; the
    // fade turns them by less than the bound of the walk in every frame.
    app.world_mut().entity_mut(hosted).remove::<HumanHostPose>();
    let mut previous = host
        .iter()
        .map(|transform| transform.rotation)
        .collect::<Vec<_>>();
    let mut largest = (0.0f32, 0);
    let mut cut = 0.0f32;
    for frame in 0..20 {
        app.update();
        let (now, library) = (rotations(&app, hosted), rotations(&app, twin));
        if frame == 0 {
            cut = largest_turn(&previous, &library).0;
        }
        let turn = largest_turn(&previous, &now);
        assert!(
            turn.0 < WALK_BOUND,
            "return frame {frame}: joint {} turned {} rad",
            turn.1,
            turn.0
        );
        if turn.0 > largest.0 {
            largest = turn;
        }
        previous = now;
        let clocks = [hosted, twin].map(|root| app.world().get::<HumanClock>(root).unwrap());
        assert_eq!(clocks[0].phase(), clocks[1].phase());
    }
    assert!(
        !app.world()
            .get::<HumanMotionPlayback>(hosted)
            .unwrap()
            .fading()
    );
    assert_eq!(local_pose(&app, hosted), local_pose(&app, twin));
    let actions = app.world().get::<HumanActions>(hosted).unwrap();
    assert_eq!(actions.current().unwrap().instance, instance[0]);
    assert_eq!(events(&app, hosted), events(&app, twin));
    eprintln!(
        "the twin turned a joint by at most {largest_twin:.3} rad in a frame; the return by \
         {:.3} rad (joint {}); a cut would turn {cut:.3} rad",
        largest.0, largest.1
    );
    assert!(cut > WALK_BOUND);
    eprintln!(
        "prepared after {prepared_at:?}, all after {:?}",
        started.elapsed()
    );
}

/// Lifts the root joint of the marked actors by a metre while the flag is set.
#[cfg(feature = "render")]
#[derive(Resource, Default)]
struct Lift(bool);

#[cfg(feature = "render")]
fn lift(flag: Res<Lift>, actors: Query<&HumanSkeleton>, mut transforms: Query<&mut Transform>) {
    if !flag.0 {
        return;
    }
    for skeleton in &actors {
        transforms
            .get_mut(skeleton.joints[0])
            .unwrap()
            .translation
            .y += 1.0;
    }
}

#[cfg(feature = "render")]
fn body_positions(app: &mut App, root: Entity) -> Vec<Vec3> {
    use bevy::mesh::VertexAttributeValues;
    use bevy_human::{HumanCpuSkin, HumanOwned, HumanPart};
    let mut query = app
        .world_mut()
        .query_filtered::<(&HumanOwned, &HumanPart, &Mesh3d), With<HumanCpuSkin>>();
    let mesh = query
        .iter(app.world())
        .find(|(owned, part, _)| owned.root == root && **part == HumanPart::Body)
        .map(|(_, _, mesh)| mesh.0.clone())
        .unwrap();
    let meshes = app.world().resource::<Assets<Mesh>>();
    let Some(VertexAttributeValues::Float32x3(positions)) = meshes
        .get(&mesh)
        .unwrap()
        .attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing positions");
    };
    positions.iter().map(|p| Vec3::from_array(*p)).collect()
}

#[cfg(feature = "render")]
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_correction_reaches_the_cpu_skin_in_the_same_update() {
    let started = Instant::now();
    let mut app = test_app();
    app.init_resource::<Lift>()
        .add_systems(PostUpdate, lift.in_set(HumanPlaybackSet::Corrections));
    let root = app.world_mut().spawn(request(false)).id();
    while !built(&app, root) {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    app.world_mut()
        .get_mut::<bevy_human::HumanAnimation>(root)
        .unwrap()
        .set_paused(true);
    app.update();
    let rest = body_positions(&mut app, root);
    // One update with the correction: the skinned body is a metre higher in it.
    app.world_mut().resource_mut::<Lift>().0 = true;
    app.update();
    let lifted = body_positions(&mut app, root);
    let off = lifted
        .iter()
        .zip(&rest)
        .map(|(lifted, rest)| (*lifted - *rest - Vec3::Y).length())
        .fold(0.0f32, f32::max);
    assert!(off < 1e-3, "{off}");
    // One update without it: the body is back.
    app.world_mut().resource_mut::<Lift>().0 = false;
    app.update();
    let back = body_positions(&mut app, root);
    let off = back
        .iter()
        .zip(&rest)
        .map(|(back, rest)| back.distance(*rest))
        .fold(0.0f32, f32::max);
    assert!(off < 1e-4, "{off}");
    eprintln!("all after {:?}", started.elapsed());
}

//! The latest request of a root wins: a replaced, removed or despawned request leaves no late
//! result behind, a failed request waits for the host, and the host can submit it again.
//! These checks run with and without the `render` feature.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanActive, HumanBuildState, HumanDiagnostics, HumanFailed, HumanOwned, HumanPackageRegistry,
    HumanPlugin, HumanReady, HumanRecipe, HumanRecipeAsset, HumanRequest, HumanSet, HumanSkeleton,
    human_core::ErrorCode,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const ROOT_MOTION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/ual-walk-root-motion.human.json"
);
const DRESSED_WALK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/dressed-walk.human.json"
);
const MISSING_ONE: &str = r#"{"format":"bevy-human","packages":[{"id":"missing.one","revision":"absent"}],"model":"missing.one/models/hm08"}"#;
const MISSING_TWO: &str = r#"{"format":"bevy-human","packages":[{"id":"missing.two","revision":"absent"}],"model":"missing.two/models/hm08"}"#;
const TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Resource, Default)]
struct Log {
    ready: Vec<HumanReady>,
    failed: Vec<HumanFailed>,
}

impl Log {
    /// The generations that were reported ready for the root, in order.
    fn ready_for(&self, root: Entity) -> Vec<u64> {
        self.ready
            .iter()
            .filter(|message| message.entity == root)
            .map(|message| message.generation)
            .collect()
    }

    fn failed_for(&self, root: Entity) -> usize {
        self.failed
            .iter()
            .filter(|message| message.entity == root)
            .count()
    }
}

fn record(
    mut log: ResMut<Log>,
    mut ready: MessageReader<HumanReady>,
    mut failed: MessageReader<HumanFailed>,
) {
    log.ready.extend(ready.read().copied());
    log.failed.extend(failed.read().cloned());
}

fn manifest(package: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"))
        .join(package)
        .join("manifest.human.pack.json")
}

/// The real packages. Without the wardrobe, a dressed recipe cannot be built.
fn real_registry(with_wardrobe: bool) -> HumanPackageRegistry {
    let mut manifests = vec![
        manifest("human.core/hm08-v1"),
        manifest("human.motion/people-v1"),
        manifest("ual.core/desktop-ual1-v3"),
    ];
    if with_wardrobe {
        manifests.push(manifest("human.wardrobe/generated-hm08-v3"));
    }
    HumanPackageRegistry::from_manifests(manifests).unwrap()
}

fn empty_registry() -> HumanPackageRegistry {
    HumanPackageRegistry::from_manifests(Vec::<PathBuf>::new()).unwrap()
}

fn app(assets: Option<&Path>, registry: Option<HumanPackageRegistry>) -> App {
    let mut plugin = AssetPlugin {
        // The preview enables the file watcher of Bevy. In a build of the whole workspace it
        // would load a changed file again without a request.
        watch_for_changes_override: Some(false),
        ..default()
    };
    if let Some(assets) = assets {
        plugin.file_path = assets.display().to_string();
    }
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        plugin,
        HumanPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )))
    .init_resource::<Log>()
    .add_systems(Last, record);
    if let Some(registry) = registry {
        app.insert_resource(registry);
    }
    app
}

fn real_app() -> App {
    app(None, Some(real_registry(true)))
}

fn json(path: &str) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn request(text: &str) -> HumanRequest {
    HumanRequest::from_recipe(HumanRecipe::from_json(text).unwrap().into_recipe())
}

/// The same recipe with another body weight, so another human.
fn heavier(text: &str) -> HumanRequest {
    let mut recipe = HumanRecipe::from_json(text).unwrap().into_recipe();
    recipe.body.weight = 0.95;
    HumanRequest::from_recipe(recipe)
}

/// A request for an asset that never starts to load.
fn unloaded(app: &App) -> HumanRequest {
    let handle = app
        .world()
        .resource::<Assets<HumanRecipeAsset>>()
        .reserve_handle();
    HumanRequest::from_asset(handle)
}

fn wait_until(app: &mut App, what: &str, done: impl Fn(&World) -> bool) {
    let started = Instant::now();
    loop {
        app.update();
        if done(app.world()) {
            return;
        }
        assert!(started.elapsed() < TIMEOUT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn updates(app: &mut App, count: usize) {
    for _ in 0..count {
        app.update();
    }
}

fn state(world: &World, root: Entity) -> Option<&HumanBuildState> {
    world.get::<HumanBuildState>(root)
}

fn in_flight(world: &World, root: Entity) -> usize {
    world
        .get::<HumanDiagnostics>(root)
        .map_or(0, |diagnostics| diagnostics.in_flight)
}

fn is_ready(world: &World, root: Entity) -> bool {
    matches!(state(world, root), Some(HumanBuildState::Ready)) && in_flight(world, root) == 0
}

fn is_failed(world: &World, root: Entity) -> bool {
    matches!(state(world, root), Some(HumanBuildState::Failed(_))) && in_flight(world, root) == 0
}

/// The root builds, so a later change of the request meets a build in progress.
fn assert_building(app: &App, root: Entity) {
    assert!(
        matches!(state(app.world(), root), Some(HumanBuildState::Building)),
        "expected Building, got {:?}",
        state(app.world(), root)
    );
    assert!(in_flight(app.world(), root) >= 1);
}

fn owned_count(app: &mut App, root: Entity) -> usize {
    let mut query = app.world_mut().query::<&HumanOwned>();
    query
        .iter(app.world())
        .filter(|owned| owned.root == root)
        .count()
}

fn assert_nothing_installed(app: &mut App, root: Entity) {
    assert!(app.world().get::<HumanActive>(root).is_none());
    assert!(app.world().get::<HumanSkeleton>(root).is_none());
    assert_eq!(owned_count(app, root), 0);
    let log = app.world().resource::<Log>();
    assert!(log.ready_for(root).is_empty());
    assert_eq!(log.failed_for(root), 0);
}

/// Build the request on a new root and wait until it is installed.
fn spawn_ready(app: &mut App, request: HumanRequest) -> Entity {
    let root = app.world_mut().spawn(request).id();
    wait_until(app, "the first human", |world| is_ready(world, root));
    updates(app, 3);
    assert_eq!(app.world().resource::<Log>().ready_for(root), [1]);
    root
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn removing_the_request_of_a_building_root_installs_nothing() {
    let mut app = real_app();
    let text = json(ROOT_MOTION);
    let kept = app.world_mut().spawn(request(&text)).id();
    let removed = app.world_mut().spawn(request(&text)).id();
    app.update();
    assert_building(&app, kept);
    assert_building(&app, removed);

    app.world_mut().entity_mut(removed).remove::<HumanRequest>();
    wait_until(&mut app, "the kept root and the removed task", |world| {
        is_ready(world, kept) && in_flight(world, removed) == 0
    });
    updates(&mut app, 5);

    assert!(matches!(
        state(app.world(), removed),
        Some(HumanBuildState::Pending)
    ));
    assert_nothing_installed(&mut app, removed);
    assert!(app.world().get_entity(removed).is_ok());
    assert!(is_ready(app.world(), kept));
    let log = app.world().resource::<Log>();
    assert_eq!(log.ready_for(kept), [1]);
    assert!(log.failed.is_empty());
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_unloaded_asset_replaces_a_build_before_any_human_exists() {
    let mut app = real_app();
    let root = app.world_mut().spawn(request(&json(ROOT_MOTION))).id();
    app.update();
    assert_building(&app, root);

    let asset = unloaded(&app);
    app.world_mut().entity_mut(root).insert(asset);
    app.update();
    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Loading)
    ));
    wait_until(&mut app, "the replaced task", |world| {
        in_flight(world, root) == 0
    });
    updates(&mut app, 5);

    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Loading)
    ));
    assert_nothing_installed(&mut app, root);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn an_unloaded_asset_replaces_a_build_and_keeps_the_installed_human() {
    let mut app = real_app();
    let text = json(ROOT_MOTION);
    let root = spawn_ready(&mut app, request(&text));
    let installed = app.world().get::<HumanActive>(root).unwrap().clone();
    assert_eq!(installed.generation, 1);

    app.world_mut().entity_mut(root).insert(heavier(&text));
    app.update();
    assert_building(&app, root);
    let asset = unloaded(&app);
    app.world_mut().entity_mut(root).insert(asset);
    app.update();
    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Loading)
    ));
    wait_until(&mut app, "the replaced task", |world| {
        in_flight(world, root) == 0
    });
    updates(&mut app, 5);

    let active = app.world().get::<HumanActive>(root).unwrap();
    assert_eq!(active.generation, 1);
    assert_eq!(active.position_digest, installed.position_digest);
    assert_eq!(
        app.world().get::<HumanSkeleton>(root).unwrap().generation,
        1
    );
    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Loading)
    ));
    let log = app.world().resource::<Log>();
    assert_eq!(log.ready_for(root), [1]);
    assert_eq!(log.failed_for(root), 0);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn the_installed_request_put_back_cancels_the_build() {
    let mut app = real_app();
    let text = json(ROOT_MOTION);
    let root = spawn_ready(&mut app, request(&text));
    let installed = app.world().get::<HumanActive>(root).unwrap().clone();

    app.world_mut().entity_mut(root).insert(heavier(&text));
    app.update();
    assert_building(&app, root);
    app.world_mut().entity_mut(root).insert(request(&text));
    app.update();
    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Ready)
    ));
    wait_until(&mut app, "the cancelled task", |world| {
        in_flight(world, root) == 0
    });
    updates(&mut app, 5);

    let active = app.world().get::<HumanActive>(root).unwrap();
    assert_eq!(active.generation, 1);
    assert_eq!(active.position_digest, installed.position_digest);
    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Ready)
    ));
    let log = app.world().resource::<Log>();
    assert_eq!(log.ready.len(), 1);
    assert!(log.failed.is_empty());
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn removing_the_request_keeps_the_installed_human() {
    let mut app = real_app();
    let text = json(ROOT_MOTION);
    let root = spawn_ready(&mut app, request(&text));
    let installed = app.world().get::<HumanActive>(root).unwrap().clone();
    let skeleton = app
        .world()
        .get::<HumanSkeleton>(root)
        .unwrap()
        .joints
        .clone();

    app.world_mut().entity_mut(root).insert(heavier(&text));
    app.update();
    assert_building(&app, root);
    app.world_mut().entity_mut(root).remove::<HumanRequest>();
    app.update();
    assert!(matches!(
        state(app.world(), root),
        Some(HumanBuildState::Ready)
    ));
    wait_until(&mut app, "the removed task", |world| {
        in_flight(world, root) == 0
    });
    updates(&mut app, 5);

    let active = app.world().get::<HumanActive>(root).unwrap();
    assert_eq!(active.generation, 1);
    assert_eq!(active.position_digest, installed.position_digest);
    assert_eq!(
        app.world().get::<HumanSkeleton>(root).unwrap().joints,
        skeleton
    );

    // A request that is added later is a new request. The installed human needs no build.
    app.world_mut().entity_mut(root).insert(request(&text));
    for _ in 0..10 {
        app.update();
        assert!(matches!(
            state(app.world(), root),
            Some(HumanBuildState::Ready)
        ));
        assert_eq!(in_flight(app.world(), root), 0);
    }
    assert_eq!(app.world().get::<HumanActive>(root).unwrap().generation, 1);
    assert_eq!(app.world().resource::<Log>().ready_for(root), [1]);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn a_despawned_root_releases_its_build_slot() {
    let mut app = real_app();
    app.world_mut()
        .resource_mut::<bevy_human::HumanResourceLimits>()
        .max_active_builds = 1;
    let text = json(ROOT_MOTION);
    let first = app.world_mut().spawn(request(&text)).id();
    let second = app.world_mut().spawn(request(&text)).id();
    app.update();
    assert_building(&app, first);
    assert_building(&app, second);

    // Both actors use one worker. It holds the only slot until it observes cancellation.
    app.world_mut().despawn(first);
    app.world_mut().despawn(second);
    let third = app.world_mut().spawn(heavier(&text)).id();
    app.update();
    assert!(matches!(
        state(app.world(), third),
        Some(HumanBuildState::Loading)
    ));
    wait_until(&mut app, "the third human", |world| is_ready(world, third));
    updates(&mut app, 3);

    let log = app.world().resource::<Log>();
    assert_eq!(log.ready_for(third), [1]);
    assert!(
        log.ready
            .iter()
            .all(|message| message.entity != first && message.entity != second)
    );
    assert!(log.failed.is_empty());
    assert!(app.world().get_entity(first).is_err());
    assert!(app.world().get_entity(second).is_err());
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn a_failed_request_is_tried_again_only_when_it_is_submitted_again() {
    let mut app = app(None, Some(real_registry(false)));
    let text = json(DRESSED_WALK);
    let root = app.world_mut().spawn(request(&text)).id();
    wait_until(&mut app, "the failure", |world| is_failed(world, root));
    let generation = app
        .world()
        .get::<HumanDiagnostics>(root)
        .unwrap()
        .generation;
    assert_eq!(app.world().resource::<Log>().failed_for(root), 1);

    let quiet = |app: &mut App| {
        for _ in 0..30 {
            app.update();
            assert!(is_failed(app.world(), root), "a new attempt started");
            std::thread::sleep(Duration::from_millis(2));
        }
        let log = app.world().resource::<Log>();
        assert_eq!(log.failed_for(root), 1);
        assert!(log.ready.is_empty());
        let diagnostics = app.world().get::<HumanDiagnostics>(root).unwrap();
        assert_eq!(diagnostics.generation, generation);
    };
    quiet(&mut app);
    // A registry that can build the request is no new request.
    app.insert_resource(real_registry(true));
    quiet(&mut app);

    app.world_mut().entity_mut(root).insert(request(&text));
    app.update();
    assert_building(&app, root);
    wait_until(&mut app, "the retry", |world| is_ready(world, root));
    updates(&mut app, 3);

    let log = app.world().resource::<Log>();
    assert_eq!(log.ready_for(root), [generation + 1]);
    assert_eq!(log.failed_for(root), 1);
    assert_eq!(
        app.world().get::<HumanActive>(root).unwrap().generation,
        generation + 1
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn submitting_the_installed_request_again_builds_nothing() {
    let mut app = real_app();
    let text = json(ROOT_MOTION);
    let root = spawn_ready(&mut app, request(&text));
    let installed = app.world().get::<HumanActive>(root).unwrap().clone();

    let still_installed = |app: &App| {
        assert!(matches!(
            state(app.world(), root),
            Some(HumanBuildState::Ready)
        ));
        assert_eq!(in_flight(app.world(), root), 0);
        let active = app.world().get::<HumanActive>(root).unwrap();
        assert_eq!(active.generation, installed.generation);
        assert_eq!(active.position_digest, installed.position_digest);
    };
    for _ in 0..5 {
        app.world_mut().entity_mut(root).insert(request(&text));
        app.update();
        still_installed(&app);
    }
    // Mutable access counts as submitting the request again.
    for _ in 0..5 {
        let mut component = app.world_mut().get_mut::<HumanRequest>(root).unwrap();
        *component = request(&text);
        app.update();
        still_installed(&app);
    }
    updates(&mut app, 5);
    still_installed(&app);
    // A root that shows its request does not fail when the registry goes.
    app.world_mut().remove_resource::<HumanPackageRegistry>();
    for _ in 0..5 {
        app.world_mut().entity_mut(root).insert(request(&text));
        app.update();
        still_installed(&app);
    }
    let log = app.world().resource::<Log>();
    assert_eq!(log.ready_for(root), [1]);
    assert!(log.failed.is_empty());
}

#[test]
fn a_recipe_file_that_failed_to_load_is_loaded_again_when_submitted_again() {
    let assets = Path::new(env!("CARGO_TARGET_TMPDIR")).join("requests-assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("retry.human.json"), "{ this is not json").unwrap();
    let mut app = app(Some(&assets), Some(empty_registry()));
    let handle = app
        .world()
        .resource::<AssetServer>()
        .load::<HumanRecipeAsset>("retry.human.json");
    let root = app
        .world_mut()
        .spawn(HumanRequest::from_asset(handle.clone()))
        .id();
    wait_until(&mut app, "the failed load", |world| is_failed(world, root));
    let log = app.world().resource::<Log>();
    assert_eq!(log.failed_for(root), 1);
    assert_eq!(log.failed[0].error.code, ErrorCode::HumanSyntax);

    let quiet = |app: &mut App| {
        for _ in 0..30 {
            app.update();
            assert!(is_failed(app.world(), root), "the file loaded again");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.world().resource::<Log>().failed_for(root), 1);
    };
    quiet(&mut app);
    // Mending the file is no new request.
    std::fs::write(assets.join("retry.human.json"), MISSING_ONE).unwrap();
    quiet(&mut app);

    app.world_mut()
        .entity_mut(root)
        .insert(HumanRequest::from_asset(handle.clone()));
    wait_until(&mut app, "the second failure", |world| {
        world.resource::<Log>().failed_for(root) == 2
    });
    let log = app.world().resource::<Log>();
    assert_eq!(log.failed[1].error.code, ErrorCode::HumanPackageRevision);
    updates(&mut app, 10);
    assert_eq!(app.world().resource::<Log>().failed_for(root), 2);
    assert!(app.world().get::<HumanActive>(root).is_none());
}

#[test]
fn a_registry_that_appears_later_builds_the_request_that_waited_for_it() {
    let mut app = app(None, None);
    let root = app.world_mut().spawn(request(MISSING_ONE)).id();
    wait_until(&mut app, "the failure", |world| is_failed(world, root));
    match state(app.world(), root) {
        Some(HumanBuildState::Failed(error)) => {
            assert_eq!(error.code, ErrorCode::HumanInfrastructure)
        }
        other => panic!("expected an infrastructure failure, got {other:?}"),
    }
    for _ in 0..20 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.world().resource::<Log>().failed_for(root), 1);

    app.insert_resource(empty_registry());
    wait_until(&mut app, "the second failure", |world| {
        world.resource::<Log>().failed_for(root) == 2
    });
    let log = app.world().resource::<Log>();
    assert_eq!(log.failed[1].error.code, ErrorCode::HumanPackageRevision);
    updates(&mut app, 10);
    assert_eq!(app.world().resource::<Log>().failed_for(root), 2);
}

/// Replaces the request of one root once, after the intake and before the commit of an update.
/// It waits first, so a task that was started by the intake has ended when the commit reads it.
#[derive(Resource)]
struct Replace(Option<(Entity, HumanRequest)>);

fn replace_between_intake_and_commit(world: &mut World) {
    let Some((root, request)) = world.resource_mut::<Replace>().0.take() else {
        return;
    };
    std::thread::sleep(Duration::from_millis(300));
    world.entity_mut(root).insert(request);
}

#[test]
fn a_result_that_finishes_after_a_new_request_is_dropped() {
    let mut app = app(None, Some(empty_registry()));
    let root = app.world_mut().spawn(request(MISSING_ONE)).id();
    app.insert_resource(Replace(Some((root, request(MISSING_TWO)))))
        .add_systems(
            Update,
            replace_between_intake_and_commit
                .after(HumanSet::Collect)
                .before(HumanSet::Commit),
        );
    // The first update starts the build of the first request, and the host replaces the
    // request before the commit reads the result. The result is dropped. The next update
    // builds the second request, which is generation 2 and fails once.
    wait_until(&mut app, "the second request", |world| {
        is_failed(world, root)
            && world
                .get::<HumanDiagnostics>(root)
                .is_some_and(|diagnostics| diagnostics.generation == 2)
    });
    updates(&mut app, 10);

    let log = app.world().resource::<Log>();
    assert_eq!(log.failed_for(root), 1);
    assert!(log.ready.is_empty());
}

#[test]
fn another_load_of_a_failed_file_does_not_leave_the_root_loading() {
    let assets = Path::new(env!("CARGO_TARGET_TMPDIR")).join("requests-shared-assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("shared.human.json"), "{ this is not json").unwrap();
    let mut app = app(Some(&assets), Some(empty_registry()));
    let server = app.world().resource::<AssetServer>().clone();
    let first = server.load::<HumanRecipeAsset>("shared.human.json");
    let root = app.world_mut().spawn(HumanRequest::from_asset(first)).id();
    wait_until(&mut app, "the failed load", |world| is_failed(world, root));

    // A second request for the file loads it again, and it fails again, with the same message.
    let second = server.load::<HumanRecipeAsset>("shared.human.json");
    let other = app.world_mut().spawn(HumanRequest::from_asset(second)).id();
    app.update();
    wait_until(&mut app, "the second failed load", |world| {
        is_failed(world, other)
    });
    updates(&mut app, 5);

    assert!(is_failed(app.world(), root), "the first root stays failed");
    assert!(app.world().resource::<Log>().failed_for(root) >= 1);
}

#[test]
fn removing_the_registry_leaves_a_failed_root_alone() {
    let mut app = app(None, Some(empty_registry()));
    let root = app.world_mut().spawn(request(MISSING_ONE)).id();
    wait_until(&mut app, "the failure", |world| is_failed(world, root));

    app.world_mut().remove_resource::<HumanPackageRegistry>();
    for _ in 0..10 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    match state(app.world(), root) {
        Some(HumanBuildState::Failed(error)) => {
            assert_eq!(error.code, ErrorCode::HumanPackageRevision)
        }
        other => panic!("expected the first failure, got {other:?}"),
    }
    assert_eq!(app.world().resource::<Log>().failed_for(root), 1);
}

#[test]
fn the_queue_prefers_nearby_roots_and_ages_distant_ones() {
    for delay in [0, 3] {
        let mut app = app(None, Some(empty_registry()));
        app.insert_resource(bevy_human::HumanResourceLimits {
            max_active_builds: 0,
            max_commits_per_frame: 0,
            ..default()
        });
        let far = app
            .world_mut()
            .spawn((request(MISSING_ONE), Transform::from_xyz(2., 0., 0.)))
            .id();
        for _ in 0..delay {
            app.update();
        }
        let near = app.world_mut().spawn(request(MISSING_TWO)).id();
        app.world_mut()
            .resource_mut::<bevy_human::HumanResourceLimits>()
            .max_active_builds = 1;
        app.update();
        let (first, waiting) = if delay == 0 { (near, far) } else { (far, near) };
        assert_building(&app, first);
        assert!(matches!(
            state(app.world(), waiting),
            Some(HumanBuildState::Loading)
        ));
        app.world_mut()
            .resource_mut::<bevy_human::HumanResourceLimits>()
            .max_commits_per_frame = 1;
        wait_until(&mut app, "both requests", |world| {
            is_failed(world, first) && is_failed(world, waiting)
        });
        assert_eq!(app.world().resource::<Log>().failed[0].entity, first);
    }
}

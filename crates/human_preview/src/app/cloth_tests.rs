use super::*;
use bevy::{
    app::PluginsState,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    render::pipelined_rendering::PipelinedRenderingPlugin,
    time::TimeUpdateStrategy,
    window::PrimaryWindow,
    winit::WinitPlugin,
};
use bevy_human::{HumanAnimation, HumanClothStatus};

fn press(app: &mut App, window: Entity, key_code: KeyCode, logical_key: Key) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: logical_key.clone(),
            state,
            text: None,
            repeat: false,
            window,
        });
        app.update();
    }
}

fn counters(app: &App, human: Entity) -> (u64, u64) {
    match app.world().get::<HumanClothStatus>(human).unwrap() {
        HumanClothStatus::Simulating { steps, resets } => (*steps, *resets),
        status => panic!("unexpected cloth status: {status:?}"),
    }
}

fn start_preview() -> (App, Entity) {
    let root_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let walking = root_dir.join("assets/humans/dressed-walk.human.json");
    let packs = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root_dir.join("assets/packs"));
    let cli = Cli::parse_from([
        "human_preview",
        "--human",
        walking.to_str().unwrap(),
        "--package-root",
        packs.to_str().unwrap(),
        "--cloth-tinynedo",
        "--hair-tinynedo",
        "--hair-wind",
        "-1,0,2",
    ]);
    let mut app = build_app(
        cli,
        DefaultPlugins
            .build()
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>(),
    )
    .unwrap();
    // Drive the real preview, including its input, reload, camera, HUD and render systems.
    app.world_mut()
        .resource_mut::<PreviewConfig>()
        .offscreen_size = Some((1280, 720));
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
        16_666_667,
    )));
    while app.plugins_state() != PluginsState::Ready {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    let start = Instant::now();
    let root = loop {
        app.update();
        let world = app.world_mut();
        if let Some((entity, status)) = world
            .query::<(Entity, &HumanClothStatus)>()
            .iter(world)
            .next()
        {
            match status {
                HumanClothStatus::Simulating { .. } => break entity,
                HumanClothStatus::Skinned(reason) => panic!("cloth unavailable: {reason}"),
                HumanClothStatus::Waiting => {}
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "preview did not become ready"
        );
    };
    (app, root)
}

#[test]
#[ignore = "requires a native GPU and the pinned wardrobe and UAL1 packs"]
fn cloth_runs_through_the_preview_controls() {
    let (mut app, root) = start_preview();
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    let (steps, resets) = counters(&app, root);
    assert_eq!(
        app.world().resource::<bevy_human::HumanHairWind>().0,
        Vec3::new(-1., 0., 2.)
    );
    let hair = |app: &App| match app
        .world()
        .get::<bevy_human::HumanHairStatus>(root)
        .unwrap()
    {
        bevy_human::HumanHairStatus::Simulating { steps, resets } => (*steps, *resets),
        status => panic!("unexpected hair status: {status:?}"),
    };
    let hair_start = hair(&app);
    for _ in 0..240 {
        app.update();
    }
    assert_eq!(counters(&app, root), (steps + 1200, resets));
    assert_eq!(hair(&app), (hair_start.0 + 1200, hair_start.1));
    press(&mut app, window, KeyCode::Space, Key::Space);
    let time = app
        .world()
        .get::<HumanAnimation>(root)
        .unwrap()
        .playback
        .time;
    let frozen = counters(&app, root);
    let hair_frozen = hair(&app);
    app.update();
    assert_eq!(counters(&app, root), frozen);
    assert_eq!(hair(&app), hair_frozen);
    assert_eq!(
        app.world()
            .get::<HumanAnimation>(root)
            .unwrap()
            .playback
            .time,
        time
    );

    press(&mut app, window, KeyCode::ArrowRight, Key::ArrowRight);
    let animation = app.world().get::<HumanAnimation>(root).unwrap();
    assert!(
        (animation.playback.time - (time + 0.1).rem_euclid(animation.clip.duration)).abs() < 1e-4
    );
    assert_eq!(counters(&app, root), (frozen.0, frozen.1 + 1));
    for _ in 0..2 {
        press(&mut app, window, KeyCode::KeyO, Key::Character("o".into()));
    }
    assert_eq!(
        app.world()
            .get::<HumanAnimation>(root)
            .unwrap()
            .playback
            .root_motion,
        RootMotion::Extract
    );
    assert_eq!(counters(&app, root), (frozen.0, frozen.1 + 3));
    press(&mut app, window, KeyCode::F5, Key::F5);
    app.update();
    assert_eq!(counters(&app, root), (frozen.0, frozen.1 + 4));
    assert_eq!(hair(&app), (hair_frozen.0, hair_frozen.1 + 4));
    press(&mut app, window, KeyCode::Space, Key::Space);
    for _ in 0..6 {
        app.update();
    }
    assert!(counters(&app, root).0 > frozen.0);
    let world = app.world_mut();
    let mut hud = world.query_filtered::<&Text, With<status::StatusText>>();
    assert!(
        hud.single(world)
            .unwrap()
            .0
            .contains("tinyNeDO v3: shirt simulation active")
    );
    assert!(
        hud.single(world)
            .unwrap()
            .0
            .contains("tinyNeDO v3: hair active")
    );
    world.get_mut::<Transform>(root).unwrap().scale = Vec3::splat(1.2);
    app.update();
    app.update();
    assert!(
        hud.single(app.world())
            .unwrap()
            .0
            .contains("requires a world scale of 1")
    );
}

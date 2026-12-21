//! Application assembly: CLI validation, resource insertion, and system wiring.
use crate::{
    adapter::{self, Session},
    camera,
    cli::{Cli, Lighting, View, discover_manifests},
    inspection::{self, InspectionSettings, ModeRegistry},
    playback::{self, PlaybackState},
    scene,
    session::{CaptureConfig, SessionConfig, SessionStateMachine},
    status,
};
use bevy::{prelude::*, window::WindowResolution};
use bevy_human::{
    HumanPackageRegistry, HumanPlaybackSet, HumanPlugin, HumanSet,
    human_core::{AssetId, recipe::RootMotion},
};
use clap::Parser;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// Immutable configuration parsed from the command line. Mutable pipeline
/// state lives in the [`Session`] state machine instead of a shared resource.
#[derive(Resource)]
pub(crate) struct PreviewConfig {
    pub view: View,
    pub lighting: Lighting,
    pub lod: Option<bevy_human::HumanLodLevel>,
    pub gaze_target: Option<[f32; 3]>,
    pub blink_seed: Option<u32>,
    /// The turn of the light about the vertical axis, in degrees.
    pub light_yaw: f32,
    /// A camera that the command line sets: these values replace the values of the view.
    pub focus: Option<Vec3>,
    pub distance: Option<f32>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub path: PathBuf,
    pub screenshot: Option<PathBuf>,
    pub offscreen_size: Option<(u32, u32)>,
    pub animation_override: Option<AssetId>,
    pub time_override: Option<f32>,
    pub speed_override: Option<f32>,
    pub root_motion_override: Option<RootMotion>,
}

/// Assembles every preview system. Resources are inserted by [`run`] before
/// this plugin builds, so systems only reference them.
pub(crate) struct PreviewPlugin;

impl Plugin for PreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, scene::setup)
            .add_systems(
                Update,
                (
                    adapter::session_drive,
                    playback::playback_controls,
                    camera::orbit,
                    status::status,
                )
                    .chain()
                    // Read the build state after the plugin has updated it. The session
                    // then never reports a replaced build, and a pause applies to a new
                    // animation before its first playback step.
                    .after(HumanSet::Commit),
            )
            .add_systems(
                PostUpdate,
                playback::apply_root_motion
                    .after(HumanPlaybackSet::Face)
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(Update, (inspection::controls, inspection::draw).chain());
    }
}

pub(crate) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = build_app(Cli::parse(), DefaultPlugins.build())?;
    let result = app.run();
    if let AppExit::Error(code) = result {
        return Err(format!("preview failed with exit code {code}").into());
    }
    Ok(())
}

fn build_app(
    cli: Cli,
    plugins: bevy::app::PluginGroupBuilder,
) -> Result<App, Box<dyn std::error::Error>> {
    let show_window = cli.screenshot.is_none();
    if let Some(part) = &cli.part
        && part != "body"
    {
        part.parse::<AssetId>()?;
    }
    let animation_override = cli
        .animation
        .as_deref()
        .map(str::parse::<AssetId>)
        .transpose()?;
    if let Some(path) = &cli.screenshot {
        for output in [path.clone(), path.with_extension("json")] {
            if output.exists()
                && cli.human.exists()
                && output.canonicalize()? == cli.human.canonicalize()?
            {
                return Err(
                    "screenshot and sidecar outputs must not overwrite the source recipe".into(),
                );
            }
        }
    }
    let mut manifests = cli.package;
    if let Some(root) = &cli.package_root {
        manifests.extend(discover_manifests(root)?);
    }
    if manifests.is_empty() {
        return Err("pass --package-root or at least one --package manifest".into());
    }
    let registry = HumanPackageRegistry::from_manifests(&manifests)?;
    if let Some(path) = &cli.screenshot
        && let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let lod = cli.lod.map(|n| bevy_human::HumanLodLevel::ALL[n as usize]);
    let config = PreviewConfig {
        view: cli.view,
        lighting: cli.lighting.unwrap_or_else(|| cli.view.lighting()),
        lod,
        gaze_target: cli.gaze_target,
        blink_seed: cli.blink_seed,
        light_yaw: cli.light_yaw,
        focus: cli.focus.map(Vec3::from_array),
        distance: cli.distance,
        yaw: cli.yaw,
        pitch: cli.pitch,
        path: cli.human,
        screenshot: cli.screenshot,
        offscreen_size: (!show_window).then_some((1280, 900)),
        animation_override,
        time_override: cli.time,
        speed_override: cli.speed,
        root_motion_override: cli.root_motion.map(Into::into),
    };
    let session = Session {
        machine: SessionStateMachine::new(),
        cfg: SessionConfig {
            recipe_path: config.path.clone(),
            watch: cli.watch,
            debounce: Duration::from_millis(200),
            once: cli.once,
            capture: config.screenshot.clone().map(|path| CaptureConfig {
                path,
                ready_frames: 45,
                max_attempts: 4,
                // A pair of brows or a single lash strip occupies very few pixels.
                min_coverage: if cli.isolate { 0.005 } else { 0.08 },
                timeout: Duration::from_secs(90),
                failed_frame_limit: 8,
            }),
            started: Instant::now(),
        },
    };
    let mut app = App::new();
    app.insert_resource(if show_window {
        bevy::winit::WinitSettings::game()
    } else {
        bevy::winit::WinitSettings::continuous()
    })
    .insert_resource(ClearColor(Color::srgb(0.055, 0.07, 0.1)))
    .insert_resource(config)
    .insert_resource(session)
    .insert_resource(PlaybackState { paused: cli.paused })
    .insert_resource(InspectionSettings {
        mode: cli.mode,
        selected: cli.part,
        isolate: cli.isolate,
        ..default()
    })
    .insert_resource(ModeRegistry::new())
    .insert_resource(registry)
    .add_plugins(
        plugins
            .set(AssetPlugin {
                watch_for_changes_override: Some(false),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Bevy Human".into(),
                    visible: show_window,
                    resolution: WindowResolution::new(1280, 900).with_scale_factor_override(1.0),
                    ..default()
                }),
                ..default()
            }),
    )
    .add_plugins(HumanPlugin)
    .add_plugins(PreviewPlugin);
    if lod.is_some() || (show_window && !cli.once) {
        app.add_plugins(bevy_human::HumanGamePlugin);
        if show_window {
            app.add_systems(Update, status::lod_controls.before(HumanSet::Collect));
        }
    }
    if lod.is_some() || cli.gaze_target.is_some() || cli.blink_seed.is_some() {
        app.add_observer(
            move |event: On<Add<bevy_human::HumanRequest>>, mut commands: Commands| {
                let mut root = commands.entity(event.entity);
                if let Some(level) = lod {
                    root.insert((
                        bevy_human::HumanCharacter::npc(),
                        bevy_human::HumanLod::Fixed(level),
                    ));
                }
                if cli.gaze_target.is_some() || cli.blink_seed.is_some() {
                    root.insert(bevy_human::HumanFaceMotion {
                        target: cli.gaze_target.map(Vec3::from_array),
                        blink: cli.blink_seed.is_some(),
                        seed: cli.blink_seed,
                        ..default()
                    });
                }
            },
        );
    }
    #[cfg(feature = "tinynedo")]
    {
        app.add_plugins((
            bevy_human::HumanClothPlugin,
            bevy_human::HumanSoftBodyPlugin,
            bevy_human::HumanHairPlugin,
        ));
        if let Some(wind) = cli.hair_wind {
            app.insert_resource(bevy_human::HumanHairWind(Vec3::from_array(wind)));
        }
        if cli.hair_tinynedo {
            app.add_observer(
                |event: On<Add<bevy_human::HumanRequest>>, mut commands: Commands| {
                    commands
                        .entity(event.entity)
                        .insert(bevy_human::HumanHair::default());
                },
            );
        }
        if cli.jelly_tinynedo {
            app.add_observer(
                |event: On<Add<bevy_human::HumanRequest>>, mut commands: Commands| {
                    commands
                        .entity(event.entity)
                        .insert(bevy_human::HumanSoftBody::default());
                },
            );
        }
        if cli.cloth_tinynedo {
            app.add_observer(
                |event: On<Add<bevy_human::HumanRequest>>, mut commands: Commands| {
                    commands.entity(event.entity).insert(bevy_human::HumanCloth);
                },
            );
        }
    }
    Ok(app)
}

#[cfg(all(test, feature = "tinynedo"))]
mod cloth_tests;

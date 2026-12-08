//! One generated human, an orbit camera, and reload. The mesh comes from `HumanPlugin`.
mod inspection;
use bevy::{
    ecs::system::SystemParam,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton},
    mesh::{Indices, Mesh, PrimitiveTopology},
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
    window::WindowResolution,
};
use bevy_human::human_core::{
    AssetId,
    recipe::{Animation, RootMotion},
};
use bevy_human::{
    HumanActive, HumanAnimation, HumanBuildState, HumanDiagnostics, HumanFailed,
    HumanPackageRegistry, HumanPlaybackSet, HumanPlugin, HumanRecipe, HumanRequest,
    HumanRootMotion, HumanSkinning,
};
use clap::{Parser, ValueEnum};
use inspection::{InspectionMode, InspectionSettings};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant, SystemTime},
};

#[derive(Parser)]
#[command(about = "Display one generated human through the Bevy plugin")]
struct Cli {
    #[arg(long)]
    human: PathBuf,
    #[arg(long)]
    package_root: Option<PathBuf>,
    #[arg(long)]
    package: Vec<PathBuf>,
    #[arg(long)]
    screenshot: Option<PathBuf>,
    #[arg(long)]
    watch: bool,
    /// Exit after the first build becomes ready or failed.
    #[arg(long)]
    once: bool,
    #[arg(long, value_enum, default_value_t = View::Front)]
    view: View,
    #[arg(long, value_enum, default_value_t = InspectionMode::Shaded)]
    mode: InspectionMode,
    /// Full fitting asset ID for the references or normals view. Tab cycles selected assets.
    #[arg(long)]
    part: Option<String>,
    /// Hide the body and show only the selected attachment. Useful for teeth and tongue.
    #[arg(long)]
    isolate: bool,
    /// Override the recipe animation with this clip asset ID.
    #[arg(long)]
    animation: Option<String>,
    /// Initial clip time in seconds.
    #[arg(long)]
    time: Option<f32>,
    /// Initial playback speed.
    #[arg(long)]
    speed: Option<f32>,
    #[arg(long, value_enum)]
    root_motion: Option<RootMotionArg>,
    /// Start paused. Space resumes.
    #[arg(long)]
    paused: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum RootMotionArg {
    InPlace,
    Preserve,
    Extract,
}

impl From<RootMotionArg> for RootMotion {
    fn from(value: RootMotionArg) -> Self {
        match value {
            RootMotionArg::InPlace => Self::InPlace,
            RootMotionArg::Preserve => Self::Preserve,
            RootMotionArg::Extract => Self::Extract,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum View {
    Front,
    Side,
    Rear,
    Face,
    Mouth,
}

#[derive(Resource)]
struct Preview {
    view: View,
    path: PathBuf,
    watch: bool,
    screenshot: Option<PathBuf>,
    once: bool,
    animation_override: Option<AssetId>,
    time_override: Option<f32>,
    speed_override: Option<f32>,
    root_motion_override: Option<RootMotion>,
    pause_after_ready: bool,
    applied_modified: Option<SystemTime>,
    pending_since: Option<Instant>,
    parse_error: Option<String>,
    reported: bool,
    ready_frames: u32,
    failed_frames: u32,
    captured: bool,
    capture_pending: bool,
    capture_attempts: u8,
    capture_epoch: u64,
    capture_started: Option<SystemTime>,
    coverage: f32,
    image_width: u32,
    image_height: u32,
    started: SystemTime,
}

#[derive(Component)]
struct Orbit {
    yaw: f32,
    pitch: f32,
    distance: f32,
    focus: Vec3,
    frame_initial: bool,
}

#[derive(Component)]
struct Ground;

#[derive(Component, Clone, Copy)]
struct PreviewMotionOrigin {
    translation: Vec3,
    rotation: Quat,
}

#[derive(Component)]
struct StatusText;

#[derive(Resource)]
struct CaptureTarget(Handle<Image>);

type PreviewHumanQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static HumanBuildState,
        Option<&'static HumanActive>,
        Option<&'static HumanSkinning>,
        Option<&'static HumanAnimation>,
    ),
>;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let show_window = cli.screenshot.is_none();
    if let Some(part) = &cli.part
        && part != "body"
    {
        part.parse::<bevy_human::human_core::AssetId>()?;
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
    let preview = Preview {
        view: cli.view,
        path: cli.human,
        watch: cli.watch,
        screenshot: cli.screenshot,
        once: cli.once,
        animation_override,
        time_override: cli.time,
        speed_override: cli.speed,
        root_motion_override: cli.root_motion.map(Into::into),
        pause_after_ready: cli.paused,
        applied_modified: None,
        pending_since: None,
        parse_error: None,
        reported: false,
        ready_frames: 0,
        failed_frames: 0,
        captured: false,
        capture_pending: false,
        capture_attempts: 0,
        capture_epoch: 0,
        capture_started: None,
        coverage: 0.0,
        image_width: 0,
        image_height: 0,
        started: SystemTime::now(),
    };
    let result = App::new()
        .insert_resource(if show_window {
            bevy::winit::WinitSettings::game()
        } else {
            bevy::winit::WinitSettings::continuous()
        })
        .insert_resource(ClearColor(Color::srgb(0.055, 0.07, 0.1)))
        .insert_resource(preview)
        .insert_resource(InspectionSettings {
            mode: cli.mode,
            selected: cli.part,
            isolate: cli.isolate,
            ..default()
        })
        .insert_resource(registry)
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    watch_for_changes_override: Some(false),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Bevy Human".into(),
                        visible: show_window,
                        resolution: WindowResolution::new(1280, 900)
                            .with_scale_factor_override(1.0),
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins(HumanPlugin)
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (reload, playback_controls, orbit, status, report, capture).chain(),
        )
        .add_systems(
            PostUpdate,
            apply_root_motion
                .after(HumanPlaybackSet::Face)
                .before(bevy::transform::TransformSystems::Propagate),
        )
        .add_systems(Update, (inspection::controls, inspection::draw).chain())
        .run();
    if let AppExit::Error(code) = result {
        return Err(format!("preview failed with exit code {code}").into());
    }
    Ok(())
}

fn discover_manifests(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Ok(revisions) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for revision in revisions.flatten() {
            let manifest = revision.path().join("manifest.human.pack.json");
            if manifest.is_file() {
                found.push(manifest);
            }
        }
    }
    found.sort();
    if found.is_empty() {
        return Err(format!("no package manifests under {}", root.display()).into());
    }
    Ok(found)
}

fn setup(
    mut commands: Commands,
    mut preview: ResMut<Preview>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.spawn((
        Ground,
        Mesh3d(meshes.add(ground_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.35, 0.38, 0.42),
            perceptual_roughness: 0.95,
            unlit: true,
            cull_mode: None,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.002, 0.0),
        Visibility::Visible,
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 6_000.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(2.2, 4.5, 3.0).looking_at(Vec3::new(0.0, 0.9, 0.0), Vec3::Y),
    ));
    let orbit = match preview.view {
        View::Front => Orbit {
            frame_initial: true,
            yaw: 0.0,
            pitch: -0.08,
            distance: 2.55,
            focus: Vec3::new(0.0, 0.86, 0.0),
        },
        View::Side => Orbit {
            frame_initial: true,
            yaw: std::f32::consts::FRAC_PI_2,
            pitch: -0.08,
            distance: 2.55,
            focus: Vec3::new(0.0, 0.86, 0.0),
        },
        View::Rear => Orbit {
            frame_initial: true,
            yaw: std::f32::consts::PI,
            pitch: -0.08,
            distance: 2.55,
            focus: Vec3::new(0.0, 0.86, 0.0),
        },
        View::Face => Orbit {
            frame_initial: false,
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.53,
            focus: Vec3::new(0.0, 1.50, 0.03),
        },
        View::Mouth => Orbit {
            frame_initial: false,
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.25,
            focus: Vec3::new(0.0, 1.45, 0.04),
        },
    };
    let render_target = if preview.screenshot.is_some() {
        let mut image = Image::new_target_texture(1280, 900, TextureFormat::Rgba8UnormSrgb, None);
        image.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
        let handle = images.add(image);
        commands.insert_resource(CaptureTarget(handle.clone()));
        bevy::camera::RenderTarget::Image(handle.into())
    } else {
        bevy::camera::RenderTarget::default()
    };
    commands.spawn((
        Camera3d::default(),
        render_target,
        bevy::core_pipeline::tonemapping::Tonemapping::Reinhard,
        AmbientLight {
            brightness: 80.0,
            ..default()
        },
        orbit_transform(&orbit),
        orbit,
    ));
    commands.spawn((
        StatusText,
        Text::new("loading"),
        TextFont {
            font_size: bevy::text::FontSize::Px(14.0),
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            left: px(18),
            max_width: px(460),
            ..default()
        },
    ));
    submit_file(&mut commands, &mut preview, None);
}

fn ground_mesh() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::MAIN_WORLD | bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-4.0, 0.0, -4.0],
            [4.0, 0.0, -4.0],
            [4.0, 0.0, 4.0],
            [-4.0, 0.0, 4.0],
        ],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 4]);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    );
    mesh.insert_indices(Indices::U32(vec![0, 2, 1, 0, 3, 2]));
    mesh
}

fn orbit_transform(orbit: &Orbit) -> Transform {
    let rotation = Quat::from_euler(EulerRot::YXZ, orbit.yaw, orbit.pitch, 0.0);
    let position = orbit.focus + rotation * Vec3::new(0.0, 0.0, orbit.distance);
    Transform::from_translation(position).looking_at(orbit.focus, Vec3::Y)
}

fn submit_file(commands: &mut Commands, preview: &mut Preview, root: Option<Entity>) {
    preview.capture_epoch = preview.capture_epoch.saturating_add(1);
    preview.capture_pending = false;
    preview.capture_attempts = 0;
    preview.capture_started = None;
    preview.captured = false;
    preview.ready_frames = 0;
    let text = match std::fs::read_to_string(&preview.path) {
        Ok(text) => text,
        Err(error) => {
            preview.parse_error = Some(format!("cannot read recipe: {error}"));
            eprintln!("{}", preview.parse_error.as_deref().unwrap_or("read error"));
            return;
        }
    };
    match HumanRecipe::from_json(&text) {
        Ok(recipe) => {
            let mut recipe = recipe.into_recipe();
            if let Some(asset) = &preview.animation_override {
                if recipe.rig.is_none() {
                    preview.parse_error = Some("--animation requires a rigged recipe".into());
                    eprintln!("{}", preview.parse_error.as_deref().unwrap_or("error"));
                    return;
                }
                let mut animation = recipe.pose.animation.take().unwrap_or(Animation {
                    asset: asset.clone(),
                    time_seconds: 0.0,
                    speed: 1.0,
                    looping: true,
                    root_motion: RootMotion::InPlace,
                });
                animation.asset = asset.clone();
                recipe.pose.animation = Some(animation);
            }
            if let Some(animation) = recipe.pose.animation.as_mut() {
                if let Some(time) = preview.time_override {
                    animation.time_seconds = time.max(0.0) as f64;
                }
                if let Some(speed) = preview.speed_override {
                    animation.speed = speed.max(0.0) as f64;
                }
                if let Some(root_motion) = preview.root_motion_override {
                    animation.root_motion = root_motion;
                }
            } else if preview.time_override.is_some()
                || preview.speed_override.is_some()
                || preview.root_motion_override.is_some()
            {
                preview.parse_error =
                    Some("playback options require an animation in the recipe".into());
                eprintln!("{}", preview.parse_error.as_deref().unwrap_or("error"));
                return;
            }
            preview.parse_error = None;
            preview.reported = false;
            preview.ready_frames = 0;
            preview.failed_frames = 0;
            preview.captured = false;
            let request = HumanRequest::from_recipe(recipe);
            if let Some(root) = root {
                commands.entity(root).insert(request);
            } else {
                commands.spawn((request, Transform::IDENTITY, Visibility::Visible));
            }
        }
        Err(error) => {
            preview.parse_error = Some(error.to_string());
            eprintln!("{error}");
        }
    }
}

fn reload(
    mut commands: Commands,
    input: Res<ButtonInput<KeyCode>>,
    mut preview: ResMut<Preview>,
    root: Query<Entity, With<HumanRequest>>,
) {
    let modified = std::fs::metadata(&preview.path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let manual = input.just_pressed(KeyCode::F5);
    if preview.watch && modified != preview.applied_modified {
        preview.applied_modified = modified;
        preview.pending_since = Some(Instant::now());
    }
    let due = preview
        .pending_since
        .is_some_and(|started| started.elapsed() >= Duration::from_millis(200));
    if !manual && !due {
        return;
    }
    preview.pending_since = None;
    preview.applied_modified = modified;
    let root = root.iter().next();
    submit_file(&mut commands, &mut preview, root);
}

fn orbit(
    input: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut camera: Query<(&mut Transform, &mut Orbit), With<Camera3d>>,
    active: Query<&HumanActive>,
    mut exit: MessageWriter<AppExit>,
) {
    if input.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    for (mut transform, mut orbit) in &mut camera {
        if orbit.frame_initial
            && let Some(active) = active.iter().next()
        {
            frame_body(&mut orbit, active);
            orbit.frame_initial = false;
        }
        if buttons.pressed(MouseButton::Left) {
            orbit.yaw -= motion.delta.x * 0.005;
            orbit.pitch = (orbit.pitch - motion.delta.y * 0.005).clamp(-1.2, 1.2);
        }
        if buttons.pressed(MouseButton::Middle) {
            let right = transform.rotation * Vec3::X;
            let up = Vec3::Y;
            let distance = orbit.distance;
            orbit.focus += (-right * motion.delta.x + up * motion.delta.y) * distance * 0.0015;
        }
        if scroll.delta.y != 0.0 {
            orbit.distance = (orbit.distance - scroll.delta.y * 0.10).clamp(0.12, 12.0);
        }
        if input.just_pressed(KeyCode::Digit1) {
            orbit.yaw = 0.0;
            orbit.pitch = -0.08;
        }
        if input.just_pressed(KeyCode::Digit2) {
            orbit.yaw = std::f32::consts::FRAC_PI_2;
            orbit.pitch = -0.08;
        }
        if input.just_pressed(KeyCode::Digit3) {
            orbit.yaw = std::f32::consts::PI;
            orbit.pitch = -0.08;
        }
        if input.just_pressed(KeyCode::Digit4) {
            orbit.yaw = 0.0;
            orbit.pitch = -1.15;
        }
        if input.just_pressed(KeyCode::KeyF)
            && let Some(active) = active.iter().next()
        {
            frame_body(&mut orbit, active);
        }
        *transform = orbit_transform(&orbit);
    }
}

fn frame_body(orbit: &mut Orbit, active: &HumanActive) {
    let size = active.rest_bounds.max - active.rest_bounds.min;
    let height = size.y.max(0.2);
    orbit.focus = Vec3::new(
        (active.rest_bounds.min.x + active.rest_bounds.max.x) * 0.5,
        active.rest_bounds.min.y + height * 0.5,
        0.0,
    );
    orbit.distance = (height * 1.6).max(size.x * 2.0).clamp(0.8, 12.0);
}

fn playback_controls(
    input: Res<ButtonInput<KeyCode>>,
    mut preview: ResMut<Preview>,
    states: Query<&HumanBuildState>,
    mut animations: Query<&mut HumanAnimation>,
) {
    if preview.pause_after_ready
        && states
            .iter()
            .any(|state| matches!(state, HumanBuildState::Ready))
    {
        for mut animation in &mut animations {
            animation.set_paused(true);
        }
        preview.pause_after_ready = false;
    }
    for mut animation in &mut animations {
        if input.just_pressed(KeyCode::Space) {
            animation.playback.paused = !animation.playback.paused;
        }
        if input.just_pressed(KeyCode::ArrowLeft) {
            let time = (animation.playback.time - 0.1).max(0.0);
            animation.seek(time);
        }
        if input.just_pressed(KeyCode::ArrowRight) {
            let time = animation.playback.time + 0.1;
            animation.seek(time);
        }
        if input.just_pressed(KeyCode::Home) {
            animation.seek(0.0);
        }
        if input.just_pressed(KeyCode::KeyO) {
            let next = match animation.playback.root_motion {
                RootMotion::InPlace => RootMotion::Preserve,
                RootMotion::Preserve => RootMotion::Extract,
                RootMotion::Extract => RootMotion::InPlace,
            };
            animation.set_root_motion(next);
        }
        if input.just_pressed(KeyCode::BracketLeft) {
            let speed = (animation.playback.speed * 0.75).max(0.05);
            animation.set_speed(speed);
        }
        if input.just_pressed(KeyCode::BracketRight) {
            let speed = (animation.playback.speed * 1.333).min(8.0);
            animation.set_speed(speed);
        }
    }
}

fn apply_root_motion(
    mut commands: Commands,
    mut roots: Query<(
        Entity,
        &mut Transform,
        &HumanAnimation,
        &HumanRootMotion,
        Option<&PreviewMotionOrigin>,
    )>,
) {
    for (entity, mut transform, animation, root, origin) in &mut roots {
        let origin = match origin {
            Some(origin) => *origin,
            None => {
                let origin = PreviewMotionOrigin {
                    translation: transform.translation,
                    rotation: transform.rotation,
                };
                commands.entity(entity).insert(origin);
                origin
            }
        };
        if animation.playback.root_motion == RootMotion::Extract {
            transform.translation = origin.translation + root.delta.translation;
            transform.rotation = (origin.rotation * root.delta.rotation).normalize();
        } else {
            transform.translation = origin.translation;
            transform.rotation = origin.rotation;
        }
    }
}

fn status(
    preview: Res<Preview>,
    inspection: Res<InspectionSettings>,
    human: PreviewHumanQuery,
    mut failures: MessageReader<HumanFailed>,
    mut text: Query<&mut Text, With<StatusText>>,
) {
    let mut failure = None;
    for message in failures.read() {
        failure = Some(message.error.to_string());
    }
    let (state, detail) = if let Some(error) = &inspection.error {
        (format!("error  {error}"), String::new())
    } else if let Some(error) = &preview.parse_error {
        (format!("error  {error}"), String::new())
    } else if let Some(error) = failure {
        (format!("error  {error}"), String::new())
    } else {
        match human.iter().next() {
            Some((HumanBuildState::Ready, Some(active), skinning, animation)) => {
                let skin = skinning.map_or_else(String::new, |skinning| {
                    let mode = match skinning.mode {
                        Some(bevy_human::human_core::recipe::Skinning::CpuFull) => "cpu_full",
                        Some(bevy_human::human_core::recipe::Skinning::Gpu4) => "gpu4",
                        None => "unrigged",
                    };
                    format!(
                        "  {mode} {} joints  bind {:.1e}",
                        skinning.joints, skinning.bind_pose_max_error
                    )
                });
                let clip = animation.map_or_else(String::new, |animation| {
                    let policy = match animation.playback.root_motion {
                        RootMotion::InPlace => "in_place",
                        RootMotion::Preserve => "preserve",
                        RootMotion::Extract => "extract",
                    };
                    format!(
                        "  {} {:.2}/{:.2}s x{:.2} {}{}",
                        animation.clip.source_name,
                        animation.playback.time,
                        animation.clip.duration,
                        animation.playback.speed,
                        policy,
                        if animation.playback.paused {
                            " paused"
                        } else {
                            ""
                        }
                    )
                });
                (
                    format!(
                        "ready  {} logical vertices  feet Y {:.3} m{skin}{clip}",
                        active.logical_vertices, active.visible_min_y
                    ),
                    format!(
                        "{} triangles  digest {}",
                        active.triangles, active.position_digest
                    ),
                )
            }
            Some((HumanBuildState::Ready, None, _, _)) => ("ready".into(), String::new()),
            Some((HumanBuildState::Failed(error), _, _, _)) => {
                (format!("error  {error}"), String::new())
            }
            Some((HumanBuildState::Building, _, _, _)) => ("building".into(), String::new()),
            Some((HumanBuildState::Loading | HumanBuildState::Pending, _, _, _)) => {
                ("loading".into(), String::new())
            }
            None => ("waiting".into(), String::new()),
        }
    };
    let label = format!(
        "{}\n{state}\n{detail}\n{:?}  {}\nF5 reload  1-4 views  F frame  W edges  N normals\nB bounds  M masks  R refs  H helpers  K skeleton  Tab part\nSpace play/pause  Left/Right seek  Home reset  O root motion\n[ ] speed  I isolate  A attachments  Esc exit",
        preview.path.display(),
        inspection.mode,
        inspection.selected.as_deref().unwrap_or("all surfaces")
    );
    for mut text in &mut text {
        text.0 = label.clone();
    }
}

fn report(
    mut preview: ResMut<Preview>,
    human: PreviewHumanQuery,
    meshes: Query<&Mesh3d, With<bevy_human::HumanPart>>,
    assets: Res<Assets<Mesh>>,
    inspection: Res<InspectionSettings>,
) {
    if let Some(error) = &inspection.error {
        if !preview.reported || inspection.is_changed() {
            eprintln!("{error}");
        }
        preview.reported = true;
        return;
    }
    if preview.reported {
        return;
    }
    let Some((state, active, skinning, animation)) = human.iter().next() else {
        return;
    };
    match state {
        HumanBuildState::Ready => {
            let Some(active) = active else {
                return;
            };
            let finite = meshes.iter().all(|mesh| {
                assets.get(&mesh.0).is_some_and(|mesh| {
                    finite_attribute(mesh, Mesh::ATTRIBUTE_POSITION)
                        && finite_attribute(mesh, Mesh::ATTRIBUTE_NORMAL)
                })
            });
            let bounds = active.rest_bounds;
            println!("logical_vertices: {}", active.logical_vertices);
            println!("render_vertices: {}", active.render_vertices);
            println!("triangles: {}", active.triangles);
            println!(
                "bounds_min: {} {} {}",
                bounds.min.x, bounds.min.y, bounds.min.z
            );
            println!(
                "bounds_max: {} {} {}",
                bounds.max.x, bounds.max.y, bounds.max.z
            );
            println!(
                "bounds_finite: {}",
                bounds.min.is_finite() && bounds.max.is_finite()
            );
            println!("bounds_nonempty: {}", bounds.min.cmplt(bounds.max).any());
            println!("visible_min_y: {}", active.visible_min_y);
            println!("positions_finite: {finite}");
            if let Some(skinning) = skinning {
                println!("rig_joints: {}", skinning.joints);
                println!("rig_canonical_joints: {}", skinning.canonical_joints);
                println!(
                    "rig_bind_pose_max_error: {:.9}",
                    skinning.bind_pose_max_error
                );
                println!(
                    "rig_gpu4_max_discarded_weight: {:.9}",
                    skinning.gpu4_max_discarded_weight
                );
                println!(
                    "rig_attachment_skin_vertices: {}",
                    skinning.attachment_skin_vertices
                );
            }
            println!("position_digest: {}", active.position_digest);
            if let Some(animation) = animation {
                println!("animation_clip: {}", animation.clip.id);
                println!("animation_variant: {}", animation.clip.variant.as_str());
                println!("animation_time: {:.6}", animation.playback.time);
                println!("animation_duration: {:.6}", animation.clip.duration);
                println!(
                    "animation_root_motion: {}",
                    match animation.playback.root_motion {
                        RootMotion::InPlace => "in_place",
                        RootMotion::Preserve => "preserve",
                        RootMotion::Extract => "extract",
                    }
                );
            }
            println!("installed: true");
            println!("recipe: {}", preview.path.display());
            preview.reported = true;
        }
        HumanBuildState::Failed(error) => {
            eprintln!("{error}");
            println!("installed: false");
            println!("recipe: {}", preview.path.display());
            preview.reported = true;
        }
        _ => {}
    }
}

fn finite_attribute(mesh: &Mesh, attribute: bevy::mesh::MeshVertexAttribute) -> bool {
    use bevy::mesh::VertexAttributeValues;
    matches!(mesh.attribute(attribute), Some(VertexAttributeValues::Float32x3(values)) if values.iter().all(|value| value.iter().all(|channel| channel.is_finite())))
}

#[derive(SystemParam)]
struct CaptureDetails<'w> {
    inspection: Res<'w, InspectionSettings>,
    registry: Res<'w, HumanPackageRegistry>,
    adapter: Option<Res<'w, bevy::render::renderer::RenderAdapterInfo>>,
    target: Option<Res<'w, CaptureTarget>>,
}

type CaptureHuman = (
    &'static HumanBuildState,
    Option<&'static HumanActive>,
    &'static HumanRequest,
    Option<&'static HumanDiagnostics>,
    Option<&'static HumanSkinning>,
);

fn capture(
    mut commands: Commands,
    mut preview: ResMut<Preview>,
    human: Query<CaptureHuman>,
    details: CaptureDetails,
    camera: Query<&Orbit, With<Camera3d>>,
    windows: Query<&Window>,
    mut exit: MessageWriter<AppExit>,
) {
    let failed = human
        .iter()
        .any(|(state, _, _, _, _)| matches!(state, HumanBuildState::Failed(_)))
        || preview.parse_error.is_some()
        || details.inspection.error.is_some();
    let ready = human
        .iter()
        .any(|(state, _, _, _, _)| matches!(state, HumanBuildState::Ready))
        && preview.parse_error.is_none()
        && details.inspection.error.is_none();
    if ready {
        preview.ready_frames += 1;
    }
    let finish = preview.screenshot.is_some() || preview.once;
    if failed && finish && !ready {
        // Exiting on the same frame the window opens hangs the macOS event loop.
        preview.failed_frames += 1;
        if preview.failed_frames > 8 {
            exit.write(AppExit::error());
        }
        return;
    }
    if preview.reported
        && ready
        && preview.once
        && preview.screenshot.is_none()
        && preview.ready_frames > 2
    {
        exit.write(AppExit::Success);
        return;
    }
    if preview.screenshot.is_some()
        && ready
        && preview.ready_frames >= 45
        && !preview.captured
        && !preview.capture_pending
    {
        let path = preview.screenshot.clone().expect("screenshot path");
        let mut save = save_to_disk(path);
        preview.capture_epoch = preview.capture_epoch.saturating_add(1);
        let epoch = preview.capture_epoch;
        preview.capture_started = Some(SystemTime::now());
        preview.capture_attempts += 1;
        preview.capture_pending = true;
        let Some(target) = details.target.as_ref() else {
            eprintln!("screenshot render target is absent");
            exit.write(AppExit::error());
            return;
        };
        commands.spawn(Screenshot::image(target.0.clone())).observe(
            move |captured: On<ScreenshotCaptured>, mut preview: ResMut<Preview>| {
                if preview.capture_epoch != epoch || preview.parse_error.is_some() {
                    return;
                }
                let image = &captured.image;
                preview.image_width = image.width();
                preview.image_height = image.height();
                preview.coverage = coverage(image);
                preview.captured = true;
                preview.capture_pending = false;
                println!(
                    "screenshot: {}x{} coverage {:.4}",
                    preview.image_width, preview.image_height, preview.coverage
                );
                // An unready render target can return a blank frame. Keep the
                // previous file until a real frame is available.
                if preview.coverage >= 0.08 {
                    save(captured);
                }
            },
        );
    }
    if preview.captured && ready {
        let saved = preview.screenshot.as_ref().is_some_and(|path| {
            path.metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| {
                    preview
                        .capture_started
                        .is_some_and(|started| modified >= started)
                })
        });
        let window_matches = windows.iter().any(|window| {
            window.resolution.physical_width() == preview.image_width
                && window.resolution.physical_height() == preview.image_height
        });
        if saved && window_matches && preview.coverage >= 0.08 {
            let result = human
                .iter()
                .find_map(|(_, active, request, diagnostics, skinning)| {
                    let (Some(active), HumanRequest::Recipe(recipe), Some(diagnostics)) =
                        (active, request, diagnostics)
                    else {
                        return None;
                    };
                    Some(write_capture_report(
                        &preview,
                        &details,
                        active,
                        recipe,
                        diagnostics,
                        skinning,
                        camera.iter().next(),
                    ))
                })
                .unwrap_or_else(|| Err("active capture metadata is absent".into()));
            match result {
                Ok(()) => {
                    exit.write(AppExit::Success);
                }
                Err(error) => {
                    eprintln!("cannot write screenshot report: {error}");
                    exit.write(AppExit::error());
                }
            }
        } else if !window_matches || preview.coverage < 0.08 {
            if preview.capture_attempts < 4 {
                preview.captured = false;
                preview.ready_frames = 0;
                eprintln!("rendered frame is not ready; retrying capture");
                return;
            }
            eprintln!(
                "screenshot is blank or does not match the window: {}x{} coverage {:.4}",
                preview.image_width, preview.image_height, preview.coverage
            );
            exit.write(AppExit::error());
        }
    }
    if preview.screenshot.is_some()
        && preview.started.elapsed().unwrap_or_default() > Duration::from_secs(90)
    {
        eprintln!("preview screenshot timed out");
        exit.write(AppExit::error());
    }
}

fn write_capture_report(
    preview: &Preview,
    details: &CaptureDetails,
    active: &HumanActive,
    recipe: &HumanRecipe,
    diagnostics: &HumanDiagnostics,
    skinning: Option<&HumanSkinning>,
    camera: Option<&Orbit>,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = preview
        .screenshot
        .as_ref()
        .ok_or("capture path absent")?
        .with_extension("json");
    let packages = details.registry.manifests().filter(|manifest| recipe.packages.iter().any(|pin| pin.id == manifest.id && pin.revision == manifest.revision)).map(|manifest| serde_json::json!({"id": manifest.id, "revision": manifest.revision, "digest": manifest.content_digest.to_string()})).collect::<Vec<_>>();
    let report = serde_json::json!({
        "release": env!("CARGO_PKG_VERSION"), "recipe": preview.path, "recipe_id": recipe.id,
        "recipe_digest": bevy_human::human_core::ContentDigest::of(recipe.clone().validate()?.canonical_json()?.as_bytes()).to_string(),
        "packages": packages, "view": format!("{:?}", preview.view), "mode": format!("{:?}", details.inspection.mode),
        "selected_part": details.inspection.selected, "isolate": details.inspection.isolate,
        "rig": recipe.rig, "animation": recipe.pose.animation,
        "animation_adapter_version": bevy_human::human_core::animation::ANIMATION_ADAPTER_VERSION,
        "skinning": skinning.map(|skinning| serde_json::json!({
            "mode": skinning.mode.map(|mode| match mode {
                bevy_human::human_core::recipe::Skinning::CpuFull => "cpu_full",
                bevy_human::human_core::recipe::Skinning::Gpu4 => "gpu4",
            }),
            "joints": skinning.joints,
            "canonical_joints": skinning.canonical_joints,
            "bind_pose_max_error": skinning.bind_pose_max_error,
            "gpu4_max_discarded_weight": skinning.gpu4_max_discarded_weight,
            "gpu4_total_discarded_weight": skinning.gpu4_total_discarded_weight,
            "attachment_skin_vertices": skinning.attachment_skin_vertices,
        })),
        "os": std::env::consts::OS, "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "adapter": details.adapter.as_ref().map(|adapter| &adapter.name),
        "backend": details.adapter.as_ref().map(|adapter| format!("{:?}", adapter.backend)),
        "resolution": [preview.image_width, preview.image_height], "build_key": active.build_key.to_string(),
        "position_digest": active.position_digest.to_string(), "logical_vertices": active.logical_vertices,
        "render_vertices": active.render_vertices, "triangles": active.triangles,
        "bounds": active.rest_bounds, "material_warnings": diagnostics.warnings,
        "capture_target": "texture", "capture_attempts": preview.capture_attempts,
        "camera": camera.map(|orbit| serde_json::json!({"focus": orbit.focus, "distance": orbit.distance, "yaw_rad": orbit.yaw, "pitch_rad": orbit.pitch})),
    });
    std::fs::write(path, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

fn coverage(image: &Image) -> f32 {
    let Some(data) = image.data.as_deref() else {
        return 0.0;
    };
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width == 0 || height == 0 {
        return 0.0;
    }
    let channels = match image.texture_descriptor.format {
        TextureFormat::Rgba8Unorm
        | TextureFormat::Rgba8UnormSrgb
        | TextureFormat::Bgra8Unorm
        | TextureFormat::Bgra8UnormSrgb => 4,
        _ => return 0.0,
    };
    if data.len() < width * height * channels {
        return 0.0;
    }
    let pixel = |x: usize, y: usize| {
        let index = (y * width + x) * channels;
        [data[index], data[index + 1], data[index + 2]]
    };
    let background = pixel(0, 0);
    let mut differ = 0usize;
    for y in 0..height {
        for x in 0..width {
            let sample = pixel(x, y);
            if sample
                .iter()
                .zip(background)
                .any(|(channel, base)| channel.abs_diff(base) > 12)
            {
                differ += 1;
            }
        }
    }
    differ as f32 / (width * height) as f32
}

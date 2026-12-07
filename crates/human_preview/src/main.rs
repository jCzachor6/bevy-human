//! One generated human, an orbit camera, and reload. The mesh comes from `HumanPlugin`.
use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton},
    mesh::{Indices, Mesh, PrimitiveTopology},
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
    window::WindowResolution,
};
use bevy_human::{
    HumanActive, HumanBuildState, HumanFailed, HumanPackageRegistry, HumanPlugin, HumanRecipe,
    HumanRequest,
};
use clap::Parser;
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
}

#[derive(Resource)]
struct Preview {
    path: PathBuf,
    watch: bool,
    screenshot: Option<PathBuf>,
    once: bool,
    applied_modified: Option<SystemTime>,
    pending_since: Option<Instant>,
    parse_error: Option<String>,
    reported: bool,
    ready_frames: u32,
    failed_frames: u32,
    captured: bool,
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
}

#[derive(Component)]
struct Ground;

#[derive(Component)]
struct StatusText;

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
        path: cli.human,
        watch: cli.watch,
        screenshot: cli.screenshot,
        once: cli.once,
        applied_modified: None,
        pending_since: None,
        parse_error: None,
        reported: false,
        ready_frames: 0,
        failed_frames: 0,
        captured: false,
        coverage: 0.0,
        image_width: 0,
        image_height: 0,
        started: SystemTime::now(),
    };
    let result = App::new()
        .insert_resource(ClearColor(Color::srgb(0.055, 0.07, 0.1)))
        .insert_resource(preview)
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
                        resolution: WindowResolution::new(1280, 900)
                            .with_scale_factor_override(1.0),
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins(HumanPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, (reload, orbit, status, report, capture).chain())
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
    let orbit = Orbit {
        yaw: 0.15,
        pitch: -0.12,
        distance: 2.55,
        focus: Vec3::new(0.0, 0.86, 0.0),
    };
    commands.spawn((
        Camera3d::default(),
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
            font_size: bevy::text::FontSize::Px(18.0),
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            left: px(18),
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
            preview.parse_error = None;
            preview.reported = false;
            let request = HumanRequest::from_recipe(recipe.into_recipe());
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
            orbit.distance = (orbit.distance - scroll.delta.y * 0.18).clamp(0.45, 12.0);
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
            let height = (active.rest_bounds.max.y - active.rest_bounds.min.y).max(0.2);
            orbit.focus.y = active.rest_bounds.min.y + height * 0.5;
            orbit.distance = (height * 1.7).clamp(0.8, 8.0);
        }
        *transform = orbit_transform(&orbit);
    }
}

fn status(
    preview: Res<Preview>,
    human: Query<(&HumanBuildState, Option<&HumanActive>)>,
    mut failures: MessageReader<HumanFailed>,
    mut text: Query<&mut Text, With<StatusText>>,
) {
    let mut failure = None;
    for message in failures.read() {
        failure = Some(message.error.to_string());
    }
    let (state, detail) = if let Some(error) = &preview.parse_error {
        (format!("error  {error}"), String::new())
    } else if let Some(error) = failure {
        (format!("error  {error}"), String::new())
    } else {
        match human.iter().next() {
            Some((HumanBuildState::Ready, Some(active))) => (
                format!(
                    "ready  {} logical vertices  {:.3} m",
                    active.logical_vertices, active.visible_min_y
                ),
                format!(
                    "{} triangles  digest {}",
                    active.triangles, active.position_digest
                ),
            ),
            Some((HumanBuildState::Ready, None)) => ("ready".into(), String::new()),
            Some((HumanBuildState::Failed(error), _)) => (format!("error  {error}"), String::new()),
            Some((HumanBuildState::Building, _)) => ("building".into(), String::new()),
            Some((HumanBuildState::Loading | HumanBuildState::Pending, _)) => {
                ("loading".into(), String::new())
            }
            None => ("waiting".into(), String::new()),
        }
    };
    let label = format!(
        "{}\n{state}\n{detail}\nF5 reload   1-4 views   F frame   Esc exit",
        preview.path.display()
    );
    for mut text in &mut text {
        text.0 = label.clone();
    }
}

fn report(
    mut preview: ResMut<Preview>,
    human: Query<(&HumanBuildState, Option<&HumanActive>)>,
    meshes: Query<&Mesh3d, With<bevy_human::HumanPart>>,
    assets: Res<Assets<Mesh>>,
) {
    if preview.reported {
        return;
    }
    let Some((state, active)) = human.iter().next() else {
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
            println!("position_digest: {}", active.position_digest);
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

fn capture(
    mut commands: Commands,
    mut preview: ResMut<Preview>,
    human: Query<&HumanBuildState>,
    windows: Query<&Window>,
    mut exit: MessageWriter<AppExit>,
) {
    let failed = human
        .iter()
        .any(|state| matches!(state, HumanBuildState::Failed(_)))
        || preview.parse_error.is_some();
    let ready = human
        .iter()
        .any(|state| matches!(state, HumanBuildState::Ready));
    if ready {
        preview.ready_frames += 1;
    }
    let finish = preview.screenshot.is_some() || preview.once;
    if preview.reported && failed && finish && !ready {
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
    if preview.screenshot.is_some() && preview.ready_frames == 45 && !preview.captured {
        let path = preview.screenshot.clone().expect("screenshot path");
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path))
            .observe(
                |captured: On<ScreenshotCaptured>, mut preview: ResMut<Preview>| {
                    let image = &captured.image;
                    preview.image_width = image.width();
                    preview.image_height = image.height();
                    preview.coverage = coverage(image);
                    preview.captured = true;
                    println!(
                        "screenshot: {}x{} coverage {:.4}",
                        preview.image_width, preview.image_height, preview.coverage
                    );
                },
            );
    }
    if preview.captured {
        let saved = preview.screenshot.as_ref().is_some_and(|path| {
            path.metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified >= preview.started)
        });
        let window_matches = windows.iter().any(|window| {
            window.resolution.physical_width() == preview.image_width
                && window.resolution.physical_height() == preview.image_height
        });
        if saved && window_matches && preview.coverage >= 0.08 {
            exit.write(AppExit::Success);
        } else if saved {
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

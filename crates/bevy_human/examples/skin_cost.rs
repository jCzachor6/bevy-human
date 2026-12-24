//! Measure what the skin costs: the time to build it, and its GPU time in a close-up at
//! 1920 x 1080. It opens no window.
//!
//! `skin_cost <recipe.json> <package-root> [--height <meters>] [--picture <file.png>]`
//!
//! First it builds the human three times with a colour image of 2048 pixels and three times with
//! one of 4096, each time in a new app, so nothing comes from a cache. It splits the time from
//! the request to the finished human: while a program of the skin runs, and the rest. The rest is
//! Rust: the composition of the images, their smaller levels, the block compression, and the
//! geometry. The tiles of the fine relief are painted once for each process, so the first build
//! has them.
//!
//! The camera shows a part of the head that is `height` meters tall (0.3 without the option).
//! Three lamps with shadows and an even light from all sides light it. The body is drawn by
//! turns with the material of the skin, with its base as a standard material, and not at all.
//! The times are those of the opaque pass. The difference to the empty pass is the cost of the
//! skin. `--picture` writes the last picture with the skin, to check what was measured.
use bevy::{
    app::{PluginsState, ScheduleRunnerPlugin},
    camera::{Hdr, RenderTarget},
    core_pipeline::{Core3d, core_3d::main_opaque_pass_3d, tonemapping::Tonemapping},
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{MapMode, PollType, TextureFormat, TextureUsages},
        renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
        view::{
            ViewTarget,
            screenshot::{Screenshot, save_to_disk},
        },
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_human::{
    HumanBuildState, HumanPackageRegistry, HumanPart, HumanPlugin, HumanRecipe, HumanRequest,
    HumanStage,
    human_face::{EmbeddedPainter, PaintJob, Painted, Painter, set_painter},
    shading::{HumanSkinDetail, SkinMaterial},
};
use std::{
    path::PathBuf,
    process::ExitCode,
    sync::{
        Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

const SIZE: [u32; 2] = [1920, 1080];
/// The frames of one turn, and those at its start that do not count.
const TURN: usize = 90;
const SETTLE: usize = 25;
/// The turns of each material. The first ones only compile the pipelines.
const ROUNDS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Draw {
    Skin,
    Standard,
    Nothing,
}

const DRAWS: [Draw; 3] = [Draw::Skin, Draw::Standard, Draw::Nothing];

/// The embedded runtime with a clock: when each program of the skin ran.
struct Timed;
static RUNS: Mutex<Vec<(Instant, Instant)>> = Mutex::new(Vec::new());

impl Painter for Timed {
    fn run(&self, job: &PaintJob<'_>) -> Result<Painted, String> {
        let begin = Instant::now();
        let painted = EmbeddedPainter.run(job);
        if job.name.starts_with("skin/") {
            let run = (begin, Instant::now());
            RUNS.lock().unwrap_or_else(|e| e.into_inner()).push(run);
        }
        painted
    }
}

/// The time while at least one program ran, and the sum over all programs.
fn time_in_programs() -> (Duration, Duration) {
    let mut runs = std::mem::take(&mut *RUNS.lock().unwrap_or_else(|e| e.into_inner()));
    runs.sort();
    let (mut covered, mut sum) = (Duration::ZERO, Duration::ZERO);
    let mut last: Option<Instant> = None;
    for (begin, end) in runs {
        sum += end - begin;
        let from = last.map_or(begin, |last| last.max(begin));
        covered += end.saturating_duration_since(from);
        last = Some(last.map_or(end, |last| last.max(end)));
    }
    (covered, sum)
}

/// The two timestamps of a frame and the buffers that bring them back.
#[derive(Resource)]
struct Clock {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// The frame has both timestamps.
    full: bool,
    send: Sender<u64>,
}

/// Write the time at the end of an empty pass. The pass has the colour target of the view, so the
/// GPU first finishes every pass before it. Each GPU that has timestamps at all can do this.
fn stamp(clock: &Clock, target: &ViewTarget, context: &mut RenderContext, index: u32) {
    context
        .command_encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(target.get_color_attachment())],
            depth_stencil_attachment: None,
            timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                query_set: &clock.queries,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(index),
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
}

fn begin(clock: Res<Clock>, target: ViewQuery<&ViewTarget>, mut context: RenderContext) {
    stamp(&clock, target.into_inner(), &mut context, 0);
}

fn end(mut clock: ResMut<Clock>, target: ViewQuery<&ViewTarget>, mut context: RenderContext) {
    stamp(&clock, target.into_inner(), &mut context, 1);
    clock.full = true;
}

/// Wait for the frame: a queue of frames would share the GPU between them. The timestamps come
/// back in a submission of their own. In the one of the frame, the GPU can copy them before the
/// pass that writes the second one has ended.
fn read(mut clock: ResMut<Clock>, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    if !std::mem::take(&mut clock.full) {
        return;
    }
    let device = device.wgpu_device();
    let wait = || device.poll(PollType::wait_indefinitely()).is_ok();
    wait();
    let mut encoder = device.create_command_encoder(&default());
    encoder.resolve_query_set(&clock.queries, 0..2, &clock.resolved, 0);
    encoder.copy_buffer_to_buffer(&clock.resolved, 0, &clock.readback, 0, 16);
    queue.submit([encoder.finish()]);
    let bytes = clock.readback.slice(..);
    bytes.map_async(MapMode::Read, |_| ());
    if wait()
        && let Ok(bytes) = bytes.get_mapped_range()
    {
        let time = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let _ = clock.send.send(time(8).saturating_sub(time(0)));
    }
    clock.readback.unmap();
}

fn manifests(root: &PathBuf) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for package in std::fs::read_dir(root)?.flatten() {
        let Ok(revisions) = std::fs::read_dir(package.path()) else {
            continue;
        };
        let manifest = |entry: std::fs::DirEntry| entry.path().join("manifest.human.pack.json");
        found.extend(revisions.flatten().map(manifest).filter(|m| m.is_file()));
    }
    found.sort();
    Ok(found)
}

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
    let mut arguments = std::env::args().skip(1);
    let usage = "usage: skin_cost <recipe.json> <package-root> [--height <m>] [--picture <png>]";
    let (Some(recipe), Some(root)) = (arguments.next(), arguments.next()) else {
        return Err(usage.into());
    };
    let (mut height, mut picture) = (0.3f32, None);
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(usage)?;
        match name.as_str() {
            "--height" => height = value.parse()?,
            "--picture" => picture = Some(PathBuf::from(value)),
            _ => return Err(usage.into()),
        }
    }
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string(recipe)?)?.into_recipe();
    let manifests = manifests(&PathBuf::from(root))?;
    set_painter(Box::new(Timed));
    println!("a build from the request to the finished human:");
    for (name, detail) in [
        ("2048", HumanSkinDetail::None),
        ("4096", HumanSkinDetail::Heroes),
    ] {
        for _ in 0..3 {
            let mut app = app(&manifests)?;
            app.insert_resource(detail);
            let begin = Instant::now();
            build(&mut app, &recipe)?;
            let whole = begin.elapsed();
            let (covered, sum) = time_in_programs();
            println!(
                "  colour {name}: {:.2} s, {:.2} s of it in the programs ({:.2} s of work), {:.2} s in Rust",
                whole.as_secs_f32(),
                covered.as_secs_f32(),
                sum.as_secs_f32(),
                (whole - covered).as_secs_f32()
            );
        }
    }
    let mut app = app(&manifests)?;
    let times = time_the_opaque_pass(&mut app)?;
    let world = app.world_mut();
    let mut image =
        Image::new_target_texture(SIZE[0], SIZE[1], TextureFormat::Rgba8UnormSrgb, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let human = build(&mut app, &recipe)?;
    let world = app.world_mut();
    let mut body = None;
    for (entity, part, mut visible) in world
        .query::<(Entity, &HumanPart, &mut Visibility)>()
        .iter_mut(world)
    {
        if *part == HumanPart::Body {
            body = Some(entity);
        } else {
            *visible = Visibility::Hidden;
        }
    }
    let body = body.ok_or("the human has no body")?;
    let skin = world
        .get::<MeshMaterial3d<SkinMaterial>>(body)
        .ok_or("the body has no painted skin")?
        .clone();
    let base = world.resource::<Assets<SkinMaterial>>().get(&skin.0);
    let base = base.ok_or("missing material")?.base.clone();
    let plain = MeshMaterial3d(world.resource_mut::<Assets<StandardMaterial>>().add(base));
    let eyes = world
        .get::<bevy_human::HumanDimensions>(human)
        .map_or(Vec3::new(0.0, 1.6, 0.05), |dimensions| {
            dimensions.eye_point()
        });
    let aim = eyes - Vec3::Y * 0.03;
    let fov = 25f32.to_radians();
    let away = height * 0.5 / (fov * 0.5).tan();
    let eye = aim + Vec3::new(0.35, 0.05, 1.0).normalize() * away;
    world.spawn((
        Camera3d::default(),
        Hdr,
        Msaa::Off,
        Tonemapping::AcesFitted,
        RenderTarget::Image(target.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            fov,
            near: 0.05,
            ..default()
        }),
        Transform::from_translation(eye).looking_at(aim, Vec3::Y),
    ));
    for (from, color) in [
        ([-2.4, 2.8, 2.5], [1.0, 0.91, 0.80]),
        ([2.4, 2.5, -2.2], [1.0, 0.80, 0.58]),
        ([-2.5, 2.3, 1.4], [0.64, 0.79, 1.0]),
    ] {
        world.spawn((
            SpotLight {
                color: Color::linear_rgb(color[0], color[1], color[2]),
                intensity: 900_000.0,
                range: 30.0,
                radius: 0.4,
                outer_angle: 0.6,
                inner_angle: 0.4,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_translation(Vec3::from(from)).looking_at(aim, Vec3::Y),
        ));
    }
    let mut results: [Vec<f64>; 3] = Default::default();
    for round in 0..ROUNDS {
        for (draw, results) in DRAWS.iter().zip(&mut results) {
            let mut root = app.world_mut().entity_mut(body);
            root.remove::<(
                MeshMaterial3d<SkinMaterial>,
                MeshMaterial3d<StandardMaterial>,
            )>();
            root.insert(match draw {
                Draw::Nothing => Visibility::Hidden,
                _ => Visibility::Visible,
            });
            match draw {
                Draw::Standard => root.insert(plain.clone()),
                _ => root.insert(skin.clone()),
            };
            for frame in 0..TURN {
                app.update();
                let nanoseconds: Vec<u64> = times.try_iter().collect();
                if round == 0 {
                    std::thread::sleep(Duration::from_millis(15));
                } else if frame >= SETTLE {
                    results.extend(nanoseconds.into_iter().map(|t| t as f64 * 1e-6));
                }
            }
            if round > 0
                && *draw == Draw::Skin
                && let Some(path) = picture.take()
            {
                app.world_mut()
                    .spawn(Screenshot::image(target.clone()))
                    .observe(save_to_disk(path));
                for _ in 0..10 {
                    app.update();
                }
                times.try_iter().count();
            }
        }
    }
    let median = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let [skin, standard, nothing] = results.each_mut().map(median);
    println!(
        "the opaque pass, median of {} frames each",
        results[0].len()
    );
    println!("  without the body       {nothing:.3} ms");
    println!("  a standard material    {:.3} ms more", standard - nothing);
    println!("  the skin               {:.3} ms more", skin - nothing);
    Ok(())
}

/// An app with a renderer and without a window.
fn app(manifests: &[PathBuf]) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(bevy::log::LogPlugin {
                level: bevy::log::Level::ERROR,
                ..default()
            })
            // The render world stays in the app, where the timer reaches it.
            .disable::<PipelinedRenderingPlugin>()
            .disable::<WinitPlugin>(),
    )
    .add_plugins(ScheduleRunnerPlugin::default())
    .insert_resource(HumanPackageRegistry::from_manifests(manifests)?)
    .insert_resource(ClearColor(Color::linear_rgb(0.1, 0.1, 0.12)))
    .insert_resource(GlobalAmbientLight {
        brightness: 700.0,
        ..default()
    })
    .add_plugins(HumanPlugin);
    while app.plugins_state() == PluginsState::Adding {
        std::thread::sleep(Duration::from_millis(1));
    }
    app.finish();
    app.cleanup();
    Ok(app)
}

fn build(app: &mut App, recipe: &HumanRecipe) -> Result<Entity, Box<dyn std::error::Error>> {
    let request = HumanRequest::from_recipe(recipe.clone());
    let human = app.world_mut().spawn(request).id();
    let started = Instant::now();
    loop {
        app.update();
        // The simple form that comes first has no skin shader.
        let complete = app.world().get(human) == Some(&HumanStage::Complete);
        match app.world().get::<HumanBuildState>(human) {
            Some(HumanBuildState::Ready) if complete => return Ok(human),
            Some(HumanBuildState::Failed(error)) => return Err(error.to_string().into()),
            _ if started.elapsed() > Duration::from_secs(180) => return Err("timed out".into()),
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

fn time_the_opaque_pass(app: &mut App) -> Result<Receiver<u64>, Box<dyn std::error::Error>> {
    let (send, times) = channel();
    let render = app
        .get_sub_app_mut(RenderApp)
        .ok_or("this machine has no renderer")?;
    let device = render.world().resource::<RenderDevice>();
    if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return Err("this GPU has no timestamps".into());
    }
    let period = render
        .world()
        .resource::<RenderQueue>()
        .get_timestamp_period();
    if period != 1.0 {
        println!("a tick has {period} ns: multiply the times below by it");
    }
    let device = device.wgpu_device();
    let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: None,
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
    let resolved = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    render
        .insert_resource(Clock {
            queries,
            resolved,
            readback,
            full: false,
            send,
        })
        .add_systems(
            Core3d,
            (
                begin.before(main_opaque_pass_3d),
                end.after(main_opaque_pass_3d),
            ),
        )
        .add_systems(Render, read.in_set(RenderSystems::Cleanup));
    Ok(times)
}

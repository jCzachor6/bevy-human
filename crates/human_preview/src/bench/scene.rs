//! The named scenes, and the run of one of them.
use super::{
    Options,
    gauge::{self, Drawn, Picture},
    report::{Cost, Counts, Footprint, Memory, Part, Scene, Start, Time},
};
use crate::cli::discover_manifests;
use bevy::{
    app::PluginsState,
    camera::{Hdr, RenderTarget},
    core_pipeline::tonemapping::Tonemapping,
    light::CascadeShadowConfigBuilder,
    log::LogPlugin,
    prelude::*,
    render::{
        RenderApp,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{PipelineCache, TextureFormat, TextureUsages},
        renderer::RenderAdapterInfo,
        view::{
            Msaa,
            screenshot::{Screenshot, save_to_disk},
        },
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_human::{
    HumanBuildState, HumanBuildTimes, HumanCharacter, HumanClothMotion, HumanClothMotionStatus,
    HumanDiskCache, HumanFaceMotion, HumanGamePlugin, HumanHairMotion, HumanHairMotionStatus,
    HumanHiddenParts, HumanInspection, HumanLodState, HumanPackageRegistry, HumanPart, HumanPlugin,
    HumanProgressive, HumanRecipe, HumanRequest, HumanResourceLimits, HumanStage,
    human_core::{
        program_time,
        recipe::{self, Animation, RootMotion, Skinning},
    },
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// The heroes of the scenes, in turn.
pub const RECIPES: [&str; 2] = [
    "assets/humans/portrait-maja.human.json",
    "assets/humans/portrait-adam.human.json",
];
const SIZE: [u32; 2] = [1920, 1080];
const SAMPLES: Msaa = Msaa::Sample4;
/// A frame of the measured motion. The start waits for the rest of it, as a game does.
const FRAME: Duration = Duration::from_nanos(16_666_667);
/// Give up when the humans are not ready after this time.
const PATIENCE: Duration = Duration::from_secs(600);
/// The frames after a change that a measurement leaves out.
const WARM_UP: u32 = 6;
/// The different looks in a crowd.
const LOOKS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Name {
    /// The head and the shoulders of one hero fill the picture.
    CloseUp,
    /// One hero from head to foot, walking.
    Hero,
    /// Eight heroes in a line at full detail, walking.
    Line,
    /// A crowd of 100 at the detail that the plugin chooses.
    Crowd,
}

impl Name {
    pub const ALL: [Self; 4] = [Self::CloseUp, Self::Hero, Self::Line, Self::Crowd];

    pub fn text(self) -> &'static str {
        match self {
            Self::CloseUp => "close-up",
            Self::Hero => "hero",
            Self::Line => "line",
            Self::Crowd => "crowd",
        }
    }

    fn humans(self) -> usize {
        match self {
            Self::CloseUp | Self::Hero => 1,
            Self::Line => 8,
            Self::Crowd => 100,
        }
    }

    fn clip(self) -> &'static str {
        match self {
            Self::CloseUp => "ual.core/animations/in_place/Idle_Loop",
            _ => "ual.core/animations/in_place/Walk_Loop",
        }
    }

    fn place(self, index: usize) -> Transform {
        let i = index as f32;
        match self {
            Self::CloseUp | Self::Hero => Transform::default(),
            Self::Line => Transform::from_xyz(0.85 * (i - 3.5), 0.0, 0.0),
            // Rows of ten, each a little off its place, turned in all directions.
            Self::Crowd => {
                let (row, column) = ((index / 10) as f32, (index % 10) as f32);
                let off = |k: f32| (i * k).fract() - 0.5;
                Transform::from_xyz(
                    1.3 * (column - 4.5) + 0.7 * off(0.618_034),
                    0.0,
                    -1.5 * row + 0.8 * off(0.754_878),
                )
                .with_rotation(Quat::from_rotation_y(2.4 * i))
            }
        }
    }

    /// The camera: its vertical angle, and where it stands and looks.
    fn view(self) -> (f32, Transform) {
        let look = |from: Vec3, to: Vec3| Transform::from_translation(from).looking_at(to, Vec3::Y);
        match self {
            Self::CloseUp => (0.35, look(Vec3::new(0.35, 1.6, 1.45), Vec3::Y * 1.5)),
            Self::Hero => (0.45, look(Vec3::new(1.2, 1.3, 4.0), Vec3::Y * 0.88)),
            Self::Line => (0.45, look(Vec3::new(0.0, 1.5, 9.0), Vec3::Y * 0.9)),
            Self::Crowd => (
                0.7,
                look(Vec3::new(0.0, 1.9, 3.4), Vec3::new(0.0, 1.0, -4.0)),
            ),
        }
    }
}

/// The same frames with a part left out. The hair and the garments follow the skin in all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    Still,
    NoHair,
    NoClothes,
    Bare,
    NoShadows,
    Empty,
}

impl Variant {
    const ALL: [Self; 6] = [
        Self::Still,
        Self::NoHair,
        Self::NoClothes,
        Self::Bare,
        Self::NoShadows,
        Self::Empty,
    ];
}

/// The cost of one frame in milliseconds.
#[derive(Clone, Copy, Debug)]
struct Sample {
    main: f64,
    render: f64,
    gpu: Option<f64>,
}

/// The frames of one variant in one round.
#[derive(Clone, Debug, Default)]
struct Round(Vec<Sample>);

impl Round {
    fn cpu(&self) -> f64 {
        let times = self.0.iter().map(|s| s.main + s.render);
        Time::of(times.collect()).median
    }

    fn gpu(&self) -> Option<f64> {
        Some(gpu(&self.0)?.median)
    }
}

/// The time of the GPU over some frames. A frame without a time does not count, but most of them
/// must have one.
fn gpu(samples: &[Sample]) -> Option<Time> {
    let times = samples.iter().filter_map(|s| s.gpu).collect::<Vec<_>>();
    (2 * times.len() > samples.len()).then(|| Time::of(times))
}

struct Stage {
    app: App,
    roots: Vec<Entity>,
    light: Entity,
    picture: Handle<Image>,
}

pub fn measure(name: Name, options: &Options) -> Result<Scene, super::Failure> {
    let recipes = options
        .recipes
        .iter()
        .map(|path| read(path, name))
        .collect::<Result<Vec<_>, String>>()?;
    let manifests = discover_manifests(&options.package_root)?;
    let registry = HumanPackageRegistry::from_manifests(&manifests)?;
    let mut stage = Stage::new(name, registry)?;
    let world = stage.app.world_mut();
    world.insert_resource(HumanProgressive(!options.complete));
    if let Some(folder) = &options.disk {
        world.insert_resource(HumanDiskCache::new(folder, u64::MAX));
    }

    // The scene without humans is complete before the clock starts.
    for _ in 0..30 {
        stage.frame();
    }
    let before = stage.memory();
    let cast = (0..name.humans()).map(|index| {
        let mut recipe = recipes[index % recipes.len()].clone();
        if name == Name::Crowd {
            recipe.face.seed += (index % LOOKS / recipes.len()) as u32;
        }
        (recipe, name.place(index))
    });
    let start = stage.start(name, cast.collect())?;
    if options.start {
        return Ok(Scene {
            name: name.text().into(),
            humans: name.humans(),
            size: SIZE,
            start,
            another: stage.another(name, &recipes[0])?,
            ..Scene::default()
        });
    }
    // The solvers of the hair and of the garments cannot come and go in each round. So the scene
    // stops one after the other, and does all of it twice: a clock that rises while the machine
    // warms up then counts on both sides.
    let several = |stage: &mut Stage| {
        let rounds = 0..options.rounds;
        let rounds = rounds.map(|_| stage.round(options.frames));
        rounds.collect::<Vec<_>>()
    };
    let (mut moving, mut still_hair, mut still) = (Vec::new(), Vec::new(), Vec::new());
    stage.go();
    moving.extend(several(&mut stage));
    let seen = stage.counts();
    let memory = stage.memory();
    let levels = stage.levels();
    let mut notes = stage.notes();
    if let Some(folder) = &options.pictures {
        stage.keep(&folder.join(format!("{}.png", name.text())));
    }
    for again in [true, false] {
        stage.stop::<HumanHairMotion>();
        still_hair.extend(several(&mut stage));
        stage.stop::<HumanClothMotion>();
        still.extend(several(&mut stage));
        if again {
            stage.go();
            moving.extend(several(&mut stage));
        }
    }
    // The other parts come and go while nothing moves by itself.
    let mut rounds = vec![Vec::new(); Variant::ALL.len()];
    let mut counts = [[Counts::default(); 2]; Variant::ALL.len()];
    for _ in 0..options.rounds {
        for (i, variant) in Variant::ALL.into_iter().enumerate() {
            stage.show(variant);
            rounds[i].push(stage.round(options.frames));
            counts[i] = stage.counts();
        }
    }

    stage.show(Variant::Still);
    let another = stage.another(name, &recipes[0])?;

    let all = [&moving, &still_hair, &still].into_iter().chain(&rounds);
    let all = all.flatten().flat_map(|round| &round.0);
    let (frames, missing) = all.fold((0, 0), |(frames, missing), sample| {
        (frames + 1, missing + usize::from(sample.gpu.is_none()))
    });
    if missing > 0 {
        notes.push(format!(
            "the GPU gave no time for {missing} of {frames} frames"
        ));
    }
    let cost = |rounds: &[Round], [camera, shadows]: [Counts; 2]| {
        let samples = rounds.iter().flat_map(|round| round.0.iter().copied());
        let samples = samples.collect::<Vec<_>>();
        Cost {
            main: Time::of(samples.iter().map(|s| s.main).collect()),
            render: Time::of(samples.iter().map(|s| s.render).collect()),
            gpu: gpu(&samples),
            camera,
            shadows,
        }
    };
    let part = |name: &str, with: Variant, without: Variant| {
        let [with, without] = [with, without].map(|v| v as usize);
        let sum = |i: usize| {
            let [camera, shadows] = counts[i];
            [
                camera.draws + shadows.draws,
                camera.triangles + shadows.triangles,
            ]
        };
        let [a, b] = [sum(with), sum(without)];
        Part {
            draws: a[0].saturating_sub(b[0]),
            triangles: a[1].saturating_sub(b[1]),
            ..added(name, &rounds[with], &rounds[without])
        }
    };
    let parts = vec![
        part("body and face", Variant::Bare, Variant::Empty),
        part("clothes", Variant::Still, Variant::NoClothes),
        part("hair", Variant::Still, Variant::NoHair),
        added("garment motion", &still_hair, &still),
        added("hair motion", &moving, &still_hair),
        part("shadows", Variant::Still, Variant::NoShadows),
    ];
    let adapter = stage.app.sub_app(RenderApp).world();
    let adapter = adapter.resource::<RenderAdapterInfo>();
    let empty = Variant::Empty as usize;
    Ok(Scene {
        name: name.text().into(),
        humans: name.humans(),
        levels,
        size: SIZE,
        samples: SAMPLES.samples(),
        adapter: format!("{} ({:?})", adapter.name, adapter.backend),
        start,
        another,
        whole: cost(&moving, seen),
        empty: cost(&rounds[empty], counts[empty]),
        parts,
        memory: Memory {
            images: memory[0].saturating_sub(before[0]),
            meshes: memory[1].saturating_sub(before[1]),
        },
        notes,
    })
}

/// What a part adds: the median of the differences between rounds that lie side by side.
fn added(name: &str, with: &[Round], without: &[Round]) -> Part {
    let pairs = || with.iter().zip(without);
    let cpu = pairs().map(|(a, b)| a.cpu() - b.cpu()).collect();
    let gpu = pairs().map(|(a, b)| Some(a.gpu()? - b.gpu()?));
    Part {
        name: name.into(),
        cpu: Time::of(cpu).median,
        gpu: gpu.collect::<Option<Vec<_>>>().map(|v| Time::of(v).median),
        draws: 0,
        triangles: 0,
    }
}

/// Read a recipe and give it the clip of the scene and all of its motion.
fn read(path: &Path, name: Name) -> Result<recipe::HumanRecipe, String> {
    let fail = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| fail(&e))?;
    let recipe = HumanRecipe::from_json(&text).map_err(|e| fail(&e))?;
    let mut recipe = recipe.into_recipe();
    // Every scene shows adults. A smaller value mixes in the shape of a child.
    recipe.body.age = recipe.body.age.max(0.5);
    let rig = recipe.rig.as_mut().ok_or("the recipe has no rig")?;
    if name == Name::Crowd {
        rig.skinning = Skinning::Gpu4;
    }
    recipe.physics.cloth.enabled = true;
    if let Some(hair) = &mut recipe.hair {
        hair.motion = true;
    }
    recipe.pose.body_units.clear();
    recipe.pose.animation = Some(Animation {
        asset: name.clip().parse().map_err(|e| fail(&e))?,
        time_seconds: 0.0,
        speed: 1.0,
        looping: true,
        root_motion: RootMotion::InPlace,
    });
    Ok(recipe)
}

/// The same human with another body, face and skin, in the same clothes.
fn another(recipe: &recipe::HumanRecipe) -> recipe::HumanRecipe {
    let mut other = recipe.clone();
    other.face.seed = other.face.seed.wrapping_add(1);
    other.skin.seed = other.skin.seed.map(|seed| seed.wrapping_add(1));
    let weight = &mut other.body.weight;
    *weight += if *weight < 0.5 { 0.1 } else { -0.1 };
    other
}

impl Stage {
    fn new(name: Name, registry: HumanPackageRegistry) -> Result<Self, String> {
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                // The values go to the output. A note tells what a warning would.
                .disable::<LogPlugin>()
                .disable::<WinitPlugin>()
                // The app and the renderer take turns, so each has its own time.
                .disable::<PipelinedRenderingPlugin>(),
        )
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
        .insert_resource(registry)
        // A line of heroes at full detail needs more than the default.
        .insert_resource(HumanResourceLimits {
            image_bytes: 6 << 30,
            mesh_bytes: 3 << 30,
            ..default()
        })
        .add_plugins((HumanPlugin, HumanGamePlugin, gauge::plugin));
        let began = Instant::now();
        while app.plugins_state() == PluginsState::Adding {
            bevy::tasks::tick_global_task_pools_on_main_thread();
            if began.elapsed() > Duration::from_secs(60) {
                return Err("the renderer did not start".into());
            }
        }
        app.finish();
        app.cleanup();

        let world = app.world_mut();
        let [wide, high] = SIZE;
        let mut image = Image::new_target_texture(wide, high, TextureFormat::Rgba8UnormSrgb, None);
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let picture = world.resource_mut::<Assets<Image>>().add(image);
        world.insert_resource(Picture(picture.clone()));
        let (fov, camera) = name.view();
        world.spawn((
            Camera3d::default(),
            Hdr,
            Tonemapping::TonyMcMapface,
            SAMPLES,
            RenderTarget::Image(picture.clone().into()),
            Projection::Perspective(PerspectiveProjection { fov, ..default() }),
            camera,
        ));
        let light = world
            .spawn((
                DirectionalLight {
                    illuminance: 9_000.0,
                    shadow_maps_enabled: true,
                    ..default()
                },
                CascadeShadowConfigBuilder {
                    first_cascade_far_bound: 3.0,
                    maximum_distance: 30.0,
                    ..default()
                }
                .build(),
                Transform::from_xyz(2.0, 4.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
            ))
            .id();
        world.insert_resource(GlobalAmbientLight {
            brightness: 400.0,
            ..default()
        });
        let floor = world
            .resource_mut::<Assets<Mesh>>()
            .add(Plane3d::default().mesh().size(60.0, 60.0));
        let stone = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(Color::srgb(0.42, 0.42, 0.4));
        world.spawn((Mesh3d(floor), MeshMaterial3d(stone)));
        Ok(Self {
            app,
            roots: Vec::new(),
            light,
            picture,
        })
    }

    /// Run one frame and wait for the GPU.
    fn frame(&mut self) -> Sample {
        let begin = Instant::now();
        let apps = self.app.sub_apps_mut();
        apps.main.run_default_schedule();
        let middle = Instant::now();
        apps.update_subapp_by_label(RenderApp);
        apps.main.world_mut().clear_trackers();
        let drawn = *self.app.sub_app(RenderApp).world().resource::<Drawn>();
        let given = drawn.given.unwrap_or(middle);
        let milliseconds = |time: Duration| time.as_secs_f64() * 1e3;
        Sample {
            main: milliseconds(middle - begin),
            render: milliseconds(given.saturating_duration_since(middle)),
            gpu: drawn.gpu,
        }
    }

    /// Ask for humans and take the time until the first picture with all of them.
    /// A second human in a scene of one.
    fn another(
        &mut self,
        name: Name,
        recipe: &recipe::HumanRecipe,
    ) -> Result<Option<Start>, String> {
        let place = Transform::from_xyz(0.9, 0.0, -0.4);
        (name.humans() == 1)
            .then(|| self.start(name, vec![(another(recipe), place)]))
            .transpose()
    }

    fn start(
        &mut self,
        name: Name,
        cast: Vec<(recipe::HumanRecipe, Transform)>,
    ) -> Result<Start, String> {
        let programs = program_time::spent();
        let known = self.roots.len();
        let request = Instant::now();
        for (index, (recipe, place)) in cast.into_iter().enumerate() {
            let human = HumanRequest::from_recipe(recipe);
            let mut root = self.app.world_mut().spawn((human, place));
            if name == Name::Crowd {
                root.insert(HumanCharacter::npc());
            } else {
                root.insert(HumanFaceMotion {
                    blink: true,
                    seed: Some(index as u32),
                    ..default()
                });
            }
            self.roots.push(root.id());
        }
        let elapsed = || request.elapsed().as_secs_f64() * 1e3;
        let mut start = Start::default();
        let mut there = [false; 2];
        loop {
            let begin = Instant::now();
            let sample = self.frame();
            start.longest_app = start.longest_app.max(sample.main);
            start.longest_renderer = start.longest_renderer.max(sample.render);
            // The frame that ended just now has the humans that were there before it.
            let compiled = self.compiled();
            let seen = [&mut start.first, &mut start.all];
            for (seen, there) in seen.into_iter().zip(there) {
                if *seen == 0.0 && there && compiled {
                    *seen = elapsed();
                }
            }
            let stages = self.stages(known)?;
            there = [
                stages.iter().any(Option::is_some),
                stages.iter().all(Option::is_some),
            ];
            if there[1] && start.first_steps.is_empty() {
                start.first_steps = self.steps(known);
            }
            let complete = stages
                .iter()
                .all(|stage| *stage == Some(HumanStage::Complete));
            if start.ready == 0.0 && complete {
                start.ready = elapsed();
            } else if start.ready > 0.0 && compiled {
                // The frame that ended just now has all humans with all of their shaders.
                start.picture = elapsed();
                break;
            }
            if request.elapsed() > PATIENCE {
                return Err("the humans were not ready in time".into());
            }
            std::thread::sleep(FRAME.saturating_sub(begin.elapsed()));
        }
        let spent = program_time::spent();
        let milliseconds = |time: Duration| time.as_secs_f64() * 1e3;
        start.programs = milliseconds(spent.wall - programs.wall);
        start.programs_total = milliseconds(spent.total - programs.total);
        start.program_runs = spent.runs - programs.runs;
        start.memory = Footprint::of_this_process();
        start.stages = self.steps(known);
        Ok(start)
    }

    /// The steps of the build that took longest: it did the work that others find in the caches.
    fn steps(&self, known: usize) -> Vec<(String, f64)> {
        let world = self.app.world();
        let times = self.roots[known..].iter();
        let times = times.filter_map(|root| world.get::<HumanBuildTimes>(*root));
        let steps = times.map(|times| times.stages());
        let longest =
            steps.max_by_key(|steps| steps.iter().map(|(_, time)| *time).sum::<Duration>());
        let steps = longest.into_iter().flatten();
        steps
            .map(|(name, time)| (name.into(), time.as_secs_f64() * 1e3))
            .collect()
    }

    /// What is there of each human that was asked for after the first ones.
    fn stages(&self, known: usize) -> Result<Vec<Option<HumanStage>>, String> {
        let world = self.app.world();
        let stage = |root: &Entity| match world.get::<HumanBuildState>(*root) {
            Some(HumanBuildState::Ready) => Ok(world.get::<HumanStage>(*root).copied()),
            Some(HumanBuildState::Failed(error)) => Err(error.to_string()),
            _ => Ok(None),
        };
        self.roots[known..].iter().map(stage).collect()
    }

    /// Whether no shader is on its way.
    fn compiled(&self) -> bool {
        let render = self.app.sub_app(RenderApp).world();
        let cache = render.resource::<PipelineCache>();
        cache.waiting_pipelines().next().is_none()
    }

    /// Whether everything that can move does.
    fn moves(&self) -> bool {
        let world = self.app.world();
        self.compiled()
            && self.roots.iter().all(|root| {
                world.get::<HumanHairMotionStatus>(*root) != Some(&HumanHairMotionStatus::Pending)
                    && world.get::<HumanClothMotionStatus>(*root)
                        != Some(&HumanClothMotionStatus::Pending)
            })
    }

    fn round(&mut self, frames: u32) -> Round {
        for _ in 0..WARM_UP {
            self.frame();
        }
        Round((0..frames).map(|_| self.frame()).collect())
    }

    fn show(&mut self, variant: Variant) {
        let world = self.app.world_mut();
        for root in &self.roots {
            let clothes = world.get::<HumanInspection>(*root).map(|human| {
                let worn = human.outfit.attachments.keys().cloned();
                worn.map(HumanPart::Attachment).collect::<Vec<_>>()
            });
            let mut hidden = HumanHiddenParts::default();
            if matches!(variant, Variant::NoHair | Variant::Bare) {
                hidden.hide(HumanPart::Hair);
                hidden.hide(HumanPart::Beard);
            }
            if matches!(variant, Variant::NoClothes | Variant::Bare) {
                clothes
                    .into_iter()
                    .flatten()
                    .for_each(|part| hidden.hide(part));
            }
            let visible = match variant {
                Variant::Empty => Visibility::Hidden,
                _ => Visibility::Inherited,
            };
            world.entity_mut(*root).insert((hidden, visible));
        }
        if let Some(mut light) = world.get_mut::<DirectionalLight>(self.light) {
            light.shadow_maps_enabled = variant != Variant::NoShadows;
        }
    }

    /// Let the hair and the garments move, and find their folds.
    fn go(&mut self) {
        for root in &self.roots {
            let mut root = self.app.world_mut().entity_mut(*root);
            root.insert((HumanHairMotion::default(), HumanClothMotion));
        }
        let began = Instant::now();
        loop {
            self.frame();
            if self.moves() || began.elapsed() > Duration::from_secs(60) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..120 {
            self.frame();
        }
    }

    /// Let the hair or the garments follow the skin.
    fn stop<Motion: Component>(&mut self) {
        for root in &self.roots {
            self.app.world_mut().entity_mut(*root).remove::<Motion>();
        }
        for _ in 0..30 {
            self.frame();
        }
    }

    fn counts(&mut self) -> [Counts; 2] {
        let render = self.app.sub_app_mut(RenderApp).world_mut();
        gauge::surfaces(render).map(|seen| Counts {
            surfaces: seen.surfaces,
            draws: seen.meshes,
            triangles: seen.triangles,
        })
    }

    fn memory(&self) -> [u64; 2] {
        gauge::memory(self.app.sub_app(RenderApp).world())
    }

    fn levels(&self) -> [usize; 4] {
        let mut levels = [0; 4];
        for root in &self.roots {
            let state = self.app.world().get::<HumanLodState>(*root);
            levels[state.map_or(0, |state| state.active as usize)] += 1;
        }
        levels
    }

    fn notes(&self) -> Vec<String> {
        let world = self.app.world();
        let mut notes = Vec::new();
        for root in &self.roots {
            if let Some(HumanClothMotionStatus::Skinned(reason)) = world.get(*root) {
                notes.push(format!("garments follow the skin: {reason}"));
            }
            if let Some(HumanHairMotionStatus::Skinned(reason)) = world.get(*root) {
                notes.push(format!("hair follows the skin: {reason}"));
            }
        }
        let count = |moving: fn(&World, Entity) -> bool| {
            self.roots
                .iter()
                .filter(|root| moving(world, **root))
                .count()
        };
        let cloth = count(|world, root| {
            let status = world.get::<HumanClothMotionStatus>(root);
            matches!(status, Some(HumanClothMotionStatus::Simulated { .. }))
        });
        let hair = count(|world, root| {
            let status = world.get::<HumanHairMotionStatus>(root);
            matches!(status, Some(HumanHairMotionStatus::Simulated { .. }))
        });
        notes.push(format!("garments move on {cloth} humans, hair on {hair}"));
        notes.sort();
        notes.dedup();
        notes
    }

    /// Write the picture of the scene to a file.
    fn keep(&mut self, path: &Path) {
        let _ = std::fs::remove_file(path);
        self.app
            .world_mut()
            .spawn(Screenshot::image(self.picture.clone()))
            .observe(save_to_disk(PathBuf::from(path)));
        let began = Instant::now();
        while !path.exists() && began.elapsed() < Duration::from_secs(20) {
            self.frame();
        }
    }
}

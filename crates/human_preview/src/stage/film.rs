//! Runs a script: builds the actors, lets the motion settle, and draws the frames.
use super::{
    backdrop,
    cli::{Options, Output},
    encode::{Frame, Writer},
    look,
    script::{Framing, Gaze, Script, Shot},
    set,
};
use crate::cli::discover_manifests;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::{Hdr, RenderTarget},
    core_pipeline::prepass::{DepthPrepass, NormalPrepass},
    light::DirectionalLightShadowMap,
    pbr::{ContactShadows, ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel},
    post_process::dof::{DepthOfField, DepthOfFieldMode},
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{TextureFormat, TextureUsages},
        view::{
            Msaa,
            screenshot::{Screenshot, ScreenshotCaptured},
        },
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanCharacter, HumanDiagnostics, HumanDimensions,
    HumanDiskCache, HumanFaceMotion, HumanFacialPose, HumanGamePlugin, HumanInspection,
    HumanLocomotion, HumanLod, HumanLodLevel, HumanLodState, HumanMotion, HumanMotionSet,
    HumanPackageRegistry, HumanPartner, HumanPlaybackSet, HumanPlugin, HumanProgressive,
    HumanRecipe, HumanRequest, HumanResourceLimits, HumanSet, HumanSkeleton, HumanStage,
    human_core::{
        face::FaceKind,
        recipe::{Animation, RootMotion},
    },
};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

/// Without a clip of its own a standing human plays this.
const IDLE: &str = "ual.core/animations/in_place/Idle_Loop";
/// Give up when the actors are not ready after this time.
const BUILD_TIMEOUT: Duration = Duration::from_secs(300);
/// The least number of frames before the first picture. The light, the shadows and the
/// occlusion need some frames to be complete.
const WARM_UP: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Building,
    /// The motion runs until the first picture; the number of frames that remain.
    Settling(u32),
    Rolling,
    /// The stage is empty for some frames, before a film that shows how the actors appear.
    Empty(u32),
    /// The film runs in real time.
    Live,
    /// Every picture is requested. Wait for the last ones.
    Finishing,
}

/// The script time of the current frame, for everything on the stage that moves by itself.
#[derive(Resource, Default)]
pub(super) struct StageTime(pub f32);

#[derive(Resource)]
struct Film {
    script: Script,
    probes: bool,
    /// The time of the first picture in the script.
    start: f32,
    pictures: u32,
    /// The time between two frames.
    step: f32,
    scale: u32,
    actors: Vec<Entity>,
    /// The recipes of actors that nobody asked for yet.
    waiting: Vec<HumanRecipe>,
    camera: Entity,
    target: Handle<Image>,
    state: State,
    /// The script time of the current frame.
    time: f32,
    requested: u32,
    /// The pictures that are with the writer, and those that came before their turn.
    received: u32,
    early: BTreeMap<u32, Frame>,
    /// How often each picture is in the film: more than once where the stage was too slow for the
    /// real time.
    repeats: Vec<u32>,
    /// The last picture whose frame has ended, in a film in real time.
    there: usize,
    /// What is told about each actor of a film that shows how they appear.
    told: Vec<Option<HumanStage>>,
    writer: Writer,
    /// The head that the camera follows: a point that lags a little behind the eyes.
    followed: Option<Vec3>,
    began: Instant,
}

pub(super) fn shoot(
    script: Script,
    output: Output,
    options: Options,
) -> Result<(), Box<dyn std::error::Error>> {
    let still = matches!(output, Output::Still { .. });
    let scale = options.supersample.unwrap_or(if still { 3 } else { 2 });
    let (start, pictures) = match output {
        Output::Still { at } => (at, 1),
        Output::Film => (0.0, (script.seconds * script.fps as f32).round() as u32),
    };
    if pictures == 0 {
        return Err("the film has no length: set `seconds`".into());
    }
    let step = 1.0 / if still { 60.0 } else { script.fps as f32 };
    let recipes = script
        .actors
        .iter()
        .map(|actor| recipe(&actor.recipe, actor))
        .collect::<Result<Vec<_>, _>>()?;
    let manifests = discover_manifests(&options.package_root)?;
    let registry = HumanPackageRegistry::from_manifests(&manifests)?
        .with_variant_limit(recipes.len().max(8))
        .with_skin_memory(0);
    // A film in real time must not wait for the encoder.
    let queue = if script.appears { pictures as usize } else { 3 };
    let writer = Writer::new(
        options.output.clone(),
        script.size,
        scale,
        script.fps,
        queue,
    )?;

    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            // The first picture must not wait for a shader.
            .set(RenderPlugin {
                synchronous_pipeline_compilation: !script.appears,
                ..default()
            })
            .disable::<WinitPlugin>(),
    )
    .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO))
    .insert_resource(if script.appears {
        TimeUpdateStrategy::Automatic
    } else {
        // The clock stands still while the actors get ready. This takes another number of frames in each run,
        // and what moves in them would give another film. Only an actor who walks needs the ticks to get ready.
        let ticks = script.actors.iter().any(|actor| actor.walks);
        TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(if ticks { step } else { 0.0 }))
    })
    .insert_resource(HumanProgressive(script.progressive))
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(DirectionalLightShadowMap { size: 4096 })
    .insert_resource(registry)
    // A line of heroes at full detail.
    .insert_resource(HumanResourceLimits {
        max_active_builds: 3,
        max_uploads_per_frame: 1024,
        max_commits_per_frame: 64,
        image_bytes: 6 << 30,
        mesh_bytes: 3 << 30,
    })
    .add_plugins((HumanPlugin, HumanGamePlugin, backdrop::plugin));
    #[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
    app.insert_resource(bevy_human::HumanWind(Vec3::from(script.wind)));
    if let Some(folder) = &script.disk {
        app.insert_resource(HumanDiskCache::new(folder, u64::MAX));
    }

    let film = Film {
        probes: options.probes,
        start,
        pictures,
        step,
        scale,
        actors: Vec::new(),
        waiting: Vec::new(),
        camera: Entity::PLACEHOLDER,
        target: Handle::default(),
        state: State::Building,
        time: start,
        requested: 0,
        received: 0,
        early: BTreeMap::new(),
        repeats: Vec::new(),
        there: 0,
        told: Vec::new(),
        writer,
        followed: None,
        began: Instant::now(),
        script,
    };
    let mut recipes = Some(recipes);
    // The plugins add required components until the app runs, so nothing is spawned before.
    let setup = move |world: &mut World| {
        world.resource_scope(|world, mut film: Mut<Film>| {
            let recipes = recipes.take().unwrap_or_default();
            let set = film.set(world);
            // A film of the appearing actors asks for them when the empty stage is there.
            let set = set.and_then(|()| match film.script.appears {
                true => {
                    film.waiting = recipes;
                    film.state = State::Empty(WARM_UP);
                    Ok(())
                }
                false => film.cast(world, recipes),
            });
            if let Err(error) = set {
                eprintln!("{error}");
                world.write_message(AppExit::error());
            }
        });
    };
    app.insert_resource(film)
        .init_resource::<StageTime>()
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (direct.after(HumanSet::Commit), set::animate).chain(),
        )
        // The camera and the eyes follow the pose of this frame.
        .add_systems(
            PostUpdate,
            (turn_heads, frame)
                .chain()
                .after(HumanPlaybackSet::Animation)
                .before(HumanPlaybackSet::Face),
        );
    // `run` takes the app, so the film ends and reports its errors inside it.
    if app.run().is_error() {
        return Err("the stage stopped before the last picture".into());
    }
    println!("{}", options.output.display());
    Ok(())
}

/// Read the recipe of an actor and give it the clip of the script.
fn recipe(path: &Path, actor: &super::script::Actor) -> Result<HumanRecipe, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut recipe = HumanRecipe::from_json(&text)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_recipe();
    if recipe.rig.is_none() {
        return Ok(recipe);
    }
    let clip = match &actor.clip {
        Some(clip) => Some(clip.as_str()),
        // A pose of the recipe excludes a clip.
        None if recipe.pose.animation.is_none() && recipe.pose.body_units.is_empty() => Some(IDLE),
        None => None,
    };
    if let Some(clip) = clip {
        recipe.pose.body_units.clear();
        recipe.pose.animation = Some(Animation {
            asset: clip.parse().map_err(|e| format!("the clip {clip}: {e}"))?,
            time_seconds: 0.0,
            speed: f64::from(actor.speed),
            looping: true,
            root_motion: RootMotion::InPlace,
        });
    }
    if !actor.faces.is_empty() {
        recipe.pose.expression = None;
        recipe.pose.face_units.clear();
    }
    Ok(recipe)
}

/// Advance the film by one frame.
fn direct(world: &mut World) {
    world.resource_scope(|world, mut film: Mut<Film>| {
        let film = &mut *film;
        if let Err(error) = film.advance(world) {
            eprintln!("{error}");
            world.write_message(AppExit::error());
        }
        world.resource_mut::<StageTime>().0 = film.moment();
    });
}

impl Film {
    /// Spawn the camera and the light.
    fn set(&mut self, world: &mut World) -> Result<(), String> {
        let [width, height] = self.script.size.map(|n| n * self.scale);
        let format = TextureFormat::Rgba8UnormSrgb;
        let mut image = Image::new_target_texture(width, height, format, None);
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        self.target = world.resource_mut::<Assets<Image>>().add(image);
        self.camera = world
            .spawn((
                Camera3d::default(),
                Hdr,
                RenderTarget::Image(self.target.clone().into()),
                Msaa::Off,
                DepthPrepass,
                NormalPrepass,
                ScreenSpaceAmbientOcclusion {
                    quality_level: ScreenSpaceAmbientOcclusionQualityLevel::Ultra,
                    radius: 0.32,
                    constant_object_thickness: 0.12,
                },
                // For seams and folds only. A longer march lets the nose shade the cheek.
                ContactShadows {
                    linear_steps: 16,
                    thickness: 0.006,
                    length: 0.012,
                },
                Transform::default(),
            ))
            .id();
        let backdrop = self.script.backdrop.as_deref();
        let lamps = &self.script.lamps;
        look::dress(world, self.camera, self.script.look, backdrop, lamps)?;
        if let Some(platform) = self.script.platform {
            set::platform(world, platform)?;
        }
        if self.probes {
            look::probes(world, Vec3::from(self.script.actors[0].at));
        }
        Ok(())
    }

    /// Ask for the actors.
    fn cast(&mut self, world: &mut World, recipes: Vec<HumanRecipe>) -> Result<(), String> {
        for (actor, recipe) in self.script.actors.iter().zip(recipes) {
            let (at, yaw) = actor.place(self.start);
            let turn = Quat::from_rotation_y(yaw.to_radians());
            let rigged = recipe.rig.is_some();
            let mut entity = world.spawn((
                HumanRequest::from_recipe(recipe),
                Transform::from_translation(at).with_rotation(turn),
                Visibility::Visible,
            ));
            if rigged {
                entity.insert(HumanFaceMotion {
                    blink: actor.blink.is_some(),
                    seed: actor.blink,
                    ..default()
                });
            }
            if actor.walks {
                let level = HumanLod::Fixed(HumanLodLevel::L0);
                entity.insert((HumanCharacter::player(), HumanMotionSet::people(), level));
            }
            if let Some(level) = actor.lod {
                let level = HumanLodLevel::ALL
                    .get(level as usize)
                    .ok_or("a detail level is 0 to 3")?;
                entity
                    .insert_if_new(HumanCharacter::npc())
                    .insert(HumanLod::Fixed(*level));
            }
            self.actors.push(entity.id());
        }
        for (actor, entity) in self.script.actors.iter().zip(&self.actors) {
            if let Some(partner) = actor.partner {
                let partner = self
                    .actors
                    .get(partner)
                    .ok_or("a partner is not in the script")?;
                world.entity_mut(*entity).insert(HumanPartner(*partner));
            }
        }
        Ok(())
    }

    fn advance(&mut self, world: &mut World) -> Result<(), String> {
        match self.state {
            State::Building => {
                if self.began.elapsed() > BUILD_TIMEOUT {
                    return Err("the actors were not ready in time".into());
                }
                if self.ready(world)? {
                    self.begin(world);
                }
            }
            State::Settling(frames) => {
                self.time += self.step;
                self.state = match frames {
                    0 | 1 => State::Rolling,
                    _ => State::Settling(frames - 1),
                };
            }
            State::Rolling => {
                if self.requested > 0 {
                    self.time += self.step;
                }
            }
            State::Empty(0) => {
                let recipes = std::mem::take(&mut self.waiting);
                self.cast(world, recipes)?;
                self.told = vec![None; self.actors.len()];
                self.began = Instant::now();
                self.state = State::Live;
            }
            State::Empty(frames) => self.state = State::Empty(frames - 1),
            State::Live => {
                let before = self.time;
                self.time = self.began.elapsed().as_secs_f32();
                if self.time - before > 0.05 {
                    println!(
                        "{:.2} s: a frame of {:.0} ms",
                        self.time,
                        (self.time - before) * 1e3
                    );
                }
                self.tell(world);
            }
            State::Finishing => {
                self.write()?;
                let written = self.repeats.len() as u32;
                if self.received
                    == if self.script.appears {
                        written
                    } else {
                        self.pictures
                    }
                {
                    self.writer.finish()?;
                    world.write_message(AppExit::Success);
                } else if self.began.elapsed() > BUILD_TIMEOUT {
                    return Err("a picture did not arrive".into());
                }
            }
        }
        for (entity, actor) in self.actors.iter().zip(&self.script.actors) {
            if !actor.faces.is_empty()
                && let Some(mut face) = world.get_mut::<HumanFacialPose>(*entity)
            {
                face.layer.set_values(actor.face(self.moment()));
            }
            if !actor.moves.is_empty()
                && let Some(mut transform) = world.get_mut::<Transform>(*entity)
            {
                let time = self.moment();
                let (at, yaw) = actor.place(time);
                transform.translation = at;
                transform.rotation = Quat::from_rotation_y(yaw.to_radians());
                if let Some(mut motion) = world.get_mut::<HumanMotion>(*entity) {
                    motion.velocity = (actor.place(time + self.step).0 - at) / self.step;
                    // Above its floor it is in a jump.
                    motion.grounded = at.y < actor.at[1] + 0.005;
                }
            }
        }
        match self.state {
            State::Rolling => self.take(world),
            State::Live => {
                let due = ((self.time / self.step) as u32 + 1).min(self.pictures);
                let missing = due - self.repeats.iter().sum::<u32>();
                if missing > 0 {
                    // The picture of a frame is there when the frame has ended. Until then the one
                    // before it stays, so the film shows nothing before somebody could see it.
                    match self.repeats.get_mut(self.there) {
                        Some(there) => {
                            *there += missing;
                            self.repeats.push(0);
                        }
                        None => self.repeats.push(missing),
                    }
                }
                self.there = self.requested.saturating_sub(1) as usize;
                if missing > 0 {
                    self.take(world);
                }
                if due == self.pictures {
                    self.state = State::Finishing;
                    self.began = Instant::now();
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Print when each actor reaches a stage.
    fn tell(&mut self, world: &World) {
        for ((entity, told), actor) in self
            .actors
            .iter()
            .zip(&mut self.told)
            .zip(&self.script.actors)
        {
            let stage = world.get::<HumanStage>(*entity).copied();
            if stage != *told {
                *told = stage;
                println!(
                    "{:.2} s: {} is {stage:?}",
                    self.time,
                    actor.recipe.display()
                );
            }
        }
    }

    /// The script time of the current frame. Before the first picture of a film that repeats, it is
    /// the end of the film.
    fn moment(&self) -> f32 {
        if self.script.loops {
            self.time.rem_euclid(self.script.seconds.max(self.step))
        } else {
            self.time
        }
    }

    fn ready(&self, world: &World) -> Result<bool, String> {
        for (entity, actor) in self.actors.iter().zip(&self.script.actors) {
            match world.get::<HumanBuildState>(*entity) {
                Some(HumanBuildState::Ready) => {
                    if world.get(*entity) != Some(&HumanStage::Complete) {
                        return Ok(false);
                    }
                }
                Some(HumanBuildState::Failed(error)) => {
                    return Err(format!("{}: {error}", actor.recipe.display()));
                }
                _ => return Ok(false),
            }
            if let Some(level) = actor.lod {
                let state = world.get::<HumanLodState>(*entity);
                if state.is_none_or(|s| s.active as u8 != level) {
                    return Ok(false);
                }
            }
            let plays = |motion: &HumanLocomotion| motion.playing.is_some();
            if actor.walks && !world.get(*entity).is_some_and(plays) {
                return Ok(false);
            }
            #[cfg(feature = "hair-motion")]
            if world.get::<bevy_human::HumanHairMotionStatus>(*entity)
                == Some(&bevy_human::HumanHairMotionStatus::Pending)
            {
                return Ok(false);
            }
            #[cfg(feature = "cloth-motion")]
            match world.get::<bevy_human::HumanClothMotionStatus>(*entity) {
                Some(bevy_human::HumanClothMotionStatus::Pending) => return Ok(false),
                Some(bevy_human::HumanClothMotionStatus::Skinned(reason)) => {
                    eprintln!(
                        "{}: the garments stand still: {reason}",
                        actor.recipe.display()
                    );
                }
                _ => {}
            }
        }
        Ok(true)
    }

    /// All actors are there. Start the clips so far ahead that they reach their first time
    /// with the first picture.
    fn begin(&mut self, world: &mut World) {
        let frames = ((self.script.settle / self.step).ceil() as u32).max(WARM_UP);
        let ahead = frames as f32 * self.step;
        for (entity, actor) in self.actors.iter().zip(&self.script.actors) {
            if let Some(mut animation) = world.get_mut::<HumanAnimation>(*entity) {
                let length = animation.clip.duration.max(1e-3);
                let time = actor.time + (self.start - ahead) * actor.speed;
                animation.seek(time.rem_euclid(length));
            }
            for warning in world
                .get::<HumanDiagnostics>(*entity)
                .into_iter()
                .flat_map(|d| &d.warnings)
            {
                eprintln!("{}: {warning}", actor.recipe.display());
            }
        }
        self.time = self.start - ahead;
        self.state = State::Settling(frames);
        let step = Duration::from_secs_f32(self.step);
        world.insert_resource(TimeUpdateStrategy::ManualDuration(step));
    }

    /// Request the picture of this frame.
    fn take(&mut self, world: &mut World) {
        let index = self.requested;
        self.requested += 1;
        world.spawn(Screenshot::image(self.target.clone())).observe(
            move |captured: On<ScreenshotCaptured>,
                  mut film: ResMut<Film>,
                  mut exit: MessageWriter<AppExit>| {
                if let Err(error) = film.receive(index, &captured.image) {
                    eprintln!("{error}");
                    exit.write(AppExit::error());
                }
            },
        );
        if self.requested == self.pictures {
            self.state = State::Finishing;
            self.began = Instant::now();
        }
    }

    /// Give a picture to the writer. Each one is read back by a task of its own, so a later one
    /// can come first: it waits for its turn.
    fn receive(&mut self, index: u32, image: &Image) -> Result<(), String> {
        let whole = [image.width(), image.height()] == self.script.size.map(|n| n * self.scale);
        let rgba = image.data.clone().filter(|_| whole);
        let frame = Frame {
            width: image.width() as usize,
            rgba: rgba.ok_or("a picture has no pixels")?,
        };
        self.early.insert(index, frame);
        self.write()
    }

    /// Write the pictures whose turn it is. In a film in real time the next picture tells how long
    /// one stays.
    fn write(&mut self) -> Result<(), String> {
        let known = !self.script.appears || matches!(self.state, State::Finishing);
        while known || (self.received as usize) < self.there {
            let Some(frame) = self.early.remove(&self.received) else {
                break;
            };
            let repeats = self.repeats.get(self.received as usize);
            self.received += 1;
            for _ in 0..repeats.copied().unwrap_or(1) {
                if !self.writer.send(frame.clone()) {
                    self.writer.finish()?;
                    return Err("the writer stopped".into());
                }
            }
        }
        Ok(())
    }
}

/// The eyes of an actor in its rest pose, in the space of its root.
fn rest_eyes(human: &HumanInspection) -> Option<Vec3> {
    let eyes = FaceKind::Eyes.asset();
    let part = human
        .generated
        .attachments
        .iter()
        .find(|part| part.asset == eyes)?;
    let points = &part.geometry.positions;
    (!points.is_empty()).then(|| points.iter().sum::<Vec3>() / points.len() as f32)
}

type Heads<'w, 's> = Query<
    'w,
    's,
    (
        &'static Transform,
        Option<&'static HumanInspection>,
        Option<&'static HumanSkeleton>,
        Option<&'static HumanDimensions>,
    ),
    Without<Camera3d>,
>;

/// The point between the eyes of an actor in the pose of this frame.
fn eyes(root: Entity, heads: &Heads, transforms: &TransformHelper) -> Option<Vec3> {
    let (place, human, skeleton, dimensions) = heads.get(root).ok()?;
    let rest = human
        .and_then(rest_eyes)
        .or_else(|| dimensions.map(HumanDimensions::eye_point))?;
    let posed = skeleton.and_then(|skeleton| {
        let head = skeleton.names.iter().position(|name| name == "Head")?;
        let global = transforms
            .compute_global_transform(skeleton.joints[head])
            .ok()?;
        Some(
            global
                .affine()
                .transform_point3(skeleton.inverse_binds[head].transform_point3(rest)),
        )
    });
    Some(posed.unwrap_or_else(|| place.transform_point(rest)))
}

/// The joints that turn a head, and their parts of the way.
const NECK: [(&str, f32); 2] = [("neck_01", 0.4), ("Head", 0.6)];

/// Turn the heads by the looks of the script, on top of the clips. A clip writes its joints again in each frame.
fn turn_heads(
    film: Res<Film>,
    skeletons: Query<&HumanSkeleton>,
    parents: Query<&ChildOf>,
    mut joints: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (root, actor) in film.actors.iter().zip(&film.script.actors) {
        let head = actor.look(film.moment()).1;
        let Some(skeleton) = skeletons.get(*root).ok().filter(|_| head != Vec3::ZERO) else {
            continue;
        };
        for (name, share) in NECK {
            let joint = skeleton.names.iter().position(|own| own == name);
            let Some(joint) = joint.map(|i| skeleton.joints[i]) else {
                continue;
            };
            let transforms = joints.p0();
            let turn = |entity| transforms.compute_global_transform(entity).ok();
            let Some((body, parent)) = parents
                .get(joint)
                .ok()
                .and_then(|parent| Some((turn(*root)?, turn(parent.parent())?)))
            else {
                continue;
            };
            // The body turns the way of the actor, and the parent brings it to the joint.
            let frame = parent.rotation().inverse() * body.rotation();
            let [yaw, pitch, roll] = (head * share).to_array().map(f32::to_radians);
            let own = frame * Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll) * frame.inverse();
            if let Ok(mut transform) = joints.p1().get_mut(joint) {
                transform.rotation = (own * transform.rotation).normalize();
            }
        }
    }
}

/// Aim the camera, set its lens, and turn the eyes of the actors.
fn frame(
    mut film: ResMut<Film>,
    heads: Heads,
    transforms: TransformHelper,
    mut faces: Query<&mut HumanFaceMotion>,
    mut lens: Commands,
) {
    let time = film.moment();
    let shots = &film.script.camera;
    // The shot before this time and the one after it.
    let next = shots.iter().position(|shot| shot.t > time);
    let last = next.map_or(shots.len(), |i| i.max(1)) - 1;
    let from = &shots[last];
    let to = next
        .map(|i| &shots[i])
        .filter(|to| !to.cut && next != Some(last));
    let share = to.map_or(0.0, |to| {
        let x = ((time - from.t) / (to.t - from.t).max(1e-4)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    });
    let mut followed = film.followed;
    let lag = 1.0 - (-film.step / 0.35).exp();
    let mut aim = |shot: &Shot| -> Option<(Vec3, Vec3)> {
        match shot.view {
            Framing::Fixed { eye, target } => Some((Vec3::from(eye), Vec3::from(target))),
            Framing::Stage {
                height,
                middle,
                yaw,
                pitch,
            } => {
                let target = Vec3::Y * middle;
                Some((
                    target + direction(yaw, pitch) * distance(height, shot.fov),
                    target,
                ))
            }
            Framing::Head {
                actor,
                yaw,
                pitch,
                height,
                drop,
            } => {
                let root = *film.actors.get(actor)?;
                let seen = eyes(root, &heads, &transforms)?;
                let head = followed.map_or(seen, |old| old.lerp(seen, lag));
                followed = Some(head);
                let turn = heads.get(root).ok()?.0.rotation;
                // The middle of the head lies behind the eyes: turn about it.
                let target = head - Vec3::Y * drop - turn * Vec3::Z * 0.05;
                let away = turn * direction(yaw, pitch);
                Some((target + away * distance(height, shot.fov), target))
            }
        }
    };
    let Some(mut view) = aim(from) else {
        return;
    };
    let mut fov = from.fov;
    let mut stop = from.f_stop;
    if let Some(to) = to
        && let Some(end) = aim(to)
    {
        view = (view.0.lerp(end.0, share), view.1.lerp(end.1, share));
        fov += (to.fov - fov) * share;
        stop = match (stop, to.f_stop) {
            (Some(a), Some(b)) => Some(a + (b - a) * share),
            (a, b) => a.or(b),
        };
    }
    film.followed = followed;
    let (eye, target) = view;
    let [width, height] = film.script.size.map(|n| n as f32);
    let mut camera = lens.entity(film.camera);
    camera.insert((
        Transform::from_translation(eye).looking_at(target, Vec3::Y),
        Projection::Perspective(PerspectiveProjection {
            fov: fov.to_radians(),
            // Bevy can set the shape of the picture before this system runs. A lens without it is
            // square, and the culling takes away what stands at the sides.
            aspect_ratio: width / height,
            near: 0.05,
            far: 200.0,
            ..default()
        }),
    ));
    match stop {
        Some(aperture_f_stops) => {
            camera.insert(DepthOfField {
                mode: DepthOfFieldMode::Bokeh,
                focal_distance: (eye.distance(target) - 0.05).max(0.1),
                aperture_f_stops,
                sensor_height: 0.024,
                max_circle_of_confusion_diameter: 24.0 * film.scale as f32,
                max_depth: 60.0,
            });
        }
        None => {
            camera.remove::<DepthOfField>();
        }
    }
    for (root, actor) in film.actors.iter().zip(&film.script.actors) {
        let Ok(mut face) = faces.get_mut(*root) else {
            continue;
        };
        let target = match actor.look(time).0 {
            Gaze::Ahead => None,
            Gaze::Camera => Some(eye),
            Gaze::Point(point) => Some(Vec3::from(point)),
            Gaze::Actor(other) => eyes(film.actors[other], &heads, &transforms),
        };
        if face.target != target {
            face.target = target;
        }
    }
}

/// The direction from the subject to the camera.
fn direction(yaw: f32, pitch: f32) -> Vec3 {
    Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), -pitch.to_radians(), 0.0) * Vec3::Z
}

/// How far away a lens shows `height` meters from the top to the bottom of the picture.
fn distance(height: f32, fov: f32) -> f32 {
    height * 0.5 / (fov.to_radians() * 0.5).tan()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{camera::primitives::Sphere, ecs::system::RunSystemOnce};

    #[test]
    fn the_camera_sees_as_wide_as_the_picture() {
        let script = serde_json::json!({
            "size": [1600, 900],
            "actors": [],
            "camera": [
                {"view": {"fixed": {"eye": [0, 1.3, 7], "target": [0, 1.3, 0]}}, "fov": 14}
            ]
        });
        let script: Script = serde_json::from_value(script).unwrap();
        let path = std::env::temp_dir().join("human-stage-view.png");
        let mut world = World::new();
        let camera = world.spawn_empty().id();
        world.insert_resource(Film {
            writer: Writer::new(path, script.size, 1, script.fps, 1).unwrap(),
            script,
            probes: false,
            start: 0.0,
            pictures: 1,
            step: 1.0 / 60.0,
            scale: 1,
            actors: Vec::new(),
            camera,
            target: Handle::default(),
            state: State::Rolling,
            time: 0.0,
            requested: 0,
            received: 0,
            followed: None,
            began: Instant::now(),
            early: BTreeMap::new(),
            waiting: Vec::new(),
            repeats: Vec::new(),
            there: 0,
            told: Vec::new(),
        });
        world.run_system_once(frame).unwrap();
        let place = GlobalTransform::from(*world.get::<Transform>(camera).unwrap());
        let view = world.get::<Projection>(camera).unwrap();
        let view = view.compute_frustum(&place);
        // The picture shows 3.06 m from side to side at the place of the actors.
        let seen = |x: f32| {
            let center = Vec3::new(x, 1.3, 0.0).into();
            let ball = Sphere {
                center,
                radius: 0.02,
            };
            view.intersects_sphere(&ball, true)
        };
        assert!(seen(-1.5) && seen(1.5));
        assert!(!seen(-1.6) && !seen(1.6));
    }
}

//! The solver of the hair on the GPU, on dressed humans with each style. The tests read the
//! vertices that the views draw.
#![cfg(all(feature = "hair-motion", feature = "ips"))]
use bevy::{
    app::PluginsState,
    prelude::*,
    render::{
        RenderApp,
        mesh::allocator::{MeshAllocator, MeshAllocatorSettings},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            BufferDescriptor, BufferUsages, CommandEncoderDescriptor, MapMode, PollType,
        },
        renderer::{RenderDevice, RenderQueue},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanHairMotion, HumanHairMotionStatus, HumanHiddenParts,
    HumanInspection, HumanOwned, HumanPackageRegistry, HumanPart, HumanPlugin, HumanRecipe,
    HumanRequest, HumanResourceLimits, HumanSimulationReset, HumanStage, HumanWind,
    bevy_human_hair::{
        HairBody, HairFrame, HairKind, HairMotion, HairMotionStatus, HairObstacle, HairRig,
        HairSurface, ScalpLandmarks, Style,
    },
    human_core::{self, build::GeneratedPart, recipe::Skinning},
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const STYLES: [&str; 7] = [
    "loose-waves",
    "textured-crop",
    "woven-braid",
    "tied-tail",
    "tight-coils",
    "low-knot",
    "half-tail",
];

fn packs() -> HumanPackageRegistry {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packs = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT")
        .map_or_else(|| root.join("assets/packs"), PathBuf::from);
    HumanPackageRegistry::from_package_root(packs).unwrap()
}

fn render_app() -> App {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .build()
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .disable::<PipelinedRenderingPlugin>()
            // The window backend runs only on the main thread, and only once.
            .disable::<WinitPlugin>(),
    )
    .add_plugins(HumanPlugin)
    .insert_resource(packs())
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1.0 / 60.0,
    )));
    // The tests read the vertices back.
    app.sub_app_mut(RenderApp)
        .world_mut()
        .resource_mut::<MeshAllocatorSettings>()
        .extra_buffer_usages |= BufferUsages::COPY_SRC;
    while app.plugins_state() != PluginsState::Ready {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    app
}

/// A human whose hair moves alone. A garment that moves has meshes of its own for each actor.
fn recipe(name: &str) -> human_core::recipe::HumanRecipe {
    let path = format!(
        "{}/../../assets/humans/hair-{name}.human.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut recipe = HumanRecipe::from_json(&text).unwrap().into_recipe();
    recipe.physics.cloth.enabled = false;
    recipe
}

/// Update the app until the human of a root has all its details.
fn build(app: &mut App, root: Entity) {
    let started = Instant::now();
    while app.world().get(root) != Some(&HumanStage::Complete) {
        app.update();
        if let Some(HumanBuildState::Failed(error)) = app.world().get(root) {
            panic!("{error}");
        }
        assert!(started.elapsed() < Duration::from_secs(120), "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The hair surface of a root and its mesh.
fn hair_of(app: &mut App, root: Entity) -> (Entity, Handle<Mesh>) {
    let mut parts = app
        .world_mut()
        .query::<(Entity, &HumanOwned, &HumanPart, &Mesh3d)>();
    parts
        .iter(app.world())
        .find(|(_, owned, part, _)| owned.root == root && **part == HumanPart::Hair)
        .map(|(entity, _, _, mesh)| (entity, mesh.0.clone()))
        .expect("a hair surface")
}

/// The positions of the vertices of a mesh, as the views read them.
fn drawn(app: &App, mesh: &Handle<Mesh>) -> Vec<Vec3> {
    let world = app.sub_app(RenderApp).world();
    let slice = world
        .resource::<MeshAllocator>()
        .mesh_vertex_slice(&mesh.id())
        .unwrap();
    let device = world.resource::<RenderDevice>();
    let layout = world
        .resource::<bevy::render::render_asset::RenderAssets<bevy::render::mesh::RenderMesh>>()
        .get(mesh.id())
        .unwrap()
        .layout
        .clone();
    let stride = layout.0.layout().array_stride;
    let size = slice.range.len() as u64 * stride;
    let copy = device.create_buffer(&BufferDescriptor {
        label: None,
        size,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
    let start = u64::from(slice.range.start) * stride;
    encoder.copy_buffer_to_buffer(slice.buffer, start, &copy, 0, size);
    world
        .resource::<RenderQueue>()
        .submit(std::iter::once(encoder.finish()));
    copy.slice(..).map_async(MapMode::Read, |r| r.unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    let view = copy.slice(..).get_mapped_range().unwrap();
    view.chunks_exact(stride as usize)
        .map(|v| {
            Vec3::from_array(std::array::from_fn(|i| {
                f32::from_le_bytes(v[i * 4..i * 4 + 4].try_into().unwrap())
            }))
        })
        .collect()
}

/// The hair of one human on the solver, away from the adapter of the plugin.
struct Bench {
    app: App,
    entity: Entity,
    mesh: Handle<Mesh>,
    rig: Arc<HairRig>,
    hair: HairSurface,
    /// The distance of each vertex from its root along the hair.
    arcs: Vec<f32>,
    joints: usize,
    head: Vec3,
    human: HumanInspection,
}

impl Bench {
    /// `dressed` tells whether the hair touches the clothes.
    fn new(name: &str, dressed: bool) -> Self {
        let mut app = render_app();
        let mut request = recipe(name);
        request.hair.as_mut().unwrap().motion = false;
        let style = Style::Hair(request.hair.as_ref().unwrap().style);
        let root = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(request))
            .id();
        build(&mut app, root);
        let human = app.world().get::<HumanInspection>(root).unwrap().clone();
        let (_, handle) = hair_of(&mut app, root);
        let build = &human.hair[&HairKind::Scalp];
        let arcs = build.rows().flat_map(|row| [row.arc; 2]).collect();
        let hair = human.generated.attachments.last().unwrap().clone();
        let rig = {
            let mesh = app.world().resource::<Assets<Mesh>>().get(&handle).unwrap();
            let start = Instant::now();
            let rig = rig(&human, style, mesh, dressed);
            let (chains, nodes) = rig.size();
            println!(
                "{name}: {chains} chains, {nodes} nodes, {:?}, {:.0} ms",
                rig.bytes(),
                start.elapsed().as_secs_f64() * 1e3
            );
            Arc::new(rig)
        };
        let mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(rig.mesh());
        let entity = app.world_mut().spawn_empty().id();
        app.world_mut().despawn(root);
        let joints = human.generated.rig.as_ref().unwrap().inverse_binds.len();
        let head = ScalpLandmarks::hm08(&human.generated.logical_positions).unwrap();
        Self {
            app,
            entity,
            mesh,
            rig,
            hair,
            arcs,
            joints,
            head: head.ears[0].midpoint(head.ears[1]),
            human,
        }
    }

    /// The frame of the rest pose.
    fn rest(&self) -> HairFrame {
        HairFrame {
            joints: vec![Mat4::IDENTITY; self.joints],
            ..default()
        }
    }

    /// The rest pose with all bones above the shoulders turned about the base of the neck.
    fn turned(&self, turn: Quat) -> HairFrame {
        let rig = self.human.generated.rig.as_ref().unwrap();
        let mut frame = self.rest();
        let pivot = self.head - Vec3::Y * 0.12;
        let turn =
            Mat4::from_translation(pivot) * Mat4::from_quat(turn) * Mat4::from_translation(-pivot);
        for (joint, name) in frame.joints.iter_mut().zip(&rig.bones) {
            if name.name.to_lowercase().contains("head") {
                *joint = turn;
            }
        }
        assert!(frame.joints.contains(&turn));
        frame
    }

    fn step(&mut self, frame: HairFrame) -> HairMotionStatus {
        let motion = HairMotion {
            rig: self.rig.clone(),
            mesh: self.mesh.clone(),
            actor: self.entity,
            frame,
        };
        self.app.world_mut().entity_mut(self.entity).insert(motion);
        self.app.update();
        self.app
            .world()
            .get::<HairMotionStatus>(self.entity)
            .unwrap()
            .clone()
    }

    /// Start the hair in a frame.
    fn start(&mut self, frame: &HairFrame) {
        let started = Instant::now();
        loop {
            match self.step(frame.clone()) {
                HairMotionStatus::Simulated { .. } => return,
                HairMotionStatus::Failed(reason) => panic!("{reason}"),
                HairMotionStatus::Pending => {}
            }
            assert!(started.elapsed() < Duration::from_secs(30), "timed out");
        }
    }

    fn positions(&self) -> Vec<Vec3> {
        drawn(&self.app, &self.mesh)
    }

    /// The number of vertices of free hair that lie deeper than 4 mm in the clothes at rest,
    /// by the clothes vertex nearest to each.
    fn inside(&self, hair: &[Vec3]) -> usize {
        let clothes = &self.human.outfit.attachments;
        let parts = &self.human.generated.attachments;
        let worn = parts
            .iter()
            .filter(|part| clothes.values().any(|c| c.id == part.asset));
        let mut cells = std::collections::HashMap::<[i32; 3], Vec<(Vec3, Vec3)>>::new();
        let cell = |p: Vec3| (p / 0.02).floor().to_array().map(|v| v as i32);
        for part in worn {
            for (p, n) in part.geometry.positions.iter().zip(&part.geometry.normals) {
                cells.entry(cell(*p)).or_default().push((*p, *n));
            }
        }
        let free = hair.iter().zip(&self.arcs).filter(|(_, arc)| **arc > 0.08);
        free.filter(|(p, _)| {
            let [x, y, z] = cell(**p);
            let near = (0..27).map(|k| [x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1]);
            near.filter_map(|key| cells.get(&key))
                .flatten()
                .min_by(|a, b| p.distance_squared(a.0).total_cmp(&p.distance_squared(b.0)))
                .is_some_and(|(q, n)| (**p - *q).dot(*n) < -0.004)
        })
        .count()
    }

    /// The hair in a pose without the solver.
    fn skinned(&self, frame: &HairFrame) -> Vec<Vec3> {
        let vertices = self.hair.geometry.positions.iter();
        let vertices = vertices.zip(&self.hair.skin_weights);
        let posed = vertices.map(|(p, weights)| {
            let mut m = Mat4::ZERO;
            for w in weights {
                m += frame.joints[w.bone as usize] * w.weight;
            }
            m.transform_point3(*p)
        });
        posed.collect()
    }
}

fn rig(human: &HumanInspection, style: Style, mesh: &Mesh, dressed: bool) -> HairRig {
    let generated = &human.generated;
    let clothes = &human.outfit.attachments;
    let garments = generated.attachments.iter().filter(|part| {
        clothes.values().any(|c| c.id == part.asset) && !part.geometry.positions.is_empty()
    });
    let garments = garments.filter(|_| dressed);
    let mut surfaces = vec![HairObstacle {
        geometry: &generated.body,
        weights: &generated.body_weights,
    }];
    surfaces.extend(garments.map(|part| HairObstacle {
        geometry: &part.geometry,
        weights: &part.skin_weights,
    }));
    let bones = &generated.rig.as_ref().unwrap().bones;
    let mut head = Vec::<bool>::new();
    for bone in bones {
        let below = bone.parent.is_some_and(|p| head[p as usize]);
        head.push(below || bone.name == "Head");
    }
    assert!(head.contains(&true));
    let body = HairBody {
        head: &head,
        landmarks: ScalpLandmarks::hm08(&generated.logical_positions).unwrap(),
        surfaces: &surfaces,
    };
    let build = &human.hair[&HairKind::Scalp];
    let surface: &GeneratedPart = generated.attachments.last().unwrap();
    HairRig::new((build, surface), style, mesh, body).unwrap()
}

fn farthest(a: &[Vec3], b: &[Vec3]) -> (f32, f32) {
    let mut all = a
        .iter()
        .zip(b)
        .map(|(a, b)| a.distance(*b))
        .collect::<Vec<_>>();
    all.sort_by(f32::total_cmp);
    (all[all.len() / 2], *all.last().unwrap())
}

/// The style is fitted to the bare body, where the loads, the springs and the contacts leave it
/// in balance.
#[test]
#[ignore = "requires a native GPU and the packages"]
fn hair_at_rest_stays_in_its_rest_shape() {
    for name in STYLES {
        let mut bench = Bench::new(name, false);
        let rest = bench.hair.geometry.positions.clone();
        let mut frame = bench.rest();
        bench.start(&frame);
        let (_, most) = farthest(&rest, &bench.positions());
        assert!(most < 2e-5, "{name} starts {most} m away");
        frame.delta = 1.0 / 60.0;
        for _ in 0..240 {
            bench.step(frame.clone());
        }
        let (_, most) = farthest(&rest, &bench.positions());
        println!("{name}: {:.4} mm after 4 s", most * 1e3);
        assert!(most < 1e-4, "{name} drifts {most} m");
    }
}

/// A head that tilts back drives skinned hair deep into the clothes. Moving hair lies on them.
#[test]
#[ignore = "requires a native GPU and the packages"]
fn hair_lies_on_the_clothes() {
    for (name, least) in [
        ("loose-waves", 2000),
        // The blouse of this recipe has a wide neck, so less of the tail comes near it.
        ("tied-tail", 100),
        ("woven-braid", 200),
    ] {
        let mut bench = Bench::new(name, true);
        bench.start(&bench.rest());
        let mut frame = bench.rest();
        for i in 0..150 {
            let t = (i as f32 / 40.0).min(1.0);
            frame = bench.turned(Quat::from_rotation_x(-0.4 * t * t * (3.0 - 2.0 * t)));
            frame.delta = 1.0 / 60.0;
            bench.step(frame.clone());
        }
        let skinned = bench.inside(&bench.skinned(&frame));
        let moving = bench.inside(&bench.positions());
        println!("{name}: {skinned} vertices inside the clothes with skinning, {moving} in motion");
        assert!(
            skinned > least,
            "{name}: the pose does not test the contact"
        );
        assert!(moving * 50 < skinned, "{name}: {moving} of {skinned}");
    }
}

/// How the vertices move in a series of frames: the most that one trembles in a frame, which
/// is its way beyond its displacement, and the most that one is displaced.
fn unrest(frames: &[Vec<Vec3>]) -> (f32, f32) {
    let last = frames.len() - 1;
    let mut most = (0.0f32, 0.0f32);
    for v in 0..frames[0].len() {
        let way = frames.windows(2).map(|f| f[0][v].distance(f[1][v]));
        let net = frames[0][v].distance(frames[last][v]);
        most.0 = most.0.max((way.sum::<f32>() - net) / last as f32);
        most.1 = most.1.max(net);
    }
    most
}

/// The head turns by 50 degrees in a third of a second. Long hair lags and then hangs still
/// again. Its roots stay on the scalp, and a crop moves only a little.
#[test]
#[ignore = "requires a native GPU and the packages"]
fn hair_follows_a_turned_head_and_settles() {
    for (name, least, greatest) in [
        ("loose-waves", 0.05, 0.25),
        ("textured-crop", 0.002, 0.03),
        ("woven-braid", 0.05, 0.25),
        ("tied-tail", 0.05, 0.25),
        ("tight-coils", 0.001, 0.015),
        ("low-knot", 0.03, 0.25),
        ("half-tail", 0.05, 0.25),
    ] {
        let mut bench = Bench::new(name, true);
        bench.start(&bench.rest());
        let mut lag = 0.0f32;
        let mut end = Vec::new();
        for i in 0..300 {
            let t = (i as f32 / 20.0).min(1.0);
            let mut frame = bench.turned(Quat::from_rotation_y(0.9 * t * t * (3.0 - 2.0 * t)));
            frame.delta = 1.0 / 60.0;
            bench.step(frame.clone());
            if i % 5 == 4 && i < 60 {
                let skinned = bench.skinned(&frame);
                let shown = bench.positions();
                assert!(shown.iter().all(|p| p.is_finite()));
                lag = lag.max(farthest(&skinned, &shown).1);
                // The first rows of the strips lie on the scalp. A band has no roots.
                let roots = bench.arcs.iter().enumerate().take(200);
                for (i, _) in roots.filter(|(_, arc)| **arc < 1e-4) {
                    let away = skinned[i].distance(shown[i]);
                    assert!(away < 1e-4, "{name}: a root left the scalp by {away} m");
                }
            }
            if i >= 270 {
                end.push(bench.positions());
            }
        }
        let (tremble, slide) = unrest(&end);
        println!(
            "{name}: lag {:.1} mm, then it trembles by {:.3} mm and slides by {:.2} mm",
            lag * 1e3,
            tremble * 1e3,
            slide * 1e3
        );
        assert!(lag > least && lag < greatest, "{name} lags by {lag} m");
        assert!(tremble < 5e-4, "{name} trembles by {tremble} m a frame");
        assert!(slide < 5e-3, "{name} still slides by {slide} m");
    }
}

/// A human of the plugin, with the motion that its recipe asks for.
struct Stage {
    app: App,
    root: Entity,
}

impl Stage {
    fn new(name: &str, skinning: Skinning) -> Self {
        let mut app = render_app();
        let mut request = recipe(name);
        assert!(request.hair.as_ref().unwrap().motion);
        request.rig.as_mut().unwrap().skinning = skinning;
        let root = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(request))
            .id();
        build(&mut app, root);
        Self { app, root }
    }

    fn status(&self) -> Option<HumanHairMotionStatus> {
        self.app.world().get(self.root).cloned()
    }

    fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.app.update();
        }
    }

    /// Wait for the solver, and give its counts.
    fn moving(&mut self) -> (u64, u64) {
        let started = Instant::now();
        loop {
            self.app.update();
            match self.status().expect("a status") {
                HumanHairMotionStatus::Simulated { steps, resets } => return (steps, resets),
                HumanHairMotionStatus::Skinned(reason) => panic!("{reason}"),
                _ => {}
            }
            assert!(started.elapsed() < Duration::from_secs(60), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn positions(&mut self) -> Vec<Vec3> {
        let (_, mesh) = hair_of(&mut self.app, self.root);
        drawn(&self.app, &mesh)
    }

    fn animation(&mut self) -> Mut<'_, HumanAnimation> {
        self.app.world_mut().get_mut(self.root).unwrap()
    }
}

#[test]
#[ignore = "requires a native GPU and the packages"]
fn the_plugin_moves_the_hair_of_a_recipe() {
    for skinning in [Skinning::CpuFull, Skinning::Gpu4] {
        let mut stage = Stage::new("woven-braid", skinning);
        let (entity, skinned) = hair_of(&mut stage.app, stage.root);
        let (steps, resets) = stage.moving();
        assert_eq!(resets, 1, "{skinning:?}");
        let (same, shown) = hair_of(&mut stage.app, stage.root);
        assert_eq!(entity, same);
        // Actors share the mesh of `gpu4`, so a moving one has its own.
        assert_eq!(shown != skinned, skinning == Skinning::Gpu4);
        // A root that turns, walks and grows is no interruption.
        for i in 0..30 {
            let mut place = stage
                .app
                .world_mut()
                .get_mut::<Transform>(stage.root)
                .unwrap();
            place.rotate_y(0.07);
            place.translation.z += 0.05;
            place.scale = Vec3::splat(1.0 + 0.004 * i as f32);
            stage.run(1);
        }
        assert_eq!(stage.moving(), (steps + 62, 1), "two steps for each frame");

        // A pause freezes the hair where it is.
        stage.animation().playback.paused = true;
        stage.run(3);
        let (frozen, _) = stage.moving();
        let before = stage.positions();
        stage.run(20);
        assert_eq!(stage.moving(), (frozen, 1));
        let (_, most) = farthest(&before, &stage.positions());
        assert!(most < 1e-6, "the paused hair moves by {most} m");

        // A seek, a teleport and the marker of the host each start it once, from the pose.
        stage.animation().playback.seek(0.4);
        stage.run(3);
        assert_eq!(stage.moving().1, 2);
        stage.animation().playback.paused = false;
        let mut place = stage
            .app
            .world_mut()
            .get_mut::<Transform>(stage.root)
            .unwrap();
        place.translation.x += 5.0;
        stage.run(3);
        assert_eq!(stage.moving().1, 3);
        // An actor that faces another way at once has not turned.
        let mut place = stage
            .app
            .world_mut()
            .get_mut::<Transform>(stage.root)
            .unwrap();
        place.rotate_y(2.5);
        stage.run(3);
        assert_eq!(stage.moving().1, 4);
        let mut root = stage.app.world_mut().entity_mut(stage.root);
        root.insert(HumanSimulationReset);
        stage.run(3);
        assert_eq!(stage.moving().1, 5);

        // Hidden hair releases its solver, and visible hair gets a new one.
        let mut root = stage.app.world_mut().entity_mut(stage.root);
        root.insert(HumanHiddenParts::new([HumanPart::Hair]));
        stage.run(3);
        assert_eq!(stage.status(), Some(HumanHairMotionStatus::Inactive));
        assert!(stage.app.world().get::<HairMotion>(entity).is_none());
        assert_eq!(hair_of(&mut stage.app, stage.root).1, skinned);
        let mut root = stage.app.world_mut().entity_mut(stage.root);
        root.remove::<HumanHiddenParts>();
        assert_eq!(stage.moving().1, 1);

        // Without the marker the hair follows the skin.
        let mut root = stage.app.world_mut().entity_mut(stage.root);
        root.remove::<HumanHairMotion>();
        stage.run(3);
        assert_eq!(stage.status(), None);
        assert!(stage.app.world().get::<HairMotion>(entity).is_none());
        assert_eq!(hair_of(&mut stage.app, stage.root).1, skinned);
        let after = stage.positions();
        assert!(after.iter().all(|p| p.is_finite()));
    }
}

/// The wind moves long hair to its side, and a colour change does not disturb the motion.
#[test]
#[ignore = "requires a native GPU and the packages"]
fn wind_and_colour_act_on_hair_that_moves() {
    let mut stage = Stage::new("loose-waves", Skinning::Gpu4);
    stage.animation().playback.speed = 0.0;
    stage.moving();
    stage.run(60);
    let middle = |all: Vec<Vec3>| all.iter().sum::<Vec3>() / all.len() as f32;
    let calm = middle(stage.positions());
    stage.app.insert_resource(HumanWind(Vec3::X * 3.0));
    stage.run(120);
    let windy = middle(stage.positions());
    println!("the wind moves the hair by {:.1} mm", (windy - calm) * 1e3);
    assert!(windy.x - calm.x > 0.004, "{calm} {windy}");

    let (steps, resets) = stage.moving();
    let mut request = recipe("loose-waves");
    request.rig.as_mut().unwrap().skinning = Skinning::Gpu4;
    let hair = request.hair.as_mut().unwrap();
    hair.gray = 0.5;
    let root = stage.root;
    stage
        .app
        .world_mut()
        .entity_mut(root)
        .insert(HumanRequest::from_recipe(request));
    stage.app.update();
    build(&mut stage.app, root);
    let (later, same) = stage.moving();
    assert!(later > steps && same == resets, "{later} {same}");
}

/// A solver counts against the memory limit of the host, and begins when there is room for it.
#[test]
#[ignore = "requires a native GPU and the packages"]
fn moving_hair_waits_for_memory() {
    let mut stage = Stage::new("textured-crop", Skinning::Gpu4);
    let root = stage.root;
    stage.moving();
    let mut limits = stage.app.world_mut().resource_mut::<HumanResourceLimits>();
    let before = limits.mesh_bytes;
    limits.mesh_bytes = 1;
    // A running solver keeps its memory. A new one gets none.
    stage.run(5);
    assert!(matches!(
        stage.status(),
        Some(HumanHairMotionStatus::Simulated { .. })
    ));
    let mut actor = stage.app.world_mut().entity_mut(root);
    actor.insert(HumanHiddenParts::new([HumanPart::Hair]));
    stage.run(4);
    let mut actor = stage.app.world_mut().entity_mut(root);
    actor.remove::<HumanHiddenParts>();
    let started = Instant::now();
    let reason = loop {
        stage.run(1);
        match stage.status() {
            Some(HumanHairMotionStatus::Skinned(reason)) => break reason,
            Some(HumanHairMotionStatus::Simulated { .. }) => panic!("over the limit"),
            _ => assert!(started.elapsed() < Duration::from_secs(30), "timed out"),
        }
    };
    assert!(reason.contains("limit 1"), "{reason}");
    stage.run(10);
    assert_eq!(stage.status(), Some(HumanHairMotionStatus::Skinned(reason)));
    let mut limits = stage.app.world_mut().resource_mut::<HumanResourceLimits>();
    limits.mesh_bytes = before;
    stage.run(4);
    assert_eq!(stage.moving().1, 1);
}

/// Two actors share the rest data. Each has its own solver, and both release their memory.
#[test]
#[ignore = "requires a native GPU and the packages"]
fn actors_share_only_the_rest_data() {
    let mut stage = Stage::new("woven-braid", Skinning::Gpu4);
    stage.moving();
    let meshes = |app: &App| app.world().resource::<Assets<Mesh>>().len();
    let one = meshes(&stage.app);
    let first = stage.root;
    let mut request = recipe("woven-braid");
    request.rig.as_mut().unwrap().skinning = Skinning::Gpu4;
    let second = stage
        .app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(request),
            Transform::from_xyz(2.0, 0.0, 0.0),
        ))
        .id();
    build(&mut stage.app, second);
    stage.root = second;
    stage.moving();
    let motion = |app: &mut App, root| {
        let (hair, _) = hair_of(app, root);
        app.world().get::<HairMotion>(hair).unwrap().clone()
    };
    let (a, b) = (
        motion(&mut stage.app, first),
        motion(&mut stage.app, second),
    );
    assert!(Arc::ptr_eq(&a.rig, &b.rig));
    assert!(a.mesh != b.mesh && a.actor == first && b.actor == second);
    assert_eq!(meshes(&stage.app), one + 1);
    let rest = Arc::downgrade(&a.rig);
    drop((a, b));
    stage.app.world_mut().despawn(second);
    stage.run(4);
    assert_eq!(meshes(&stage.app), one);
    assert!(rest.upgrade().is_some());
    stage.app.world_mut().despawn(first);
    stage.run(6);
    assert!(
        rest.upgrade().is_none(),
        "the rest data stays without actors"
    );
}

/// An app without a renderer keeps the skinned hair and tells why.
#[test]
#[ignore = "requires the packages"]
fn an_app_without_a_renderer_keeps_skinned_hair() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(packs());
    let root = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(recipe("textured-crop")))
        .id();
    build(&mut app, root);
    app.update();
    let status = app.world().get::<HumanHairMotionStatus>(root).unwrap();
    let HumanHairMotionStatus::Skinned(reason) = status else {
        panic!("{status:?}");
    };
    assert!(reason.contains("renderer"), "{reason}");
}

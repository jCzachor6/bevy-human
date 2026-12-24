//! Moving garments as the views draw them, in a whole app. The tests read the vertices back from the
//! GPU, so they see what a player sees.
use super::*;
use crate::{
    HumanActive, HumanBuildState, HumanPackageRegistry, HumanPlugin, HumanProgressive, HumanRecipe,
    HumanRequest,
    surfaces::leaving::{AtOnce, Leaving},
};
use bevy::{
    app::PluginsState,
    mesh::{VertexAttributeValues, skinning::SkinnedMeshInverseBindposes},
    render::{
        mesh::allocator::MeshAllocatorSettings,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            BufferDescriptor, BufferUsages, CommandEncoderDescriptor, MapMode, PollType,
        },
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};
use human_core::{AssetId, recipe};
use std::{collections::BTreeMap, path::PathBuf};

type MeshId = bevy::asset::AssetId<Mesh>;
/// The places of the free cloth of each moving garment.
type Clothes = BTreeMap<AssetId, Vec<Vec3>>;

const FRAME: Duration = Duration::from_micros(16_667);
const IDLE: &str = "ual.core/animations/in_place/Idle_Loop";
const WALK: &str = "ual.core/animations/in_place/Walk_Loop";

fn app(progressive: bool) -> App {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packs = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT")
        .map_or_else(|| root.join("assets/packs"), PathBuf::from);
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
    .insert_resource(HumanPackageRegistry::from_package_root(packs).unwrap())
    .insert_resource(HumanProgressive(progressive))
    .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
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

/// A woman in a gown and a hooded cloak.
fn noblewoman(clip: &str) -> recipe::HumanRecipe {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/humans/study/clothes-noblewoman.human.json"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut recipe = HumanRecipe::from_json(&text).unwrap().into_recipe();
    recipe.pose.animation = Some(recipe::Animation {
        asset: clip.parse().unwrap(),
        time_seconds: 0.0,
        speed: 1.0,
        looping: true,
        root_motion: recipe::RootMotion::InPlace,
    });
    recipe
}

/// The places of the vertices of a mesh that the renderer reads.
fn vertices(app: &App, mesh: MeshId) -> Option<Vec<Vec3>> {
    let world = app.sub_app(RenderApp).world();
    let slice = world.resource::<MeshAllocator>().mesh_vertex_slice(&mesh)?;
    let layout = &world
        .resource::<RenderAssets<RenderMesh>>()
        .get(mesh)?
        .layout;
    let stride = layout.0.layout().array_stride;
    let size = slice.range.len() as u64 * stride;
    let device = world.resource::<RenderDevice>();
    let copy = device.create_buffer(&BufferDescriptor {
        label: None,
        size,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
    let start = u64::from(slice.range.start) * stride;
    encoder.copy_buffer_to_buffer(slice.buffer, start, &copy, 0, size);
    let queue = world.resource::<RenderQueue>();
    queue.submit(std::iter::once(encoder.finish()));
    copy.slice(..).map_async(MapMode::Read, |r| r.unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    let view = copy.slice(..).get_mapped_range().unwrap();
    let vertices = view.chunks_exact(stride as usize).map(|v| {
        Vec3::from_array(std::array::from_fn(|i| {
            f32::from_le_bytes(v[i * 4..i * 4 + 4].try_into().unwrap())
        }))
    });
    Some(vertices.collect())
}

/// Where a frame shows the free cloth of each moving garment, in the space of the root. `None` while
/// nothing of the human is there. The coarse mesh of the simple form has the first vertices of the
/// fine one, so the places of both can be compared.
fn shown(app: &mut App, root: Entity) -> Option<Clothes> {
    let human = app.world().get::<HumanInspection>(root)?.clone();
    let mut surfaces = app.world_mut().query::<(
        &HumanOwned,
        &HumanPart,
        &Mesh3d,
        &SkinnedMesh,
        &InheritedVisibility,
    )>();
    let surfaces = surfaces.iter(app.world());
    let surfaces = surfaces.filter(|(owned, .., visible)| owned.root == root && visible.get());
    let surfaces =
        surfaces.map(|(_, part, mesh, skin, _)| (part.clone(), mesh.0.clone(), skin.clone()));
    let surfaces = surfaces.collect::<Vec<_>>();
    if surfaces.is_empty() {
        return None;
    }
    let world = app.world();
    let space = world.get::<GlobalTransform>(root)?.affine().inverse();
    let mut all = BTreeMap::new();
    for (id, definition) in &human.outfit.attachments {
        let Some(cloth) = definition.cloth.as_ref().filter(|cloth| cloth.moves()) else {
            continue;
        };
        let part = HumanPart::Attachment(id.clone());
        let (_, mesh, skin) = surfaces.iter().find(|(p, ..)| *p == part)?;
        let drawn = vertices(app, mesh.id()).expect("a surface without a mesh is a hole");
        let binds = world.resource::<Assets<SkinnedMeshInverseBindposes>>();
        let binds = binds.get(&skin.inverse_bindposes).unwrap();
        let joints = skin.joints.iter().zip(binds.iter()).map(|(joint, bind)| {
            let global = world.get::<GlobalTransform>(*joint).unwrap().affine();
            Mat4::from(space * global) * *bind
        });
        let joints = joints.collect::<Vec<_>>();
        let rest = world.resource::<Assets<Mesh>>().get(mesh).unwrap();
        let (
            Some(VertexAttributeValues::Uint16x4(ids)),
            Some(VertexAttributeValues::Float32x4(weights)),
        ) = (
            rest.attribute(Mesh::ATTRIBUTE_JOINT_INDEX),
            rest.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT),
        )
        else {
            panic!("the mesh has no skin");
        };
        let of = human
            .generated
            .attachments
            .iter()
            .find(|p| p.asset == *id)?;
        let logical = &of.geometry.unrefined().render_to_logical;
        let places = logical
            .iter()
            .enumerate()
            .filter(|(_, vertex)| cloth.free[**vertex as usize] > 0.9);
        let places = places.map(|(i, _)| {
            let bones = ids[i].iter().zip(weights[i]);
            bones
                .map(|(id, w)| joints[usize::from(*id)].transform_point3(drawn[i]) * w)
                .sum::<Vec3>()
        });
        let places = places.collect::<Vec<_>>();
        // A belt with a bag has a strap that moves a little, and nothing that hangs free.
        if places.len() > 100 {
            all.insert(id.clone(), places);
        }
    }
    Some(all)
}

/// How far the vertices of a garment go from one picture to the next, in millimeters: the middle
/// one, and all but one of twenty. A corner of a cloak can always roll over an arm.
fn moved(before: &[Vec3], now: &[Vec3]) -> [f32; 2] {
    let far = before.iter().zip(now).map(|(a, b)| a.distance(*b) * 1e3);
    let mut far = far.collect::<Vec<_>>();
    far.sort_by(f32::total_cmp);
    [far[far.len() / 2], far[far.len() * 19 / 20]]
}

/// The ways of each garment from picture to picture.
type Ways = BTreeMap<AssetId, Vec<[f32; 2]>>;

/// Watch the garments of a human from its first picture on until some pictures after it is complete.
fn watch(app: &mut App, root: Entity, after: usize) -> Ways {
    let began = Instant::now();
    let mut last: Option<Clothes> = None;
    let mut ways = Ways::new();
    let mut left = after;
    while left > 0 {
        app.update();
        if let Some(HumanBuildState::Failed(error)) = app.world().get(root) {
            panic!("{error}");
        }
        assert!(began.elapsed() < Duration::from_secs(120), "timed out");
        let stage = app.world().get::<HumanStage>(root).copied();
        let Some(now) = shown(app, root) else {
            assert!(last.is_none(), "the human went away");
            std::thread::sleep(Duration::from_millis(2));
            continue;
        };
        let status = app.world().get::<HumanClothMotionStatus>(root);
        let skinned = matches!(status, Some(HumanClothMotionStatus::Skinned(_)));
        assert!(!skinned, "{status:?}");
        for (id, last) in last.iter().flatten() {
            let way = moved(last, &now[id]);
            ways.entry(id.clone()).or_default().push(way);
        }
        last = Some(now);
        if stage == Some(HumanStage::Complete) {
            left -= 1;
        }
    }
    assert!(ways.len() >= 3, "{:?}", ways.keys());
    ways
}

/// How often the solver of a human started.
fn starts(app: &App, root: Entity) -> Option<u64> {
    match app.world().get(root)? {
        HumanClothMotionStatus::Simulated { resets, .. } => Some(*resets),
        _ => None,
    }
}

/// The greatest way of the middle vertex, and that of all but one of twenty.
fn most(ways: &[[f32; 2]]) -> [f32; 2] {
    ways.iter()
        .fold([0.0; 2], |[a, b], [c, d]| [a.max(*c), b.max(*d)])
}

#[test]
#[ignore = "needs a GPU, the packages and the painter"]
fn the_clothes_hang_from_the_first_picture_of_a_human_on() {
    // With the simple form before the complete one, and in one step as from the disk.
    for progressive in [true, false] {
        let mut app = app(progressive);
        let request = HumanRequest::from_recipe(noblewoman(IDLE));
        let root = app.world_mut().spawn(request).id();
        for (id, ways) in watch(&mut app, root, 60) {
            let [middle, most] = most(&ways);
            println!("{progressive} {id}: {middle:.2} mm in the middle, {most:.2} mm at most");
            // Without a rest before the first picture the gown and the cloak fall by 7 and 20 mm,
            // and a start of the complete form throws them by 40 and 160 mm.
            assert!(middle < 2.0 && most < 12.0, "{id}: {middle} {most}");
        }
        assert_eq!(starts(&app, root), Some(1));
    }
}

#[test]
#[ignore = "needs a GPU, the packages and the painter"]
fn a_teleport_takes_the_clothes_along_as_they_hang() {
    let mut app = app(false);
    let request = HumanRequest::from_recipe(noblewoman(IDLE));
    let root = app.world_mut().spawn(request).id();
    watch(&mut app, root, 60);
    let before = shown(&mut app, root).unwrap();
    let mut place = app.world_mut().get_mut::<Transform>(root).unwrap();
    *place = Transform::from_xyz(30.0, 0.0, -7.0).with_rotation(Quat::from_rotation_y(2.5));
    app.update();
    let after = shown(&mut app, root).unwrap();
    for (id, before) in &before {
        let [middle, most] = moved(before, &after[id]);
        println!("{id}: {middle:.2} mm in the middle, {most:.2} mm at most");
        assert!(middle < 2.0 && most < 8.0, "{id}: {middle} {most}");
    }
    for (id, ways) in watch(&mut app, root, 30) {
        let [middle, most] = most(&ways);
        assert!(middle < 2.0 && most < 8.0, "{id}: {middle} {most}");
    }
    assert_eq!(starts(&app, root), Some(1));
}

#[test]
#[ignore = "needs a GPU, the packages and the painter"]
fn new_clothes_hang_from_their_first_picture_on() {
    let mut app = app(true);
    let request = HumanRequest::from_recipe(noblewoman(IDLE));
    let root = app.world_mut().spawn(request).id();
    watch(&mut app, root, 60);
    // She takes off the cloak. What she keeps on is another set of clothes for the solver.
    let mut recipe = noblewoman(IDLE);
    let all = recipe.attachments.len();
    recipe
        .attachments
        .retain(|worn| !worn.asset.as_str().ends_with("cloak"));
    assert_eq!(recipe.attachments.len(), all - 1);
    app.world_mut()
        .entity_mut(root)
        .insert(HumanRequest::from_recipe(recipe));
    let generation = |app: &App| app.world().get::<HumanActive>(root).unwrap().generation;
    let old = generation(&app);
    let (began, mut last) = (Instant::now(), shown(&mut app, root).unwrap());
    let mut left = 60;
    while left > 0 {
        app.update();
        assert!(began.elapsed() < Duration::from_secs(120), "timed out");
        let now = shown(&mut app, root).expect("the human is gone");
        let new = generation(&app) != old;
        for (id, places) in &now {
            let [middle, most] = moved(&last[id], places);
            // A new solver lays the folds of what she keeps on a little elsewhere, in one picture.
            let [least, far] = if new && left == 60 {
                [25.0, 90.0]
            } else {
                [3.0, 8.0]
            };
            assert!(middle < least && most < far, "{id}: {middle} {most}");
            if new && left == 60 {
                println!("{id}: the change moves it by {middle:.1} and {most:.1} mm");
            }
        }
        left -= usize::from(new);
        last = now;
    }
    assert_eq!(last.len(), 2);
}

#[test]
#[ignore = "needs a GPU, the packages and the painter"]
fn the_old_surfaces_show_the_same_cloth_until_they_go() {
    let mut app = app(true);
    // As on a system that compiles shaders beside the frames.
    app.insert_resource(AtOnce(false));
    let request = HumanRequest::from_recipe(noblewoman(WALK));
    let root = app.world_mut().spawn(request).id();
    let mut pictures = 0;
    let began = Instant::now();
    loop {
        app.update();
        assert!(began.elapsed() < Duration::from_secs(120), "timed out");
        let mut left = app.world_mut().query_filtered::<&Mesh3d, With<Leaving>>();
        let left = left.iter(app.world()).map(|m| m.0.id()).collect::<Vec<_>>();
        if left.is_empty() {
            match pictures {
                0 => continue,
                _ => break,
            }
        }
        pictures += 1;
        let moving = app.world().get::<Moving>(root).unwrap();
        let (_, parts) = moving.leaving.as_ref().expect("the old cloth stands still");
        for (old, new) in parts.iter().zip(&moving.surfaces) {
            assert!(
                left.contains(&old.mesh.id()),
                "the skin moves the old cloth"
            );
            let [old, new] = [old, new].map(|part| vertices(&app, part.mesh.id()).unwrap());
            let far = old.iter().zip(&new).map(|(a, b)| a.distance(*b));
            let far = far.fold(0.0, f32::max);
            assert!(old.len() <= new.len() && far < 1e-5, "{far}");
        }
    }
    println!("both forms were there in {pictures} pictures");
    let moving = app.world().get::<Moving>(root).unwrap();
    assert!(pictures > 2 && moving.leaving.is_none() && moving.shown);
}

#[test]
#[ignore = "needs a GPU, the packages and the painter"]
fn a_human_never_goes_away_while_the_shaders_of_the_solver_compile() {
    let mut app = app(true);
    // The shader of this solver never comes.
    app.sub_app_mut(RenderApp)
        .insert_resource(Solver::new(Handle::default()));
    let request = HumanRequest::from_recipe(noblewoman(IDLE));
    let root = app.world_mut().spawn(request).id();
    let (began, mut simple, mut complete) = (Instant::now(), None, None);
    while complete.is_none() {
        app.update();
        assert!(began.elapsed() < Duration::from_secs(60), "timed out");
        let clothes = shown(&mut app, root);
        if simple.is_none() && clothes.is_none() {
            continue;
        }
        assert!(
            clothes.is_some_and(|all| all.len() >= 3),
            "the human is gone"
        );
        match app.world().get::<HumanStage>(root).unwrap() {
            HumanStage::Simple => simple = simple.or(Some(began.elapsed())),
            HumanStage::Complete => complete = Some(began.elapsed()),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let [simple, complete] = [simple, complete].map(|time| time.unwrap().as_secs_f32());
    println!("simple after {simple:.2} s, complete after {complete:.2} s");
    assert!(simple < complete - WAITS.as_secs_f32());
    // Its garments follow the skin.
    let status = app.world().get::<HumanClothMotionStatus>(root);
    assert_eq!(status, Some(&HumanClothMotionStatus::Pending));
    assert!(!app.world().get::<Moving>(root).unwrap().shown);
}

#[test]
#[ignore = "needs a GPU, the packages and the painter"]
fn the_clothes_of_a_human_that_walks_go_with_its_steps_from_the_first_one_on() {
    let mut app = app(false);
    let request = HumanRequest::from_recipe(noblewoman(WALK));
    let root = app.world_mut().spawn(request).id();
    for (id, ways) in watch(&mut app, root, 100) {
        let ([first, far], [middle, most]) = (most(&ways[..8]), most(&ways[8..]));
        println!("{id}: {first:.1} and {far:.1} mm at first, {middle:.1} and {most:.1} mm later");
        assert!(first < 1.2 * middle && far < 1.2 * most, "{id}");
    }
}

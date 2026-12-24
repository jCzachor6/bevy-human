//! A human that appears in a simple form and gets its details later.
use super::*;
use crate::{
    HumanDiskCache, HumanInspection, HumanOwned, HumanPart, HumanPlugin, HumanSkeleton,
    shading::SurfaceMaterial, surfaces::Draws,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const RECIPE: &str = include_str!("../../../../assets/humans/hair-textured-crop.human.json");

fn recipe() -> HumanRecipe {
    HumanRecipe::from_json(RECIPE).unwrap().into_recipe()
}

/// An app without a renderer that behaves as if somebody looked.
fn app(progressive: bool) -> App {
    let packs = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("the folder of the packages");
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), HumanPlugin))
        .insert_resource(HumanPackageRegistry::from_package_root(packs).unwrap())
        .insert_resource(HumanProgressive(progressive))
        .init_resource::<Draws>();
    app
}

/// Run until something is true, and count the messages of the root meanwhile.
fn run(app: &mut App, until: impl Fn(&World) -> bool) -> [usize; 2] {
    let began = Instant::now();
    let mut counts = [0; 2];
    while !until(app.world()) {
        assert!(began.elapsed() < Duration::from_secs(180), "timed out");
        app.update();
        let world = app.world_mut();
        let mut ready = world.resource_mut::<Messages<HumanReady>>();
        counts[0] += ready.drain().count();
        let mut complete = world.resource_mut::<Messages<HumanComplete>>();
        counts[1] += complete.drain().count();
        std::thread::sleep(Duration::from_millis(1));
    }
    counts
}

fn stage(world: &World, root: Entity) -> Option<HumanStage> {
    world.get::<HumanStage>(root).copied()
}

/// The meshes and the images of an app some frames later.
fn settled(app: &mut App) -> [usize; 2] {
    for _ in 0..10 {
        app.update();
    }
    let world = app.world();
    [
        world.resource::<Assets<Mesh>>().len(),
        world.resource::<Assets<Image>>().len(),
    ]
}

/// The parts of a human with the bytes of their meshes and of their images.
fn looks(world: &mut World, root: Entity) -> BTreeMap<String, (Vec<u8>, usize)> {
    let mut parts = world.query::<(Entity, &HumanOwned, &HumanPart, &Mesh3d)>();
    let parts = parts
        .iter(world)
        .filter(|(_, owned, ..)| owned.root == root);
    let parts = parts.map(|(entity, _, part, mesh)| (entity, part.clone(), mesh.0.clone()));
    let parts = parts.collect::<Vec<_>>();
    let look = |(entity, part, mesh): (Entity, HumanPart, Handle<Mesh>)| {
        let mesh = world.resource::<Assets<Mesh>>().get(&mesh).unwrap();
        let material = SurfaceMaterial::of(world, entity).unwrap();
        let base = material.base(world);
        let images = base.into_iter().flat_map(|m| {
            [
                &m.base_color_texture,
                &m.normal_map_texture,
                &m.metallic_roughness_texture,
            ]
        });
        let images = images.flatten().map(|image| {
            let image = world.resource::<Assets<Image>>().get(image).unwrap();
            image.data.as_ref().map_or(0, |data| {
                data.iter().fold(data.len(), |sum, byte| {
                    sum.wrapping_mul(31).wrapping_add(usize::from(*byte))
                })
            })
        });
        let images = images.fold(0usize, |sum, image| sum.wrapping_mul(17) ^ image);
        let mesh = mesh.create_packed_vertex_buffer_data();
        (format!("{part:?}"), (mesh, images))
    };
    parts.into_iter().map(look).collect()
}

#[test]
#[ignore = "needs the packages and the painter"]
fn a_human_appears_simple_and_becomes_what_it_is_without_stages() {
    let mut shown = app(true);
    let root = shown
        .world_mut()
        .spawn(HumanRequest::from_recipe(recipe()))
        .id();
    let counts = run(&mut shown, |world| stage(world, root).is_some());
    assert_eq!(counts, [1, 0]);
    let world = shown.world_mut();
    assert_eq!(stage(world, root), Some(HumanStage::Simple));
    assert!(matches!(world.get(root), Some(HumanBuildState::Ready)));
    let joints = world.get::<HumanSkeleton>(root).unwrap().joints.clone();
    let generation = world.get::<HumanActive>(root).unwrap().generation;
    let simple = looks(world, root);
    // The cap has the place of the hair.
    assert!(simple.contains_key(&format!("{:?}", HumanPart::Hair)));

    let counts = run(&mut shown, |world| {
        stage(world, root) == Some(HumanStage::Complete)
    });
    assert_eq!(counts, [0, 1]);
    let world = shown.world_mut();
    assert_eq!(world.get::<HumanSkeleton>(root).unwrap().joints, joints);
    assert_eq!(
        world.get::<HumanActive>(root).unwrap().generation,
        generation
    );
    assert!(!world.get::<HumanInspection>(root).unwrap().hair.is_empty());
    let complete = looks(world, root);
    // Another human with the same images needs no simple form.
    let second = world.spawn(HumanRequest::from_recipe(recipe())).id();
    let counts = run(&mut shown, |world| stage(world, second).is_some());
    assert_eq!(counts, [1, 1]);
    assert_eq!(stage(shown.world(), second), Some(HumanStage::Complete));
    shown.world_mut().despawn(second);
    let kept = settled(&mut shown);

    let mut whole = app(false);
    let root = whole
        .world_mut()
        .spawn(HumanRequest::from_recipe(recipe()))
        .id();
    let counts = run(&mut whole, |world| stage(world, root).is_some());
    assert_eq!(counts, [1, 1]);
    let world = whole.world_mut();
    assert_eq!(stage(world, root), Some(HumanStage::Complete));
    assert!(looks(world, root) == complete, "the stages left a trace");
    assert_eq!(settled(&mut whole), kept, "the simple form left something");
}

#[test]
#[ignore = "needs the packages and the painter"]
fn a_human_of_an_earlier_run_appears_complete_and_is_the_same() {
    let name = format!("bevy-human-stages-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    let mut looked = Vec::new();
    for first in [HumanStage::Simple, HumanStage::Complete] {
        // Each app has its own registry and its own caches, as after a new start.
        let mut app = app(true);
        app.insert_resource(HumanDiskCache::new(&folder, u64::MAX));
        let request = HumanRequest::from_recipe(recipe());
        let root = app.world_mut().spawn(request).id();
        run(&mut app, |world| stage(world, root).is_some());
        assert_eq!(stage(app.world(), root), Some(first));
        run(&mut app, |world| {
            stage(world, root) == Some(HumanStage::Complete)
        });
        looked.push(looks(app.world_mut(), root));
    }
    let _ = std::fs::remove_dir_all(&folder);
    assert!(looked[0] == looked[1], "the disk changed the human");
}

#[test]
#[ignore = "needs the packages and the painter"]
fn a_simple_human_gets_its_details_whatever_the_host_does_and_never_loses_them() {
    let mut app = app(true);
    let root = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(recipe()))
        .id();
    run(&mut app, |world| stage(world, root).is_some());
    // The host takes the request away. The human stays, and so do its details.
    app.world_mut().entity_mut(root).remove::<HumanRequest>();
    run(&mut app, |world| {
        stage(world, root) == Some(HumanStage::Complete)
    });
    // Another recipe replaces it in one step.
    let mut other = recipe();
    other.face.seed += 1;
    app.world_mut()
        .entity_mut(root)
        .insert(HumanRequest::from_recipe(other));
    let generation = app.world().get::<HumanActive>(root).unwrap().generation;
    run(&mut app, |world| {
        assert_eq!(stage(world, root), Some(HumanStage::Complete));
        world.get::<HumanActive>(root).unwrap().generation != generation
    });
}

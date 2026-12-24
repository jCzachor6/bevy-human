//! The hair at every detail level: chosen by the cameras, shared by a crowd and released.
#![cfg(all(feature = "render", feature = "ips"))]
use bevy::{
    camera::{Viewport, visibility::VisibilityPlugin},
    prelude::*,
    time::TimeUpdateStrategy,
};
use bevy_human::{
    HumanResourceLimits,
    bevy_human_hair::{HairKind, HairMaterial, levels::budgets},
    human_core::recipe::{HairStyle, Skinning},
    prelude::*,
};
use std::{
    collections::HashSet,
    path::PathBuf,
    time::{Duration, Instant},
};

use HumanLodLevel::{L0, L1, L2, L3};

fn app() -> App {
    let packs = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        VisibilityPlugin,
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(HumanPackageRegistry::from_package_root(packs).unwrap())
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1. / 60.,
    )));
    app
}

fn recipe(style: HairStyle) -> HumanRecipe {
    let text = include_str!("../../../assets/humans/hair-loose-waves.human.json");
    let mut r = HumanRecipe::from_json(text).unwrap().into_recipe();
    r.rig.as_mut().unwrap().skinning = Skinning::Gpu4;
    let hair = r.hair.as_mut().unwrap();
    hair.style = style;
    hair.curl = None;
    hair.motion = false;
    r
}

/// What an actor draws for its hair.
struct Drawn {
    mesh: Handle<Mesh>,
    material: Handle<HairMaterial>,
    images: [Handle<Image>; 2],
    triangles: usize,
    /// The width of a layer of the fiber images.
    width: u32,
}

fn drawn(app: &mut App, root: Entity) -> Drawn {
    let mut parts = app.world_mut().query::<(
        &HumanOwned,
        &HumanPart,
        &Mesh3d,
        &MeshMaterial3d<HairMaterial>,
    )>();
    let world = app.world();
    let found = parts.iter(world).filter(|(owned, part, ..)| {
        // The shadow body has no part.
        owned.root == root && **part == HumanPart::Hair
    });
    let found = found.collect::<Vec<_>>();
    assert_eq!(found.len(), 1, "one hair surface");
    let (_, _, mesh, material) = found[0];
    let data = world.resource::<Assets<HairMaterial>>();
    let look = data.get(&material.0).unwrap();
    let images = [&look.fibers, &look.flow].map(Clone::clone);
    let store = world.resource::<Assets<Image>>();
    let widths = images.each_ref().map(|i| store.get(i).unwrap().width());
    assert_eq!(widths, [widths[0]; 2]);
    let indices = world.resource::<Assets<Mesh>>().get(&mesh.0).unwrap();
    Drawn {
        triangles: indices.indices().unwrap().len() / 3,
        mesh: mesh.0.clone(),
        material: material.0.clone(),
        images,
        width: widths[0],
    }
}

fn until(app: &mut App, what: &str, done: impl Fn(&World) -> bool) {
    let start = Instant::now();
    loop {
        app.update();
        if done(app.world()) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn active(world: &World, root: Entity) -> Option<HumanLodLevel> {
    if let Some(HumanBuildState::Failed(e)) = world.get(root) {
        panic!("{e}");
    }
    world.get::<HumanLodState>(root).map(|state| {
        assert!(state.problem.is_none(), "{:?}", state.problem);
        state.active
    })
}

/// A camera in front of the actor at the origin that shows it with this height in pixels.
fn view(pixels: f32) -> impl Bundle {
    let projection = PerspectiveProjection {
        fov: 0.5,
        ..default()
    };
    let distance = 1.7 * 0.5 * 1000. / (0.25f32.tan() * pixels);
    (
        Camera {
            viewport: Some(Viewport {
                physical_size: UVec2::new(1000, 1000),
                ..default()
            }),
            ..default()
        },
        Camera3d::default(),
        Projection::Perspective(projection),
        Transform::from_xyz(0., 0.85, distance).looking_at(Vec3::Y * 0.85, Vec3::Y),
    )
}

/// One actor from a crowd to a close-up and back. Every level has the same hair, and nothing
/// builds the human again.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real packages"]
fn a_camera_moves_from_a_crowd_to_a_close_up() {
    for style in [HairStyle::LooseWaves, HairStyle::WovenBraid] {
        let mut app = app();
        let camera = app.world_mut().spawn(view(60.)).id();
        let actor = (
            HumanRequest::from_recipe(recipe(style)),
            HumanCharacter::npc(),
        );
        let root = app.world_mut().spawn(actor).id();
        let mut ready = 0;
        let start = Instant::now();
        while active(app.world(), root) != Some(L3) {
            app.update();
            ready += app.world().resource::<Messages<HumanReady>>().len();
            // A distant actor never uploads the full hair.
            let meshes = app.world().resource::<Assets<Mesh>>();
            for (_, mesh) in meshes.iter() {
                assert!(mesh.count_vertices() < 20_000, "{}", mesh.count_vertices());
            }
            assert!(start.elapsed() < Duration::from_secs(120), "no L3");
        }
        let generation = app.world().get::<HumanActive>(root).unwrap().generation;
        let far = drawn(&mut app, root);
        assert!(
            far.triangles <= budgets(HairKind::Scalp)[3],
            "{}",
            far.triangles
        );
        let look = |app: &App, drawn: &Drawn| {
            let materials = app.world().resource::<Assets<HairMaterial>>();
            materials.get(&drawn.material).unwrap().look
        };
        let color = look(&app, &far);

        // Cross each threshold in both directions.
        let mut last = far.triangles;
        for (pixels, level) in [(150., L2), (400., L1), (800., L0)] {
            app.world_mut().entity_mut(camera).insert(view(pixels));
            until(&mut app, "a finer level", |w| {
                active(w, root) == Some(level)
            });
            let hair = drawn(&mut app, root);
            assert!(
                hair.triangles <= budgets(HairKind::Scalp)[level as usize],
                "{level:?}"
            );
            assert!(
                hair.triangles > last * 3 / 2,
                "{level:?}: {}",
                hair.triangles
            );
            assert_eq!(hair.width, far.width << (3 - level as u32), "{level:?}");
            assert_eq!(look(&app, &hair), color, "{level:?}");
            last = hair.triangles;
        }
        for (pixels, level) in [(400., L1), (150., L2), (60., L3)] {
            app.world_mut().entity_mut(camera).insert(view(pixels));
            until(&mut app, "a coarser level", |w| {
                active(w, root) == Some(level)
            });
            let hair = drawn(&mut app, root);
            assert!(hair.triangles < last, "{level:?}");
            last = hair.triangles;
        }
        assert_eq!(last, far.triangles);

        // A cut goes from the crowd to the close-up at once.
        let mut camera = app.world_mut().entity_mut(camera);
        camera.insert((view(900.), HumanCameraCut));
        let camera = camera.id();
        app.update();
        let state = app.world().get::<HumanLodState>(root).unwrap();
        assert_eq!(state.requested, L0);
        until(&mut app, "the cut", |w| active(w, root) == Some(L0));

        // A second observer nearby keeps the close level while the first one leaves.
        app.world_mut().spawn(view(900.));
        app.world_mut().entity_mut(camera).insert(view(60.));
        for _ in 0..90 {
            app.update();
            assert_eq!(active(app.world(), root), Some(L0));
        }

        ready += app.world().resource::<Messages<HumanReady>>().len();
        assert!(ready <= 2, "a level change is no new human: {ready}");
        let now = app.world().get::<HumanActive>(root).unwrap().generation;
        assert_eq!(now, generation);
    }
}

fn assets(app: &App) -> [usize; 3] {
    let world = app.world();
    [
        world.resource::<Assets<Mesh>>().len(),
        world.resource::<Assets<Image>>().len(),
        world.resource::<Assets<HairMaterial>>().len(),
    ]
}

/// Four actors near, twelve in the middle and sixteen far away. They share what they can,
/// some change their hair, and neither the first nor a second crowd leaves anything behind.
#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real packages"]
fn a_crowd_shares_its_hair_and_leaves_nothing() {
    let mut app = app();
    let empty = assets(&app);
    for cycle in 0..2 {
        let levels = [(L1, 4), (L2, 12), (L3, 16)];
        let levels = levels
            .iter()
            .flat_map(|&(level, n)| (0..n).map(move |_| level));
        let crowd = levels
            .enumerate()
            .map(|(i, level)| {
                let style = HairStyle::ALL[i % 5];
                let actor = (
                    HumanRequest::from_recipe(recipe(style)),
                    HumanCharacter::npc(),
                    HumanLod::Fixed(level),
                );
                (app.world_mut().spawn(actor).id(), style, level)
            })
            .collect::<Vec<_>>();
        let there = |w: &World| crowd.iter().all(|(e, _, l)| active(w, *e) == Some(*l));
        until(&mut app, "the crowd", there);

        // One mesh for each style and level, one set of images for each level.
        let mut meshes = HashSet::new();
        let mut images = HashSet::new();
        for &(root, _, level) in &crowd {
            let hair = drawn(&mut app, root);
            assert!(hair.triangles <= budgets(HairKind::Scalp)[level as usize]);
            meshes.insert(hair.mesh.id());
            images.extend(hair.images.map(|image| image.id()));
        }
        // Four near actors have four styles.
        assert_eq!(meshes.len(), 4 + 5 + 5);
        assert_eq!(images.len(), 3 * 2);

        // A change of the colour keeps the mesh and the images. The handles of this check must not
        // outlive it, or they would count as a leak below.
        {
            let (root, style, _) = crowd[20];
            let before = drawn(&mut app, root);
            let mut dyed = recipe(style);
            dyed.hair.as_mut().unwrap().tint = Some("#c8a050".into());
            let generation = app.world().get::<HumanActive>(root).unwrap().generation;
            let request = HumanRequest::from_recipe(dyed);
            app.world_mut().entity_mut(root).insert(request);
            let newer = |w: &World| w.get::<HumanActive>(root).unwrap().generation > generation;
            until(&mut app, "the new colour", newer);
            let after = drawn(&mut app, root);
            assert_eq!(before.mesh, after.mesh);
            assert_eq!(before.images, after.images);
            assert_ne!(before.material, after.material);
        }

        // Another style replaces only the hair.
        let body = |app: &mut App, root: Entity| {
            let mut parts = app
                .world_mut()
                .query::<(&HumanOwned, &HumanPart, &Mesh3d)>();
            let parts = parts.iter(app.world());
            let own = parts.filter(|(o, p, _)| o.root == root && **p != HumanPart::Hair);
            own.map(|(_, _, mesh)| mesh.0.id()).collect::<HashSet<_>>()
        };
        for &(root, style, level) in &crowd[4..8] {
            let next = HairStyle::ALL[(style as usize + 1) % 5];
            let before = body(&mut app, root);
            let old = drawn(&mut app, root).mesh;
            let generation = app.world().get::<HumanActive>(root).unwrap().generation;
            let request = HumanRequest::from_recipe(recipe(next));
            app.world_mut().entity_mut(root).insert(request);
            let newer = |w: &World| {
                w.get::<HumanActive>(root).unwrap().generation > generation
                    && active(w, root) == Some(level)
            };
            until(&mut app, "the new style", newer);
            assert_ne!(drawn(&mut app, root).mesh, old);
            assert_eq!(body(&mut app, root), before);
        }

        for (root, ..) in &crowd {
            let hidden = HumanHiddenParts::new([HumanPart::Hair]);
            app.world_mut().entity_mut(*root).insert(hidden);
        }
        for _ in 0..30 {
            app.update();
        }
        for (root, ..) in crowd {
            app.world_mut().despawn(root);
        }
        for _ in 0..30 {
            app.update();
        }
        // The cache keeps idle meshes for the next actor. Which ones depends on the order in which
        // the actors finish: one that changes its hair gives up a mesh that another one may just
        // have installed. So empty the cache first: what is left then is a leak.
        let limits = *app.world().resource::<HumanResourceLimits>();
        app.world_mut().insert_resource(HumanResourceLimits {
            mesh_bytes: 0,
            image_bytes: 0,
            ..limits
        });
        // A worker that prepares another level of an actor keeps its images until it ends.
        let started = Instant::now();
        while assets(&app) != empty && started.elapsed() < Duration::from_secs(20) {
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(assets(&app), empty, "crowd {cycle} leaves something");
        app.world_mut().insert_resource(limits);
    }
}

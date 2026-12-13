use super::*;
mod hair_motion;
mod runtime;
use crate::{
    HumanAnimation, HumanBuildState, HumanPackageRegistry, HumanPlugin, HumanRecipe, HumanRequest,
};
use bevy::{
    app::PluginsState, camera::RenderTarget, render::pipelined_rendering::PipelinedRenderingPlugin,
    time::TimeUpdateStrategy, window::ExitCondition, winit::WinitPlugin,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const FRAME: Duration = Duration::from_nanos(16_666_667);

#[test]
fn removing_the_marker_clears_the_status_on_a_headless_host() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        HumanPlugin,
        HumanClothPlugin,
    ));
    assert!(!live_renderer(app.world()));
    let root = app.world_mut().spawn(HumanCloth).id();
    let other = app.world_mut().spawn(HumanCloth).id();
    app.update();
    assert_eq!(app.world().get(root), Some(&HumanClothStatus::Waiting));
    app.world_mut().entity_mut(root).remove::<HumanCloth>();
    app.world_mut()
        .entity_mut(other)
        .remove::<HumanCloth>()
        .insert(HumanCloth);
    app.update();
    assert!(app.world().get::<HumanClothStatus>(root).is_none());
    assert!(app.world().get::<ClothEpoch>(root).is_none());
    assert_eq!(app.world().get(other), Some(&HumanClothStatus::Waiting));
    app.world_mut().entity_mut(root).insert(HumanCloth);
    app.update();
    assert_eq!(app.world().get(root), Some(&HumanClothStatus::Waiting));
}

/// The kernel selection is complete: every solver uses the generated kernels that the device
/// selected, or has recorded why it cannot, or every solver uses the existing kernels.
pub(super) fn networks_settled(app: &App) -> bool {
    let state = app.sub_app(RenderApp).world().resource::<RenderState>();
    if !state.generated.settled() {
        return false;
    }
    let ready = state.generated.ready();
    if ready != state.generated.target() {
        return false;
    }
    // A forced backend must not pass on the existing kernels after a failure.
    if !state.generated.reject_self_test {
        assert_eq!(
            ready,
            state.generated.wanted(),
            "requested generated kernels are not in use: {:?}",
            state.generated.failures()
        );
    }
    let solvers = state
        .instances
        .values()
        .map(|i| (i.solver.network(), i.rejected))
        .chain(state.hair.networks());
    solvers.into_iter().all(|(active, rejected)| match ready {
        None => active == gpu::Active::Existing,
        Some(kind) => active == gpu::Active::Generated(kind) || rejected == Some(kind),
    })
}

/// The network kernels of every live solver, for the test log.
pub(super) fn network_summary(app: &App) -> String {
    let state = app.sub_app(RenderApp).world().resource::<RenderState>();
    let describe = |active: gpu::Active, rejected: Option<gpu::Kind>| match (active, rejected) {
        (gpu::Active::Generated(kind), _) => kind.name().to_string(),
        (gpu::Active::Existing, Some(kind)) => format!("existing ({} rejected)", kind.name()),
        (gpu::Active::Existing, None) => "existing".into(),
    };
    let body: Vec<_> = state
        .instances
        .values()
        .map(|i| format!("body {}", describe(i.solver.network(), i.rejected)))
        .chain(
            state
                .hair
                .networks()
                .into_iter()
                .map(|(a, r)| format!("hair {}", describe(a, r))),
        )
        .collect();
    body.join(", ")
}

fn wait_generation(app: &mut App, root: Entity, generation: u64) {
    let start = Instant::now();
    loop {
        app.update();
        if let Some(HumanBuildState::Failed(e)) = app.world().get(root) {
            panic!("human build failed: {e}");
        }
        if let Some(HumanClothStatus::Skinned(reason)) = app.world().get(root) {
            panic!("cloth fell back: {reason}");
        }
        let state = app.sub_app(RenderApp).world().resource::<RenderState>();
        if state
            .instances
            .keys()
            .any(|k| k.0 == root && k.1 == generation)
            && networks_settled(app)
        {
            eprintln!("network kernels: {}", network_summary(app));
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "timed out waiting for cloth generation {generation}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

struct Sample {
    shirt: Vec<Vec3>,
    free_delta: f32,
    steps: u64,
    resets: u64,
}

// Read the actual shared Bevy vertex allocation after the render graph has run.
fn render_vertices(app: &App, handle: &Handle<Mesh>) -> (usize, Vec<usize>, Vec<f32>) {
    let rw = app.sub_app(RenderApp).world();
    let mesh = rw
        .resource::<RenderAssets<RenderMesh>>()
        .get(handle.id())
        .unwrap();
    let mut attrs = vec![
        Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
        Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
    ];
    if mesh.layout.0.contains(Mesh::ATTRIBUTE_TANGENT) {
        attrs.push(Mesh::ATTRIBUTE_TANGENT.at_shader_location(2));
    }
    attrs.push(Mesh::ATTRIBUTE_UV_0.at_shader_location(3));
    let layout = mesh.layout.0.get_layout(&attrs).unwrap();
    let stride = layout.array_stride as usize / 4;
    let off: Vec<_> = layout
        .attributes
        .iter()
        .map(|a| a.offset as usize / 4)
        .collect();
    let slice = rw
        .resource::<MeshAllocator>()
        .mesh_vertex_slice(&handle.id())
        .unwrap();
    let words = gpu::tests::read(
        rw.resource::<RenderDevice>().wgpu_device(),
        rw.resource::<RenderQueue>(),
        slice.buffer,
        slice.range.start as u64 * layout.array_stride,
        slice.range.len() * stride,
    );
    (stride, off, words)
}

fn sample(app: &App, root: Entity) -> Sample {
    let f = app
        .world()
        .resource::<Frames>()
        .inputs
        .iter()
        .find(|f| f.key.0 == root)
        .unwrap();
    let rw = app.sub_app(RenderApp).world();
    let solver = &rw.resource::<RenderState>().instances[&f.key].solver;
    let assets = app.world().resource::<Assets<Mesh>>();
    let cpu = assets.get(&f.mesh).unwrap();
    let Some(VertexAttributeValues::Float32x3(expected)) = cpu.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!()
    };
    let Some(VertexAttributeValues::Float32x2(uv)) = cpu.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!()
    };
    let (stride, off, words) = render_vertices(app, &f.mesh);
    assert_eq!(expected.len() * stride, words.len());
    let mut logical = HashMap::new();
    let mut seams = 0;
    let mut pins = 0;
    let mut free_delta = 0.0f32;
    let mut shirt = Vec::new();
    for (r, vertex) in words.chunks_exact(stride).enumerate() {
        assert_eq!(&vertex[off[3]..off[3] + 2], &uv[r], "UV changed");
        let p = Vec3::from_slice(&vertex[off[0]..]);
        let skinned = Vec3::from_array(expected[r]);
        if r >= f.topology.render_map.len() {
            assert_eq!(p, skinned, "trouser vertex {r} changed");
            continue;
        }
        let l = f.topology.render_map[r] as usize;
        assert!(p.is_finite());
        if let Some(prior) = logical.insert(l, p) {
            assert_eq!(p, prior, "UV seam split at vertex {l}");
            seams += 1;
        }
        if f.topology.pinned[l] {
            assert!(p.distance(skinned) < 2e-6, "pin {l} missed its target");
            pins += 1;
        } else {
            free_delta = free_delta.max(p.distance(skinned));
        }
        let n = Vec3::from_slice(&vertex[off[1]..]);
        let t = Vec3::from_slice(&vertex[off[2]..]);
        assert!(
            (n.length() - 1.).abs() < 1e-3
                && (t.length() - 1.).abs() < 1e-3
                && n.dot(t).abs() < 2e-3,
            "invalid shading frame {r}: {n} {t}"
        );
        assert_eq!(vertex[off[2] + 3].abs(), 1.);
        shirt.push(p);
    }
    assert!(seams > 0 && pins > 0 && pins < shirt.len() && shirt.len() < expected.len());
    Sample {
        shirt,
        free_delta,
        steps: solver.steps,
        resets: solver.resets,
    }
}

fn check_body_tangents(app: &mut App, root: Entity) {
    let mut bodies = app.world_mut().query::<(
        &HumanOwned,
        &crate::HumanPart,
        &Mesh3d,
        &crate::skin::FittedTangents,
    )>();
    let mut count = 0;
    for (owner, part, handle, fitted) in bodies.iter(app.world()) {
        if owner.root != root || *part != crate::HumanPart::Body {
            continue;
        }
        count += 1;
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(&handle.0)
            .unwrap();
        let Some(VertexAttributeValues::Float32x4(ts)) = mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        else {
            panic!("missing body tangents")
        };
        let Some(VertexAttributeValues::Float32x3(ns)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("missing body normals")
        };
        assert_eq!(fitted.0.len(), ts.len());
        for i in mesh.indices().unwrap().iter() {
            let t = Vec3::from_slice(&ts[i]);
            assert!(t.is_finite() && (t.length() - 1.).abs() < 1e-4);
            assert!(t.dot(Vec3::from_array(ns[i])).abs() < 1e-4);
            assert_eq!(ts[i][3], fitted.0[i][3]);
            assert_eq!(ts[i][3].abs(), 1.);
        }
    }
    assert_eq!(count, 1, "only the fitted body can use this path");
}

fn check_skinned_mesh(app: &App, mesh: &Handle<Mesh>) {
    let (stride, offsets, words) = render_vertices(app, mesh);
    let cpu = app.world().resource::<Assets<Mesh>>().get(mesh).unwrap();
    let Some(VertexAttributeValues::Float32x3(expected)) = cpu.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing skinned positions");
    };
    assert_eq!(words.len(), expected.len() * stride);
    for (v, p) in words.chunks_exact(stride).zip(expected) {
        assert_eq!(
            &v[offsets[0]..offsets[0] + 3],
            p,
            "restore the skinned mesh while paused"
        );
    }
}

fn render_app() -> (App, PathBuf) {
    render_app_with(default())
}

/// A headless renderer on a device created from `settings`.
pub(super) fn render_app_with(settings: bevy::render::settings::WgpuSettings) -> (App, PathBuf) {
    let root_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packs = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root_dir.join("assets/packs"));
    let registry = HumanPackageRegistry::from_package_root(packs).unwrap();
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .build()
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(bevy::render::RenderPlugin {
                render_creation: settings.into(),
                ..default()
            })
            .disable::<bevy::log::LogPlugin>()
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>(),
    )
    .add_plugins((
        HumanPlugin,
        HumanClothPlugin,
        HumanSoftBodyPlugin,
        HumanHairPlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
    while app.plugins_state() != PluginsState::Ready {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    let image = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            1280,
            720,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    app.world_mut().spawn((
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::Reinhard,
        RenderTarget::Image(image.into()),
        Transform::from_xyz(0., 1., 3.).looking_at(Vec3::Y, Vec3::Y),
    ));
    (app, root_dir)
}

#[test]
#[ignore = "requires a native GPU and the pinned wardrobe and UAL1 packs"]
fn dressed_walk_render_and_playback_lifecycle() {
    let (mut app, root_dir) = render_app();
    let walking =
        std::fs::read_to_string(root_dir.join("assets/humans/dressed-walk.human.json")).unwrap();
    let mut recipe = HumanRecipe::from_json(&walking).unwrap().into_recipe();
    let a = app
        .world_mut()
        .spawn((HumanRequest::from_recipe(recipe.clone()), HumanCloth))
        .id();
    let mut second = recipe.clone();
    second.pose.animation.as_mut().unwrap().time_seconds = 0.43;
    let b = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(second),
            HumanCloth,
            Transform::from_xyz(1.7, 0., 0.),
        ))
        .id();
    wait_generation(&mut app, a, 1);
    wait_generation(&mut app, b, 1);
    // Start from known phases after both asynchronous builds finish.
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .seek(0.);
    app.world_mut()
        .get_mut::<HumanAnimation>(b)
        .unwrap()
        .seek(0.43);
    app.update();
    let first = sample(&app, a);
    check_body_tangents(&mut app, a);
    check_body_tangents(&mut app, b);
    let inputs = &app.world().resource::<Frames>().inputs;
    let profile = &inputs.iter().find(|f| f.key.0 == a).unwrap().topology;
    let nodes = profile.graph.offsets.len() - 1;
    // Keep only the moving patch and its immediate pinned boundary in the scale pool.
    assert_eq!(profile.shirt, 810);
    assert_eq!(profile.rest.len() - profile.shirt, 886);
    assert_eq!(profile.pinned[..nodes].iter().filter(|&&p| !p).count(), 238);
    assert_eq!(nodes, 278);
    assert!(profile.pinned[nodes..].iter().all(|&p| p));
    for (i, &[a, b]) in profile.contact_edges.iter().enumerate() {
        let moving = !profile.pinned[a as usize] || !profile.pinned[b as usize];
        assert_eq!(moving, i < profile.moving_edges as usize);
    }
    for v in 0..nodes {
        let start = profile.graph.offsets[v] as usize;
        let end = profile.graph.offsets[v + 1] as usize;
        let row = &profile.graph.indices[start..end];
        assert!(row.iter().all(|&i| (i as usize) < nodes));
        assert!(row.iter().any(|&i| !profile.pinned[i as usize]));
    }
    for _ in 0..3 {
        for _ in 0..80 {
            app.update();
        }
        let x = sample(&app, a);
        let y = sample(&app, b);
        eprintln!(
            "walk cycle: {} fixed steps, hem displacement {:.5} m / {:.5} m",
            x.steps, x.free_delta, y.free_delta
        );
        // Catch a frozen shirt or excessive stretch on this walk. This is a test threshold.
        for delta in [x.free_delta, y.free_delta] {
            assert!(
                (0.0002..=0.06).contains(&delta),
                "unexpected hem travel {delta} m"
            );
        }
        assert_eq!(x.resets, first.resets);
        assert!(
            x.shirt
                .iter()
                .zip(&y.shirt)
                .any(|(a, b)| a.distance(*b) > 0.01)
        );
    }
    let playing = sample(&app, a);
    assert_eq!(playing.steps - first.steps, 1200);
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .set_paused(true);
    for _ in 0..6 {
        app.update();
    }
    let frozen = sample(&app, a);
    assert_eq!(playing.shirt, frozen.shirt);
    assert_eq!(playing.steps, frozen.steps);
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .seek(0.7);
    app.update();
    let sought = sample(&app, a);
    assert!(sought.free_delta < 2e-6);
    assert_eq!(sought.resets, frozen.resets + 1);
    {
        let mut anim = app.world_mut().get_mut::<HumanAnimation>(a).unwrap();
        anim.set_paused(false);
        anim.set_root_motion(RootMotion::Extract);
    }
    app.update();
    let extract = sample(&app, a);
    assert_eq!(extract.resets, sought.resets + 1);
    for _ in 0..12 {
        app.update();
    }
    assert!(sample(&app, a).free_delta > 0.0002);
    let other = app
        .world()
        .resource::<HumanPackageRegistry>()
        .adapted_clip(
            app.world().get::<HumanInspection>(a).unwrap(),
            &"ual.core/animations/in_place/Idle_Loop".parse().unwrap(),
        )
        .unwrap();
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .set_clip(other);
    app.update();
    let clip = sample(&app, a);
    assert_eq!(clip.resets, extract.resets + 1);
    assert!(clip.free_delta < 2e-6);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        35,
    )));
    app.update();
    let capped = sample(&app, a);
    assert_eq!(capped.resets, clip.resets + 1);
    assert_eq!(capped.steps, clip.steps);
    assert!(capped.free_delta < 2e-6);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
    app.world_mut()
        .entity_mut(a)
        .insert(HumanRequest::from_recipe(recipe.clone()));
    app.update();
    let same = sample(&app, a);
    assert_eq!(same.resets, capped.resets + 1);
    assert!(same.free_delta < 2e-6);
    recipe.pose.animation.as_mut().unwrap().time_seconds = 0.21;
    let before = sample(&app, b);
    app.world_mut()
        .entity_mut(a)
        .insert(HumanRequest::from_recipe(recipe));
    wait_generation(&mut app, a, 2);
    let reloaded = sample(&app, a);
    assert_eq!(reloaded.steps, 0);
    assert!(reloaded.free_delta < 2e-6);
    assert!(
        !app.sub_app(RenderApp)
            .world()
            .resource::<RenderState>()
            .instances
            .contains_key(&(a, 1, true, None))
    );
    assert!(sample(&app, b).steps > before.steps);
    app.world_mut().get_mut::<Transform>(a).unwrap().scale = Vec3::splat(1.1);
    app.update();
    assert!(
        matches!(app.world().get::<HumanClothStatus>(a),Some(HumanClothStatus::Skinned(s)) if s.contains("scale"))
    );
    let mesh = app
        .world()
        .resource::<Frames>()
        .inputs
        .iter()
        .find(|f| f.key.0 == b)
        .unwrap()
        .mesh
        .clone();
    app.world_mut()
        .get_mut::<HumanAnimation>(b)
        .unwrap()
        .set_paused(true);
    app.update();
    {
        let rw = app.sub_app(RenderApp).world();
        let healthy = &rw.resource::<RenderState>().instances[&(b, 1, true, None)].solver;
        gpu::tests::inject_non_finite_fault(healthy, rw.resource::<RenderQueue>());
    }
    for _ in 0..8 {
        app.update();
        let rw = app.sub_app(RenderApp).world();
        rw.resource::<RenderDevice>()
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        if matches!(
            app.world().get::<HumanClothStatus>(b),
            Some(HumanClothStatus::Skinned(_))
        ) {
            break;
        }
    }
    assert!(
        matches!(app.world().get::<HumanClothStatus>(b), Some(HumanClothStatus::Skinned(reason)) if reason.contains("non-finite"))
    );
    assert!(
        !app.sub_app(RenderApp)
            .world()
            .resource::<RenderState>()
            .instances
            .contains_key(&(b, 1, true, None))
    );
    check_skinned_mesh(&app, &mesh);
    let retry = app.world().get::<HumanRequest>(b).unwrap().clone();
    app.world_mut().entity_mut(b).insert(retry);
    wait_generation(&mut app, b, 1);
    let recovered = sample(&app, b);
    assert_eq!(recovered.steps, 0);
    assert!(recovered.free_delta < 2e-6);

    // A game can switch between simulated and skinned clothing without a new human.
    app.world_mut()
        .get_mut::<HumanAnimation>(b)
        .unwrap()
        .set_paused(false);
    for _ in 0..12 {
        app.update();
    }
    app.world_mut()
        .get_mut::<HumanAnimation>(b)
        .unwrap()
        .set_paused(true);
    app.update();
    assert!(sample(&app, b).free_delta > 0.0002);
    app.world_mut().entity_mut(b).remove::<HumanCloth>();
    app.update();
    assert!(app.world().get::<HumanClothStatus>(b).is_none());
    assert!(
        !app.sub_app(RenderApp)
            .world()
            .resource::<RenderState>()
            .instances
            .contains_key(&(b, 1, true, None))
    );
    check_skinned_mesh(&app, &mesh);
    check_body_tangents(&mut app, b);
    app.world_mut().entity_mut(b).insert(HumanCloth);
    wait_generation(&mut app, b, 1);
    let enabled = sample(&app, b);
    assert_eq!(enabled.steps, 0);
    assert!(enabled.free_delta < 2e-6);
}

fn sample_jelly(app: &App, root: Entity) -> (f32, f32, f32) {
    let frame = app
        .world()
        .resource::<Frames>()
        .inputs
        .iter()
        .find(|f| f.key.0 == root)
        .unwrap();
    let t = &frame.topology;
    let j = t.jelly.as_ref().unwrap();
    let rw = app.sub_app(RenderApp).world();
    let solver = &rw
        .resource::<RenderState>()
        .instances
        .get(&frame.key)
        .unwrap_or_else(|| {
            panic!(
                "lost Jelly instance: {:?}",
                app.world()
                    .resource::<Feedback>()
                    .0
                    .lock()
                    .unwrap()
                    .get(&frame.key)
                    .map(|r| &r.status)
            )
        })
        .solver;
    let positions = gpu::tests::read(
        rw.resource::<RenderDevice>().wgpu_device(),
        rw.resource::<RenderQueue>(),
        gpu::tests::positions(solver),
        0,
        t.rest.len() * 4,
    );
    let at = |i: u32| Vec3::from_slice(&positions[4 * i as usize..]);
    let mut total = 0.;
    let mut reference = 0.;
    let mut worst = f32::INFINITY;
    for (tet, material) in j.tets.iter().zip(&j.material) {
        let [a, b, c, d] = tet.map(at);
        let vol = Mat3::from_cols(b - a, c - a, d - a).determinant() / 6.;
        assert!(vol.is_finite());
        worst = worst.min(vol / material[0]);
        total += vol;
        reference += material[0];
    }
    let body = frame.body_mesh.as_ref().unwrap();
    let cpu = app.world().resource::<Assets<Mesh>>().get(body).unwrap();
    let Some(VertexAttributeValues::Float32x3(expected)) = cpu.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!()
    };
    let (stride, off, words) = render_vertices(app, body);
    let mut delta = 0f32;
    let mut shared = HashMap::new();
    for v in &j.vertices {
        if v[7] == 0 {
            continue;
        }
        let r = v[6] as usize;
        let p = Vec3::from_slice(&words[stride * r + off[0]..]);
        let n = Vec3::from_slice(&words[stride * r + off[1]..]);
        assert!(p.is_finite() && (n.length() - 1.).abs() < 1e-3);
        if let Some(other) = shared.insert(v[0], p) {
            assert_eq!(p, other);
        }
        delta = delta.max(p.distance(Vec3::from_array(expected[r])));
    }
    (delta, worst, total / reference)
}

#[test]
#[ignore = "requires a native GPU and the pinned hm08, wardrobe and UAL1 packs"]
fn jelly_playback_and_render() {
    let (mut app, root_dir) = render_app();
    for preset in ["casual-suit", "mannequin"] {
        let json = std::fs::read_to_string(
            root_dir.join(format!("assets/humans/jelly-{preset}.human.json")),
        )
        .unwrap();
        let recipe = HumanRecipe::from_json(&json).unwrap().into_recipe();
        let root = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(recipe))
            .id();
        wait_generation(&mut app, root, 1);
        assert!(app.world().get::<HumanSoftBody>(root).is_some());
        assert_eq!(
            app.world().get::<HumanCloth>(root).is_some(),
            preset == "casual-suit"
        );
        let mut peaks = Vec::new();
        for name in [
            "Idle_Loop",
            "Walk_Loop",
            "Jog_Fwd_Loop",
            "Sprint_Loop",
            "Jump_Start",
            "Jump_Land",
        ] {
            let clip = app
                .world()
                .resource::<HumanPackageRegistry>()
                .adapted_clip(
                    app.world().get::<HumanInspection>(root).unwrap(),
                    &format!("ual.core/animations/in_place/{name}")
                        .parse()
                        .unwrap(),
                )
                .unwrap();
            {
                let mut animation = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
                animation.playback.looping = name.ends_with("_Loop");
                animation.set_clip(clip);
                animation.seek(0.);
            }
            app.update();
            assert!(sample_jelly(&app, root).0 < 2e-6);
            let mut peak = 0f32;
            let mut min_j = 1f32;
            let mut volume_error = 0f32;
            for _ in 0..15 {
                for _ in 0..5 {
                    app.update();
                }
                let (d, j, v) = sample_jelly(&app, root);
                peak = peak.max(d);
                min_j = min_j.min(j);
                volume_error = volume_error.max((v - 1.).abs());
            }
            eprintln!(
                "{preset} {name} peak={peak:.5} m, min J={min_j:.3}, volume error={volume_error:.3}"
            );
            peaks.push(peak);
            assert!(peak < 0.05 && min_j > 0.3 && volume_error < 0.10);
            if preset == "casual-suit" && name == "Walk_Loop" {
                assert!(sample(&app, root).free_delta > 0.0002);
            }
        }
        assert!((0.0001..0.012).contains(&peaks[1]));
        assert!(peaks[2].min(peaks[3]) > 2. * peaks[1]);
        app.world_mut()
            .get_mut::<HumanAnimation>(root)
            .unwrap()
            .set_paused(true);
        app.update();
        let frozen = sample_jelly(&app, root);
        app.update();
        assert_eq!(frozen, sample_jelly(&app, root));
        app.world_mut()
            .get_mut::<Transform>(root)
            .unwrap()
            .translation
            .x += 1.;
        app.update();
        assert!(sample_jelly(&app, root).0 < 2e-6);
        let body = app.world().resource::<Frames>().inputs[0]
            .body_mesh
            .clone()
            .unwrap();
        app.world_mut().entity_mut(root).remove::<HumanSoftBody>();
        app.update();
        check_skinned_mesh(&app, &body);
        assert_eq!(
            app.world().get::<HumanSoftBodyStatus>(root).is_some(),
            preset == "casual-suit"
        );
        app.world_mut().despawn(root);
        app.update();
    }
}

#[test]
fn recipe_reload_preserves_host_settings_and_removes_recipe_markers() {
    let mut world = World::new();
    world.insert_resource(RenderAvailable(false));
    let root = world.spawn_empty().id();
    let profile = Profile {
        eligible: true,
        firmness: 0.5,
    };
    let mut physics = human_core::recipe::Physics::default();
    physics.breasts.enabled = true;
    physics.hair.enabled = true;
    physics.hair.stiffness = 1.3;
    physics.cloth.enabled = true;
    physics.breasts.damping = 1.5;
    install(&mut world, root, profile, physics);
    assert_eq!(world.get::<HumanSoftBody>(root).unwrap().damping, 1.5);
    assert_eq!(world.get::<HumanHair>(root).unwrap().stiffness, 1.3);
    physics.hair.stiffness = 1.1;
    assert!(world.get::<HumanCloth>(root).is_some());
    physics.breasts.damping = 0.5;
    install(&mut world, root, profile, physics);
    assert_eq!(world.get::<HumanSoftBody>(root).unwrap().damping, 0.5);
    let custom = HumanSoftBody {
        stiffness: 1.25,
        damping: 1.0,
    };
    assert_eq!(world.get::<HumanHair>(root).unwrap().stiffness, 1.1);
    world.entity_mut(root).insert(custom);
    install(&mut world, root, profile, default());
    assert_eq!(world.get::<HumanSoftBody>(root), Some(&custom));
    assert!(world.get::<HumanHair>(root).is_none());
    world.entity_mut(root).insert(HumanHair::default());
    assert!(world.get::<HumanCloth>(root).is_none());
    world
        .entity_mut(root)
        .remove::<HumanSoftBody>()
        .insert(HumanCloth);
    install(&mut world, root, profile, physics);
    install(&mut world, root, profile, default());
    assert!(world.get::<HumanSoftBody>(root).is_none());
    assert_eq!(world.get::<HumanHair>(root), Some(&HumanHair::default()));
    assert!(world.get::<HumanCloth>(root).is_some());
}

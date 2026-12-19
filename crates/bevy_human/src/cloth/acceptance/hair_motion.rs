use super::*;

fn recipe(name: &str) -> human_core::recipe::HumanRecipe {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../assets/humans/hair-{name}.human.json"));
    HumanRecipe::from_json(&std::fs::read_to_string(path).unwrap())
        .unwrap()
        .into_recipe()
}

fn wait_hair(app: &mut App, root: Entity) {
    let start = Instant::now();
    loop {
        app.update();
        if let Some(HumanBuildState::Failed(e)) = app.world().get(root) {
            panic!("build failed: {e}")
        }
        match app.world().get::<HumanHairStatus>(root) {
            Some(HumanHairStatus::Skinned(s)) => panic!("hair fell back: {s}"),
            Some(HumanHairStatus::Simulating { .. }) => return,
            _ => assert!(
                start.elapsed() < Duration::from_secs(60),
                "timed out waiting for hair"
            ),
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn solver(app: &App, root: Entity) -> &gpu::HairSolver {
    app.sub_app(RenderApp)
        .world()
        .resource::<RenderState>()
        .hair
        .solver(root)
        .unwrap_or_else(|| panic!("lost hair: {:?}", app.world().get::<HumanHairStatus>(root)))
}

fn read(app: &App, b: &wgpu::Buffer) -> Vec<Vec3> {
    let rw = app.sub_app(RenderApp).world();
    let data = gpu::tests::read(
        rw.resource::<RenderDevice>().wgpu_device(),
        rw.resource::<RenderQueue>(),
        b,
        0,
        b.size() as usize / 4,
    );
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|p| Vec3::from_slice(p))
        .collect()
}

fn switch(app: &mut App, root: Entity, name: &str) {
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
    let mut anim = app.world_mut().get_mut::<HumanAnimation>(root).unwrap();
    anim.playback.looping = name.ends_with("_Loop");
    anim.set_clip(clip);
    anim.seek(0.);
}

fn measure(app: &App, root: Entity) -> (f32, f32, f32) {
    let f = &app.world().resource::<Frames>().hair[0];
    let g = &f.fit.guides;
    let [positions, anchors] = solver(app, root).buffers().map(|b| read(app, b));
    let mut max_delta = 0.0f32;
    for (i, &p) in positions.iter().enumerate() {
        assert!(p.is_finite());
        let delta = p.distance(anchors[i]);
        if g.pinned[i] {
            assert!(delta < 1e-6, "root {i} moved by {delta}");
        }
        max_delta = max_delta.max(delta);
    }
    let mut jacobian = 1.0f32;
    let mut volume = 0.0f32;
    if let Some(solid) = &g.volume {
        let mut total = 0.;
        for (&ids, m) in solid.tets.iter().zip(&solid.material) {
            let [a, b, c, d] = ids.map(|j| positions[j as usize]);
            let current = Mat3::from_cols(b - a, c - a, d - a).determinant() / 6.;
            jacobian = jacobian.min(current / m[0]);
            volume += current;
            total += m[0];
        }
        volume = (volume / total - 1.).abs();
    } else if max_delta > 1e-6 {
        // A seek starts at the fitted pose. The length bound applies from
        // the first completed step.
        for b in &g.rods.bends {
            let [i, j] = [b[1] as usize, b[2] as usize];
            let ratio = positions[i].distance(positions[j]) / g.points[i].distance(g.points[j]);
            assert!(
                (0.939..=1.041).contains(&ratio),
                "length ratio {ratio} segment {i}-{j} displacement {max_delta}"
            );
        }
    }
    (max_delta, jacobian, volume)
}

// Inspect the attributes which Bevy draws, including the two sides of UV seams.
fn drawn(app: &App) -> Vec<Vec3> {
    let f = &app.world().resource::<Frames>().hair[0];
    let (stride, off, words) = render_vertices(app, &f.mesh);
    assert_eq!(words.len(), stride * f.fit.vertices.len());
    if f.fit.kind != human_core::profile::hm08::Hair::Afro {
        assert_eq!(off.len(), 4, "anisotropic hair needs tangents");
    }
    let mut logical = vec![Vec3::NAN; f.fit.logical.len()];
    let mesh = app.world().resource::<Assets<Mesh>>().get(&f.mesh).unwrap();
    let Some(VertexAttributeValues::Float32x3(skinned)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing skinned hair")
    };
    let mut scalp = 0;
    let mut seams = 0;
    for (r, attrib) in words.chunks_exact(stride).enumerate() {
        let v = f.fit.vertices[r];
        let l = v[0] as usize;
        let p = Vec3::from_slice(&attrib[off[0]..]);
        assert!(p.is_finite());
        let normal = Vec3::from_slice(&attrib[off[1]..]);
        assert!(
            normal.is_finite() && (normal.length() - 1.).abs() < 1e-3,
            "normal {normal}"
        );
        if off.len() == 4 {
            let tangent = Vec3::from_slice(&attrib[off[2]..]);
            assert!(
                (tangent.length() - 1.).abs() < 0.001 && tangent.dot(normal).abs() < 0.002,
                "tangent {tangent}, normal {normal}"
            );
        }
        let uv = *off.last().unwrap();
        assert_eq!(
            [attrib[uv].to_bits(), attrib[uv + 1].to_bits()],
            [v[4], v[5]]
        );
        if logical[l].is_finite() {
            assert_eq!(logical[l], p);
            seams += 1;
        }
        if v[7] == 0 {
            assert_eq!(p, Vec3::from_array(skinned[r]), "scalp {l}");
            scalp += 1;
        } else if f.fit.guides.weights[l][4..].iter().all(|&b| b == 0) {
            let fitted = f
                .inverse
                .transform_point3(f.pose.head.transform_point3(f.fit.logical[l]));
            assert!(p.distance(fitted) < 2e-6, "detached root {l}");
        }
        logical[l] = p;
    }
    assert!(seams > 0);
    if f.fit.kind == human_core::profile::hm08::Hair::Short {
        assert!(scalp > 0 && scalp < skinned.len());
    }
    logical
}

#[test]
#[ignore = "needs Metal or Vulkan, the hm08, wardrobe, hair and UAL1 packs"]
fn local_simulation_follows_sprinting_and_strafing() {
    let (mut app, _) = render_app();
    let root = app
        .world_mut()
        .spawn((
            HumanRequest::from_recipe(recipe("long")),
            HumanSimulationSettings {
                local_space: true,
                max_iterations: 2,
                ..default()
            },
        ))
        .id();
    wait_hair(&mut app, root);
    for (name, velocity) in [
        ("Sprint_Loop", Vec3::Z * 7.5),
        ("Jog_Left_Loop", Vec3::X * 3.6),
        ("Jog_Right_Loop", Vec3::NEG_X * 3.6),
        ("Crouch_Left_Loop", Vec3::X * 1.8),
        ("Crouch_Right_Loop", Vec3::NEG_X * 1.8),
    ] {
        switch(&mut app, root, name);
        app.update();
        let start = sample(&app, root);
        // The fit must not push the side folds forward on each fitting pass.
        assert!(
            start.free_delta < 0.02,
            "initial fit moved by {} m",
            start.free_delta
        );
        let mut peak = 0.0f32;
        let mut garment = 0.0f32;
        let mut soft = 0.0f32;
        let mut worst = 1.0f32;
        let mut volume = 0.0f32;
        let mut min_gap = f32::INFINITY;
        for i in 1..=60 {
            {
                let mut transform = app.world_mut().get_mut::<Transform>(root).unwrap();
                transform.rotate_y(0.04);
                let delta = transform.rotation * velocity / 60.;
                transform.translation += delta;
            }
            app.update();
            if i % 5 == 0 {
                min_gap = min_gap.min(rear_clearance(&app, root).1);
                peak = peak.max(measure(&app, root).0);
                let frame = &app.world().resource::<Frames>().inputs[0];
                let tunic_sample = sample(&app, root);
                let fitted = tunic_sample
                    .simulated
                    .iter()
                    .zip(&frame.topology.render_map)
                    .map(|(p, &i)| {
                        p.distance(
                            frame
                                .inverse
                                .transform_point3(Vec3::from_slice(&frame.pose[i as usize])),
                        )
                    })
                    .fold(0., f32::max);
                garment = garment.max(fitted);
                let (d, j, v) = sample_jelly(&app, root);
                soft = soft.max(d);
                worst = worst.min(j);
                volume = volume.max((v - 1.).abs());
            }
        }
        let end = sample(&app, root);
        eprintln!(
            "{name} steps={} resets={} hair={peak:.5} garment={garment:.5} soft={soft:.5} min J={worst:.3} volume={volume:.3} gap={min_gap:.5}",
            end.steps - start.steps,
            end.resets - start.resets
        );
        assert_eq!(end.resets, start.resets, "{name}");
        assert_eq!(end.steps - start.steps, 300);
        assert_eq!(solver(&app, root).steps, end.steps);
        assert!((0.0001..0.25).contains(&peak));
        assert!((0.0001..0.0221).contains(&garment));
        assert!(soft < 0.05 && worst > 0.3 && volume < 0.10);
        assert!(min_gap >= -0.002, "hair inside tunic by {} m", -min_gap);
    }

    // A coordinate change invalidates both histories, even while paused.
    let before = sample(&app, root).resets;
    let hair_before = solver(&app, root).resets;
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .set_paused(true);
    app.world_mut()
        .get_mut::<HumanSimulationSettings>(root)
        .unwrap()
        .local_space = false;
    app.update();
    assert_eq!(sample(&app, root).resets, before + 1);
    assert_eq!(solver(&app, root).resets, hair_before + 1);

    let frames = app.world().resource::<Frames>();
    let garment_mesh = frames.inputs[0].mesh.clone();
    let hair = frames.hair[0].mesh.clone();
    app.world_mut()
        .get_mut::<HumanSimulationSettings>(root)
        .unwrap()
        .enabled = false;
    app.update();
    check_skinned_mesh(&app, &garment_mesh);
    check_skinned_mesh(&app, &hair);
    assert_eq!(app.world().get(root), Some(&HumanClothStatus::Waiting));
    assert_eq!(app.world().get(root), Some(&HumanHairStatus::Waiting));
    assert!(app.world().get::<HumanSoftBody>(root).is_some());
    app.world_mut()
        .entity_mut(root)
        .remove::<HumanSimulationSettings>();
    wait_hair(&mut app, root);
    app.world_mut()
        .get_mut::<HumanAnimation>(root)
        .unwrap()
        .set_paused(false);
    app.update();
    assert!(sample(&app, root).steps > 0);
    assert!(solver(&app, root).steps > 0);
}

#[test]
#[ignore = "needs Metal or Vulkan, the hm08, wardrobe, hair and UAL1 packs"]
fn fitted_hairstyles_follow_head_and_keep_shape() {
    let (mut app, _) = render_app();
    for (style, limit) in [
        ("afro", 0.035),
        ("short", 0.012),
        ("ponytail", 0.18),
        ("braid", 0.18),
        ("long", 0.25),
    ] {
        let root = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(recipe(style)))
            .id();
        wait_hair(&mut app, root);
        assert!(app.world().get::<HumanCloth>(root).is_some());
        assert!(app.world().get::<HumanSoftBody>(root).is_some());
        let n = app.world().resource::<Frames>().hair[0]
            .fit
            .guides
            .points
            .len();
        let mut peaks = vec![];
        for name in [
            "Idle_Loop",
            "Walk_Loop",
            "Jog_Fwd_Loop",
            "Sprint_Loop",
            "Jump_Start",
            "Jump_Land",
            "Idle_LookAround_Loop",
        ] {
            switch(&mut app, root, name);
            app.update();
            assert!(measure(&app, root).0 < 2e-6);
            let start = solver(&app, root).steps;
            let mut peak = 0.0f32;
            let mut min_j = 1.0f32;
            let mut volume = 0.0f32;
            for _ in 0..10 {
                for _ in 0..5 {
                    app.update();
                }
                let (d, j, v) = measure(&app, root);
                peak = peak.max(d);
                min_j = min_j.min(j);
                volume = volume.max(v);
            }
            eprintln!(
                "{style} nodes={n} {name} peak={peak:.5} m, min J={min_j:.3}, volume error={volume:.3}, steps={}",
                solver(&app, root).steps - start
            );
            assert!(
                (0.00005..limit).contains(&peak) && min_j > 0.65 && volume < 0.025,
                "{style} {name} peak={peak} min J={min_j} volume error={volume}"
            );
            drawn(&app);
            if style == "short" && name == "Idle_LookAround_Loop" {
                // In this pose the neck pulls part of the scalp away from
                // the Head transform. Rigid motion would expose the skull.
                app.world_mut()
                    .get_mut::<HumanAnimation>(root)
                    .unwrap()
                    .seek(3.22);
                app.update();
                let points = drawn(&app);
                let f = &app.world().resource::<Frames>().hair[0];
                assert!(f.fit.vertices.iter().any(|v| {
                    let i = v[0] as usize;
                    let rigid = f
                        .inverse
                        .transform_point3(f.pose.head.transform_point3(f.fit.logical[i]));
                    v[7] == 0 && rigid.distance(points[i]) > 0.003
                }));
            }
            peaks.push(peak);
        }
        assert!(
            peaks[3] > peaks[0],
            "{style} sprint and idle peaks {peaks:?}"
        );
        app.world_mut().despawn(root);
        app.update();
        assert!(
            app.sub_app(RenderApp)
                .world()
                .resource::<RenderState>()
                .hair
                .solver(root)
                .is_none()
        );
    }
}

fn pose_of_body(app: &App, entity: Entity) -> Vec<Vec3> {
    let state = app.sub_app(RenderApp).world().resource::<RenderState>();
    let solver = &state
        .instances
        .iter()
        .find(|(k, _)| k.0 == entity)
        .unwrap()
        .1
        .solver;
    read(app, gpu::tests::positions(solver))
}

#[test]
#[ignore = "needs a native GPU and the pinned hm08, wardrobe, hair and UAL1 packs"]
fn contacts_are_one_way_and_hair_can_be_disabled_independently() {
    let (mut app, _) = render_app();
    let mut preset = recipe("long");
    let a = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(preset.clone()))
        .id();
    preset.physics.hair.enabled = false;
    let b = app
        .world_mut()
        .spawn(HumanRequest::from_recipe(preset))
        .id();
    wait_generation(&mut app, a, 1);
    wait_generation(&mut app, b, 1);
    wait_hair(&mut app, a);
    assert!(app.world().get::<HumanHair>(b).is_none());
    for id in [a, b] {
        switch(&mut app, id, "Walk_Loop");
    }
    app.update();
    let resets = solver(&app, a).resets;
    let start = solver(&app, a).steps;
    assert_eq!(pose_of_body(&app, a), pose_of_body(&app, b));
    // Exercise all 16 snapshots with Jelly, including the slot above the
    // standalone garment limit. All body nodes must be bit-identical.
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
        53_333_334,
    )));
    app.update();
    assert_eq!(solver(&app, a).steps, start + 16);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
    app.insert_resource(HumanHairWind(Vec3::new(4., 0., 1.)));
    for _ in 0..15 {
        app.update();
    }
    assert!(measure(&app, a).0 > 0.001);
    assert_eq!(pose_of_body(&app, a), pose_of_body(&app, b));
    assert_eq!(sample(&app, a).simulated, sample(&app, b).simulated);
    let hair = app.world().resource::<Frames>().hair[0].mesh.clone();
    let shape = drawn(&app);
    let steps = solver(&app, a).steps;
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .set_paused(true);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(steps, solver(&app, a).steps);
    assert_eq!(shape, drawn(&app));
    app.world_mut()
        .get_mut::<HumanAnimation>(a)
        .unwrap()
        .seek(0.7);
    app.update();
    assert_eq!(solver(&app, a).resets, resets + 1);
    assert!(measure(&app, a).0 < 2e-6);
    app.world_mut()
        .get_mut::<Transform>(a)
        .unwrap()
        .translation
        .x += 1.;
    app.update();
    assert_eq!(solver(&app, a).resets, resets + 2);
    assert!(measure(&app, a).0 < 2e-6);
    app.world_mut().entity_mut(a).remove::<HumanHair>();
    app.update();
    check_skinned_mesh(&app, &hair);
    assert!(app.world().get::<HumanHairStatus>(a).is_none());
    assert!(app.world().get::<HumanClothStatus>(a).is_some());
    app.world_mut().entity_mut(a).insert(HumanHair::default());
    wait_hair(&mut app, a);
    {
        let rw = app.sub_app(RenderApp).world();
        solver(&app, a).inject_fault(rw.resource::<RenderQueue>());
    }
    for _ in 0..8 {
        app.update();
        app.sub_app(RenderApp)
            .world()
            .resource::<RenderDevice>()
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        if matches!(
            app.world().get::<HumanHairStatus>(a),
            Some(HumanHairStatus::Skinned(_))
        ) {
            break;
        }
    }
    assert!(
        matches!(app.world().get::<HumanHairStatus>(a),Some(HumanHairStatus::Skinned(s)) if s.contains("non-finite"))
    );
    assert!(matches!(
        app.world().get::<HumanClothStatus>(a),
        Some(HumanClothStatus::Simulating { .. })
    ));
    check_skinned_mesh(&app, &hair);
    let retry = app.world().get::<HumanRequest>(a).unwrap().clone();
    app.world_mut().entity_mut(a).insert(retry);
    wait_hair(&mut app, a);
    assert_eq!(solver(&app, a).steps, 0);
    app.world_mut()
        .entity_mut(a)
        .insert(HumanRequest::from_recipe(recipe("afro")));
    wait_generation(&mut app, a, 2);
    wait_hair(&mut app, a);
    assert_eq!(
        app.world().resource::<Frames>().hair[0].fit.kind,
        human_core::profile::hm08::Hair::Afro
    );
    drawn(&app);
    let world = app.world_mut();
    let surface = world
        .query::<(Entity, &HairKind)>()
        .iter(world)
        .find(|(_, k)| k.0 == human_core::profile::hm08::Hair::Afro)
        .unwrap()
        .0;
    let lighting = |world: &World| {
        let handle = world
            .get::<MeshMaterial3d<StandardMaterial>>(surface)
            .unwrap();
        let m = world
            .resource::<Assets<StandardMaterial>>()
            .get(&handle.0)
            .unwrap();
        assert_eq!(m.cull_mode, None);
        assert_eq!(m.perceptual_roughness, 0.82);
        assert_eq!(m.alpha_mode, AlphaMode::AlphaToCoverage);
        assert!(!m.double_sided);
        handle.id()
    };
    let material = lighting(world);
    world.entity_mut(a).remove::<HumanHair>();
    app.update();
    assert_eq!(lighting(app.world()), material);
}

// Check the actual tunic triangles. This does not use the GPU depth field.
fn rear_clearance(app: &App, root: Entity) -> (usize, f32) {
    let frames = app.world().resource::<Frames>();
    let h = &frames.hair[0];
    let t = &frames
        .inputs
        .iter()
        .find(|f| f.key.0 == root)
        .unwrap()
        .topology;
    let chest = h.pose.torso.inverse();
    let garment_pose = pose_of_body(app, root);
    let hair = drawn(app);
    let mut bins = vec![Vec::new(); 80];
    let bin = |y: f32| ((y * 100. + 55.) as usize).min(79);
    for &face in &t.faces {
        let points = face.map(|i| chest.transform_point3(garment_pose[i as usize]));
        let [a, b, c] = points;
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        let m = Mat2::from_cols((b - a).truncate(), (c - a).truncate());
        if m.determinant().abs() < 1e-8 {
            continue;
        }
        for row in &mut bins[bin(lo.y)..=bin(hi.y)] {
            row.push((points, lo, hi, m.inverse()));
        }
    }
    let mut contacts = 0;
    let mut gap = f32::INFINITY;
    for (i, p) in hair.iter().enumerate() {
        let p = chest.transform_point3(h.inverse.inverse().transform_point3(*p));
        if p.y > 0.13 * h.fit.scale || h.fit.logical[i].z > h.fit.chest.z {
            continue;
        }
        let mut back = f32::INFINITY;
        for &([a, b, c], lo, hi, inv) in &bins[bin(p.y)] {
            if p.x < lo.x || p.x > hi.x || p.y < lo.y || p.y > hi.y {
                continue;
            }
            let uv = inv * (p - a).truncate();
            if uv.min_element() >= -1e-5 && uv.element_sum() < 1.00001 {
                back = back.min(a.z + uv.x * (b.z - a.z) + uv.y * (c.z - a.z));
            }
        }
        if back.is_finite() {
            if (back - p.z).abs() < 0.015 {
                contacts += 1;
            }
            gap = gap.min(back - p.z);
        }
    }
    (contacts, gap)
}

#[test]
#[ignore = "needs a native GPU and the pinned hm08, wardrobe, hair and UAL1 packs"]
fn projected_hair_follows_the_moving_tunic() {
    let (mut app, _) = render_app();
    for style in ["long", "braid", "ponytail"] {
        let root = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(recipe(style)))
            .id();
        wait_hair(&mut app, root);
        let mut contacts = 0;
        for clip in ["Walk_Loop", "Sprint_Loop", "Jump_Land"] {
            switch(&mut app, root, clip);
            app.update();
            let mut min_gap = f32::INFINITY;
            for _ in 0..8 {
                for _ in 0..5 {
                    app.update();
                }
                let (count, gap) = rear_clearance(&app, root);
                contacts += count;
                min_gap = min_gap.min(gap);
            }
            eprintln!("{style} {clip} minimum rear clearance {min_gap:.5} contacts {contacts}");
            assert!(min_gap >= -0.002, "hair inside tunic by {} m", -min_gap);
        }
        assert!(contacts > 0);
        app.world_mut().despawn(root);
        app.update();
    }
}

#[test]
#[ignore = "needs a native GPU and the pinned hm08, wardrobe, hair and UAL1 packs"]
fn hair_runs_alone_responds_to_wind_and_settles() {
    let (mut app, _) = render_app();
    for tunic in [true, false] {
        let mut preset = recipe("long");
        preset.physics.cloth.enabled = false;
        preset.physics.breasts.enabled = false;
        if !tunic {
            preset.attachments.remove(0);
            preset.body.height = 0.8;
            preset.body.weight = 0.7;
        }
        let root = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(preset))
            .id();
        wait_hair(&mut app, root);
        assert!(app.world().resource::<Frames>().inputs.is_empty());
        let surface = &app.world().resource::<Frames>().hair[0].fit.surface;
        assert_eq!(surface.samples.iter().any(|&(s, _)| s), tunic);
        assert!(surface.samples.iter().any(|&(s, _)| !s));
        app.world_mut()
            .get_mut::<HumanAnimation>(root)
            .unwrap()
            .set_speed(0.);
        let lateral = |app: &App| {
            let [p, r] = solver(app, root).buffers().map(|b| read(app, b));
            (p.iter().zip(&r).map(|(p, r)| p.x - r.x).sum::<f32>() / p.len() as f32).abs()
        };
        for _ in 0..45 {
            app.update();
        }
        let still = lateral(&app);
        app.insert_resource(HumanHairWind(Vec3::X * 4.));
        for _ in 0..35 {
            app.update();
        }
        let deflected = lateral(&app);
        app.insert_resource(HumanHairWind::default());
        for _ in 0..75 {
            app.update();
        }
        let settled = lateral(&app);
        eprintln!(
            "skinned tunic={tunic} mean lateral displacement {still:.5} to {deflected:.5} to {settled:.5}"
        );
        assert!(deflected > still + 0.005 && settled < 0.5 * deflected);
        let mesh = app.world().resource::<Frames>().hair[0].mesh.clone();
        app.world_mut()
            .get_mut::<HumanAnimation>(root)
            .unwrap()
            .set_paused(true);
        app.world_mut()
            .get_mut::<HumanHair>(root)
            .unwrap()
            .stiffness = f32::NAN;
        app.update();
        assert!(
            matches!(app.world().get::<HumanHairStatus>(root),Some(HumanHairStatus::Skinned(s)) if s.contains("multipliers"))
        );
        check_skinned_mesh(&app, &mesh);
        app.world_mut().despawn(root);
        app.update();
    }
}

#[test]
fn profiles_require_the_exact_model_hair_slot_and_revision() {
    for (name, kind) in [
        ("long", human_core::profile::hm08::Hair::Long),
        ("short", human_core::profile::hm08::Hair::Short),
        ("ponytail", human_core::profile::hm08::Hair::Ponytail),
        ("braid", human_core::profile::hm08::Hair::Braid),
        ("afro", human_core::profile::hm08::Hair::Afro),
    ] {
        let mut r = recipe(name);
        assert_eq!(
            human_core::profile::hm08::Simulation::resolve(&r).hair,
            Some(kind)
        );
        let hair = r
            .attachments
            .iter()
            .position(|a| a.slot == human_core::recipe::AttachmentSlot::Hair)
            .unwrap();
        r.attachments[hair].enabled = false;
        assert_eq!(
            human_core::profile::hm08::Simulation::resolve(&r).hair,
            None
        );
        r.attachments[hair].enabled = true;
        r.packages
            .iter_mut()
            .find(|p| kind.asset().starts_with(p.id.as_str()))
            .unwrap()
            .revision
            .push_str("-other");
        assert_eq!(
            human_core::profile::hm08::Simulation::resolve(&r).hair,
            None
        );
        let mut r = recipe(name);
        r.geometry.proxy = Some("human.wardrobe/proxies/male-generic".parse().unwrap());
        assert_eq!(
            human_core::profile::hm08::Simulation::resolve(&r).hair,
            None
        );
    }
}

#[test]
fn removing_hair_preserves_the_body_status_and_epoch() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        HumanPlugin,
        HumanHairPlugin,
        HumanClothPlugin,
        HumanSoftBodyPlugin,
    ));
    let root = app
        .world_mut()
        .spawn((HumanHair::default(), HumanSoftBody::default()))
        .id();
    app.update();
    assert_eq!(app.world().get(root), Some(&HumanHairStatus::Waiting));
    app.world_mut().entity_mut(root).remove::<HumanHair>();
    app.update();
    assert!(app.world().get::<HumanHairStatus>(root).is_none());
    assert!(app.world().get::<ClothEpoch>(root).is_some());
    assert!(app.world().get::<HumanClothStatus>(root).is_some());
    app.world_mut().entity_mut(root).remove::<HumanSoftBody>();
    app.update();
    assert!(app.world().get::<ClothEpoch>(root).is_none());
}

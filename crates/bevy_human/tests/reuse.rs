//! One pinned actor across live generation, an archive, late join and rollback.
use bevy::{asset::AssetPlugin, prelude::*};
use bevy_human::prelude::*;
use human_assets::{
    codec::baked::{decode_baked, encode_prebuilt, prebuilt_dependencies},
    export::{body_material, notices},
    generate::{assemble, capabilities, outfit_assets, pose_data, rig_assets},
    package::{merge_catalogs, packages_for_recipe},
};
use human_core::{
    build::ResolvedHuman,
    export::export_human,
    recipe::{Physics, Skinning},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

fn host(registry: HumanPackageRegistry) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(registry);
    #[cfg(feature = "tinynedo")]
    app.add_plugins(HumanClothPlugin);
    app
}

fn ready(app: &mut App, root: Entity) {
    let start = Instant::now();
    loop {
        app.update();
        let world = app.world();
        assert!(start.elapsed() < Duration::from_secs(60), "restore timeout");
        assert!(
            world.get::<HumanRestoreFailed>(root).is_none(),
            "{:?}",
            world.get::<HumanRestoreFailed>(root)
        );
        if let Some(HumanBuildState::Failed(e)) = world.get(root) {
            panic!("{e}");
        }
        if world.get::<HumanRestoring>(root).is_none()
            && world.get::<HumanGameDriven>(root).is_some()
            && world.get::<HumanActionClips>(root).is_some()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn tick(app: &mut App, actor: Entity) -> Vec<String> {
    app.world_mut()
        .get_mut::<HumanClock>(actor)
        .unwrap()
        .advance(0.25);
    app.update();
    app.world_mut()
        .resource_mut::<Messages<HumanAnimationEvent>>()
        .drain()
        .filter_map(|e| match e.kind {
            HumanAnimationEventKind::Marker { marker, .. } => Some(marker.to_string()),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with hm08 and UAL"]
fn g5_archive_rebuild_and_restore() {
    let root = PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").unwrap());
    let limits = PackageLimits::default();
    let mut r = HumanRecipe::from_json(include_str!("../../../assets/humans/ual-walk.human.json"))
        .unwrap()
        .into_recipe();
    r.surface.material = Some("human.core/materials/skin-default".parse().unwrap());
    if cfg!(feature = "ips") {
        let hair = serde_json::json!({"style": "woven_braid", "seed": 91, "motion": true});
        r.hair = Some(serde_json::from_value(hair).unwrap());
        let beard = serde_json::json!({"style": "full_beard", "gray": 0.3});
        r.beard = Some(serde_json::from_value(beard).unwrap());
    }
    let recipe = r.validate().unwrap();
    let packages = packages_for_recipe(&root, &recipe, &limits).unwrap();
    let model = packages[0].load_model(&recipe.recipe().model).unwrap();
    let body =
        human_assets::body_assets(&model, &packages[0].load_targets(&model.base.id).unwrap())
            .unwrap();
    let mut resolved = ResolvedHuman::with_body(
        recipe.clone(),
        Arc::new(merge_catalogs(&packages).unwrap()),
        Arc::new(model.base),
        body,
        &capabilities(),
    )
    .unwrap();
    resolved.rig = rig_assets(&packages, &recipe, &resolved.model)
        .unwrap()
        .map(Arc::new);
    resolved.outfit = Some(Arc::new(
        outfit_assets(&packages, &recipe, &resolved.model).unwrap(),
    ));
    resolved.clip = pose_data(&packages, &recipe, &resolved.model)
        .unwrap()
        .2
        .map(Arc::new);
    let built = assemble(&resolved, None).unwrap();
    let hair = built.hair.clone();
    // The hair and the beard, each with its guides.
    assert_eq!(hair.len(), if cfg!(feature = "ips") { 2 } else { 0 });
    let mut live = Arc::unwrap_or_clone(built.core.generated);
    let mut compact = resolved.rig.as_deref().unwrap().clone();
    compact.id = "fixture.core/rigs/compact".parse().unwrap();
    let fitted =
        human_core::rig::fit_ual1_rig(&compact, &live.logical_positions, resolved.model.digest)
            .unwrap();
    assert_eq!(fitted.bones.len(), 8);
    assert_eq!(fitted.role_index(JointRole::RightHand), Some(5));
    assert_eq!(fitted.role_index(JointRole::LeftShoulder), None);
    assert_eq!(fitted.roles().eyes, None);
    let export = export_human(
        &resolved,
        &live,
        body_material(&resolved),
        notices(&packages).unwrap(),
    )
    .unwrap();
    let bake = encode_prebuilt(&resolved, &live, &hair, &export).unwrap();
    let deps = prebuilt_dependencies(&bake, &limits).unwrap();
    assert!(deps.brow_atlas.is_some() && deps.clip.is_some());
    assert_eq!(decode_baked(&bake, &limits).unwrap(), export);
    // A file needs the guides of its hair, and no others.
    for kind in hair.keys() {
        let mut other = hair.clone();
        Arc::make_mut(other.get_mut(kind).unwrap()).key.0[0] ^= 1;
        assert!(encode_prebuilt(&resolved, &live, &other, &export).is_err());
        other.remove(kind);
        assert!(encode_prebuilt(&resolved, &live, &other, &export).is_err());
    }
    // Keep every identity unchanged but feed the baker an incompatible UV layout.
    let brow = human_core::face::FaceKind::Eyebrows.asset();
    let part = live
        .attachments
        .iter_mut()
        .find(|p| p.asset == brow)
        .unwrap();
    part.geometry.uvs[0].x += 0.01;
    assert!(encode_prebuilt(&resolved, &live, &hair, &export).is_err());

    let mut files = BTreeMap::new();
    for package in &packages {
        let prefix = format!("{}/{}", package.manifest.id, package.manifest.revision);
        files.insert(
            format!("{prefix}/manifest.human.pack.json"),
            serde_json::to_vec(&package.manifest).unwrap(),
        );
        for entry in &package.manifest.payloads {
            files.insert(
                format!("{prefix}/{}", entry.path),
                package.read_payload(&entry.path).unwrap(),
            );
        }
    }
    files.insert("guard.baked".into(), bake);
    let archive = PackageSource::from_reader(move |path, _| {
        files
            .get(path)
            .cloned()
            .ok_or_else(|| human_assets::AssetError::data(path, "missing file"))
    });
    assert!(archive.read("../guard.baked", limits.file_bytes).is_err());
    assert!(archive.read("guard.baked", 1).is_err());
    let mut changed = recipe.recipe().clone();
    changed.face.eyebrows.seed = Some(345);
    let changed = changed.validate().unwrap();
    let mut painted = recipe.recipe().clone();
    painted.surface.material = None;
    painted.skin.seed = Some(82);
    let painted = painted.validate().unwrap();
    assert_eq!(
        painted.geometry_digest().unwrap(),
        recipe.geometry_digest().unwrap()
    );
    let registry = HumanPackageRegistry::for_recipe(&archive, &recipe, &limits)
        .unwrap()
        .with_prebuilt(&recipe, archive.clone(), "guard.baked", &limits)
        .unwrap()
        .with_prebuilt(&painted, archive.clone(), "guard.baked", &limits)
        .unwrap()
        .with_prebuilt(&changed, archive, "guard.baked", &limits)
        .unwrap();
    assert_eq!(
        registry.notices(&recipe).unwrap(),
        notices(&packages).unwrap()
    );
    let mut app = host(registry.clone());
    let actor = app
        .world_mut()
        .spawn((
            HumanGameId("guard".into()),
            HumanRequest::from_recipe(recipe.into_recipe()),
            HumanCharacter::npc(),
            HumanClock::manual(),
            HumanMotion {
                velocity: Vec3::Z * 1.4,
                ..default()
            },
            HumanMotionSet::ual(),
            HumanActionSet::new().with(
                HumanAction::ual("attack", "Sword_Attack")
                    .with_marker("start", 0.1)
                    .with_marker("hit", 0.4),
            ),
        ))
        .id();
    app.world_mut().spawn((
        HumanGameId("sword".into()),
        HumanSocket::right_hand(actor, Transform::from_xyz(0.01, 0., 0.)),
    ));
    ready(&mut app, actor);
    assert_eq!(
        app.world().get::<HumanBuildSource>(actor),
        Some(&HumanBuildSource::Prebuilt),
        "{:?}",
        app.world().get::<HumanDiagnostics>(actor)
    );
    // The file gives the same guides and the same surface as the live build.
    let human = app.world().get::<HumanInspection>(actor).unwrap();
    assert_eq!(human.hair, hair);
    if !hair.is_empty() {
        let [read, made] = [&human.generated, &Arc::new(live)].map(|generated| {
            let part = generated.attachments.last().unwrap();
            let g = &part.geometry;
            let places = (g.positions.clone(), g.normals.clone(), g.uvs.clone());
            (places, g.indices.clone(), part.skin_weights.clone())
        });
        assert_eq!(read, made);
    }
    #[cfg(feature = "tinynedo")]
    {
        app.world_mut()
            .entity_mut(actor)
            .insert((HumanCloth, HumanSimulationReset));
        app.update();
        let support = app.world().get::<HumanSimulationSupport>(actor).unwrap();
        assert!(support.cloth.is_err() && support.jelly.is_err());
        assert!(app.world().get::<HumanSimulationReset>(actor).is_none());
        assert!(matches!(
            app.world().get::<HumanClothStatus>(actor),
            Some(HumanClothStatus::Skinned(_))
        ));
    }
    let instance = app
        .world_mut()
        .get_mut::<HumanActions>(actor)
        .unwrap()
        .play("attack");
    assert_eq!(tick(&mut app, actor), ["start"]);
    let phase = app
        .world()
        .get::<HumanMotionPlayback>(actor)
        .unwrap()
        .phase();
    assert!(phase > 0.);
    // A helmet hides the hair. The first-person mask of this world is no game state.
    app.world_mut()
        .entity_mut(actor)
        .insert(HumanHiddenParts::new([HumanPart::Hair, HumanPart::Body]));
    let state = HumanSnapshot::capture(app.world_mut(), actor).unwrap();
    let json = serde_json::to_string(&state).unwrap();
    assert!(!json.contains("physics") && !json.contains("skinning"));
    let saved: HumanSnapshot = serde_json::from_str(&json).unwrap();
    let mut client = host(registry);
    client.world_mut().spawn_empty();
    let item = client.world_mut().spawn(HumanGameId("sword".into())).id();
    let root = saved.restore(client.world_mut()).unwrap();
    for _ in 0..2 {
        ready(&mut client, root);
        assert_eq!(
            client.world().get::<HumanHiddenParts>(root),
            Some(&HumanHiddenParts::new([HumanPart::Hair]))
        );
        let human = client.world().get::<HumanInspection>(root).unwrap();
        assert_eq!(human.hair, hair);
        assert_eq!(
            client.world().get::<HumanClock>(root).unwrap().tick(),
            saved.tick()
        );
        assert_eq!(
            client
                .world()
                .get::<HumanMotionPlayback>(root)
                .unwrap()
                .phase(),
            phase
        );
        assert!(
            client
                .world()
                .get::<HumanActions>(root)
                .unwrap()
                .is_playing(instance)
        );
        assert_eq!(
            client.world().get::<HumanSocket>(item).unwrap().joint(),
            client
                .world()
                .get::<HumanJointRoles>(root)
                .unwrap()
                .get(JointRole::RightHand)
        );
        let world = client.world_mut();
        assert_eq!(world.query::<&HumanSocket>().iter(world).count(), 1);
        assert_eq!(tick(&mut client, root), ["hit"]);
        assert_eq!(
            saved
                .restore_with(client.world_mut(), Skinning::CpuFull, Physics::default())
                .unwrap(),
            root
        );
    }
    ready(&mut client, root);
    let mut stale = saved;
    stale.sources[0].digest.0[0] ^= 1;
    assert!(stale.restore(client.world_mut()).is_err());
    for changed in [painted, changed] {
        let other = app
            .world_mut()
            .spawn(HumanRequest::from_recipe(changed.into_recipe()))
            .id();
        let start = Instant::now();
        while app.world().get::<HumanBuildSource>(other).is_none() {
            app.update();
            if let Some(HumanBuildState::Failed(e)) = app.world().get(other) {
                panic!("{e}");
            }
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            app.world().get::<HumanBuildSource>(other),
            Some(&HumanBuildSource::Rebuilt)
        );
    }
}

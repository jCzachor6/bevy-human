//! Two revisions of one package with the same clip id keep their own animation, in any load
//! order. The second revision is a fixture in a temporary folder: a copy of the real `ual.core`
//! with another revision name and another stored `Walk_Loop`. Its clip comes from the same
//! source file, so only the stored bytes tell the revisions apart.
//!
//! The checks use the real hm08 and UAL packages and run with and without the `render`
//! feature.
use bevy::{asset::AssetPlugin, math::Quat, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanDiagnostics, HumanInspection, HumanPackageRegistry,
    HumanPlugin, HumanRecipe, HumanRequest,
};
use human_assets::{
    PackageLimits, PackageManifest, ValidatedPackage,
    codec::animation::{decode_clip, encode_clip},
    data::TrackProperty,
};
use human_core::{AssetId, ContentDigest, ErrorCode, animation::AdaptedClip, recipe::PackagePin};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

const WALK_RECIPE: &str = include_str!("../../../assets/humans/ual-walk.human.json");
const WALK: &str = "ual.core/animations/in_place/Walk_Loop";
const IDLE: &str = "ual.core/animations/in_place/Idle_Loop";
/// The revision of the real package.
const REAL: &str = "desktop-ual1-v3";
/// The fixture revision with another `Walk_Loop`.
const CHANGED: &str = "desktop-ual1-v3-clips-changed";
/// The fixture revision without `Walk_Loop`.
const WITHOUT: &str = "desktop-ual1-v3-clips-without";
/// The fixture revision that only the test of the warm cache uses, because it breaks a file.
const WARM: &str = "desktop-ual1-v3-clips-warm";
const JOINT: &str = "upperarm_l";

fn package_root() -> PathBuf {
    PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"))
}

fn manifest_of(root: &Path, revision: &str) -> PathBuf {
    root.join("ual.core")
        .join(revision)
        .join("manifest.human.pack.json")
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Write `bytes` as the payload `path` and update the manifest entry of the payload.
fn replace_payload(folder: &Path, manifest: &mut PackageManifest, path: &str, bytes: &[u8]) {
    std::fs::write(folder.join(path), bytes).unwrap();
    let entry = manifest
        .payloads
        .iter_mut()
        .find(|entry| entry.path == path)
        .unwrap();
    entry.bytes = bytes.len() as u64;
    entry.digest = ContentDigest::of(bytes);
}

/// Seal the manifest with its new revision and content digest, and check that the package opens.
fn write_manifest(folder: &Path, mut manifest: PackageManifest, revision: &str) -> PathBuf {
    manifest.revision = revision.into();
    manifest.content_digest = manifest.calculate_digest().unwrap();
    let path = folder.join("manifest.human.pack.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    let package = ValidatedPackage::open(&path, &PackageLimits::default()).unwrap();
    assert_eq!(package.manifest.revision, revision);
    path
}

fn read_manifest(folder: &Path) -> PackageManifest {
    let bytes = std::fs::read(folder.join("manifest.human.pack.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Turn the upper left arm of every sample of the clip by 90 degrees. The source file stays.
fn turned_clip(real: &ValidatedPackage, id: &AssetId) -> Vec<u8> {
    let rig = real.load_ual_rig("in_place").unwrap();
    let path = &real.manifest.assets[id].payloads[0];
    let mut clip = decode_clip(
        &real.read_payload(path).unwrap(),
        Some(&rig),
        &PackageLimits::default(),
    )
    .unwrap();
    let node = rig
        .joint_nodes
        .iter()
        .copied()
        .find(|node| rig.nodes[*node as usize].name == JOINT)
        .unwrap();
    let turn = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let mut changed = 0;
    for track in &mut clip.tracks {
        if track.node != node || track.property != TrackProperty::Rotation {
            continue;
        }
        for value in track.values.as_chunks_mut::<4>().0 {
            let turned = (turn * Quat::from_array(*value)).normalize();
            *value = turned.to_array();
            changed += 1;
        }
    }
    assert!(changed > 0, "the clip has no rotation of {JOINT}");
    encode_clip(&clip).unwrap()
}

/// The changed revision: the real folder with a new revision and a turned `Walk_Loop`. Its
/// source digest is that of the real clip. The other revision has no `Walk_Loop`.
fn build_fixtures() -> PathBuf {
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("clips-fixture");
    let _ = std::fs::remove_dir_all(&tmp);
    let real_folder = manifest_of(&package_root(), REAL)
        .parent()
        .unwrap()
        .to_path_buf();
    let real = ValidatedPackage::open(
        &real_folder.join("manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap();
    let walk: AssetId = WALK.parse().unwrap();

    let folder = tmp.join("ual.core").join(CHANGED);
    copy_folder(&real_folder, &folder);
    let mut manifest = read_manifest(&folder);
    let path = manifest.assets[&walk].payloads[0].clone();
    replace_payload(&folder, &mut manifest, &path, &turned_clip(&real, &walk));
    write_manifest(&folder, manifest, CHANGED);

    let folder = tmp.join("ual.core").join(WITHOUT);
    copy_folder(&real_folder, &folder);
    let mut manifest = read_manifest(&folder);
    let path = manifest.assets.remove(&walk).unwrap().payloads.remove(0);
    manifest.payloads.retain(|entry| entry.path != path);
    std::fs::remove_file(folder.join(&path)).unwrap();
    let mut catalog: Value =
        serde_json::from_slice(&std::fs::read(folder.join("catalog.json")).unwrap()).unwrap();
    assert!(
        catalog["animations"]
            .as_object_mut()
            .unwrap()
            .remove(WALK)
            .is_some()
    );
    replace_payload(
        &folder,
        &mut manifest,
        "catalog.json",
        &serde_json::to_vec(&catalog).unwrap(),
    );
    write_manifest(&folder, manifest, WITHOUT);

    let folder = tmp.join("ual.core").join(WARM);
    copy_folder(&real_folder, &folder);
    write_manifest(&folder, read_manifest(&folder), WARM);
    tmp
}

fn fixtures() -> &'static Path {
    static FIXTURES: OnceLock<PathBuf> = OnceLock::new();
    FIXTURES.get_or_init(build_fixtures)
}

fn registry() -> HumanPackageRegistry {
    let root = package_root();
    let tmp = fixtures();
    HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        manifest_of(&root, REAL),
        manifest_of(tmp, CHANGED),
        manifest_of(tmp, WITHOUT),
        manifest_of(tmp, WARM),
    ])
    .unwrap()
}

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(registry())
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
    app
}

/// The walking recipe with `ual.core` pinned to `revision`, with or without its clip. The
/// motions of this project lock the real revision, so the recipe has no pin for them.
fn walker(revision: &str, with_clip: bool) -> HumanRequest {
    let mut recipe: Value = serde_json::from_str(WALK_RECIPE).unwrap();
    recipe["packages"] = json!([
        {"id": "human.core", "revision": "hm08-v1"},
        {"id": "ual.core", "revision": revision}
    ]);
    if !with_clip {
        recipe["pose"].as_object_mut().unwrap().remove("animation");
    }
    let recipe = HumanRecipe::from_json(&recipe.to_string()).unwrap();
    HumanRequest::from_recipe(recipe.into_recipe())
}

fn pump(app: &mut App, root: Entity) {
    let started = Instant::now();
    loop {
        app.update();
        let settled = app
            .world()
            .get::<HumanDiagnostics>(root)
            .is_some_and(|diagnostics| diagnostics.in_flight == 0)
            && matches!(
                app.world().get::<HumanBuildState>(root),
                Some(HumanBuildState::Ready | HumanBuildState::Failed(_))
            );
        if settled {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "build timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        app.update();
    }
}

fn spawn(app: &mut App, request: HumanRequest) -> Entity {
    let root = app.world_mut().spawn(request).id();
    pump(app, root);
    assert!(matches!(
        app.world().get::<HumanBuildState>(root),
        Some(HumanBuildState::Ready)
    ));
    root
}

fn clip_of(app: &App, root: Entity) -> Arc<AdaptedClip> {
    Arc::clone(&app.world().get::<HumanAnimation>(root).unwrap().clip)
}

fn inspection(app: &App, root: Entity) -> HumanInspection {
    app.world().get::<HumanInspection>(root).unwrap().clone()
}

/// The adaptation of the clip of one package revision, by the plain path of the assets crate.
fn reference(revision_manifest: &Path, human: &HumanInspection, id: &str) -> AdaptedClip {
    let package = ValidatedPackage::open(revision_manifest, &PackageLimits::default()).unwrap();
    let id: AssetId = id.parse().unwrap();
    let variant = package
        .load_ual_rig(package.clip_variant(&id).unwrap())
        .unwrap();
    let imported = package.load_clip_with_rig(&id, &variant).unwrap();
    let profile = human_assets::generate::rig_profile(&package).unwrap();
    let source = human_assets::generate::source_clip(&variant, imported).unwrap();
    human_core::animation::adapt_clip(&profile, &source, human.generated.rig.as_ref().unwrap())
        .unwrap()
}

fn same_samples(a: &AdaptedClip, b: &AdaptedClip) -> bool {
    a.times == b.times && a.samples == b.samples && a.rest_root == b.rest_root
}

/// The rotations of the turned joint in the two clips differ in some sample.
fn turned_joint_differs(human: &HumanInspection, a: &AdaptedClip, b: &AdaptedClip) -> bool {
    let rig = human.generated.rig.as_ref().unwrap();
    let joint = rig
        .bones
        .iter()
        .position(|bone| bone.name == JOINT)
        .unwrap();
    a.times == b.times
        && a.samples
            .iter()
            .zip(&b.samples)
            .any(|(x, y)| x[joint].rotation.dot(y[joint].rotation).abs() < 0.99)
}

fn pins(human: &HumanInspection) -> Vec<(String, String)> {
    human
        .packages
        .iter()
        .map(|pin| (pin.id.to_string(), pin.revision.clone()))
        .collect()
}

/// Build one human on each revision in the given order and check what each one plays and what
/// the registry gives for it, with a warm cache and in both orders of the calls.
fn check_order(first: &str, second: &str) {
    let mut app = test_app();
    let root = package_root();
    let tmp = fixtures();
    let manifest_for = |revision: &str| match revision {
        REAL => manifest_of(&root, REAL),
        other => manifest_of(tmp, other),
    };
    let one = spawn(&mut app, walker(first, true));
    let two = spawn(&mut app, walker(second, true));
    let (one_human, two_human) = (inspection(&app, one), inspection(&app, two));
    assert_eq!(
        pins(&one_human)[1],
        ("ual.core".to_string(), first.to_string())
    );
    assert_eq!(
        pins(&two_human)[1],
        ("ual.core".to_string(), second.to_string())
    );
    let (one_clip, two_clip) = (clip_of(&app, one), clip_of(&app, two));
    let (one_ref, two_ref) = (
        reference(&manifest_for(first), &one_human, WALK),
        reference(&manifest_for(second), &two_human, WALK),
    );
    assert!(
        same_samples(&one_clip, &one_ref),
        "{first} plays its own clip"
    );
    assert!(
        same_samples(&two_clip, &two_ref),
        "{second} plays its own clip"
    );
    assert!(turned_joint_differs(&one_human, &one_clip, &two_clip));
    assert!(!Arc::ptr_eq(&one_clip, &two_clip));

    // The registry has both results warm. A request for either human gives its own.
    let registry = app.world().resource::<HumanPackageRegistry>().clone();
    let walk: AssetId = WALK.parse().unwrap();
    for _ in 0..2 {
        let from_one = registry.adapted_clip(&one_human, &walk).unwrap();
        let from_two = registry.adapted_clip(&two_human, &walk).unwrap();
        assert!(Arc::ptr_eq(&from_one, &one_clip));
        assert!(Arc::ptr_eq(&from_two, &two_clip));
    }
    // A clip that both revisions store alike is one result.
    let idle: AssetId = IDLE.parse().unwrap();
    let idle_one = registry.adapted_clip(&one_human, &idle).unwrap();
    let idle_two = registry.adapted_clip(&two_human, &idle).unwrap();
    assert!(Arc::ptr_eq(&idle_one, &idle_two));
}

/// Two humans without a recipe clip ask the registry for `Walk_Loop`, first with a cold cache.
/// Each result is the adaptation of the clip of its own revision.
fn check_cold_requests(first: &str, second: &str) {
    let mut app = test_app();
    let root = package_root();
    let tmp = fixtures();
    let manifest_for = |revision: &str| match revision {
        REAL => manifest_of(&root, REAL),
        other => manifest_of(tmp, other),
    };
    let one = spawn(&mut app, walker(first, false));
    let two = spawn(&mut app, walker(second, false));
    assert!(app.world().get::<HumanAnimation>(one).is_none());
    let (one_human, two_human) = (inspection(&app, one), inspection(&app, two));
    let registry = app.world().resource::<HumanPackageRegistry>().clone();
    let walk: AssetId = WALK.parse().unwrap();
    let from_one = registry.adapted_clip(&one_human, &walk).unwrap();
    let from_two = registry.adapted_clip(&two_human, &walk).unwrap();
    let one_ref = reference(&manifest_for(first), &one_human, WALK);
    let two_ref = reference(&manifest_for(second), &two_human, WALK);
    assert!(
        same_samples(&from_one, &one_ref),
        "{first} gives its own clip"
    );
    assert!(
        same_samples(&from_two, &two_ref),
        "{second} gives its own clip"
    );
    assert!(turned_joint_differs(&one_human, &from_one, &from_two));
    assert!(Arc::ptr_eq(
        &from_one,
        &registry.adapted_clip(&one_human, &walk).unwrap()
    ));
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_cold_request_reads_the_clip_of_the_pinned_revision_real_first() {
    check_cold_requests(REAL, CHANGED);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_cold_request_reads_the_clip_of_the_pinned_revision_changed_first() {
    check_cold_requests(CHANGED, REAL);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_fixture_revision_keeps_the_source_digest_of_its_clip() {
    let tmp = fixtures();
    let open = |path: PathBuf| ValidatedPackage::open(&path, &PackageLimits::default()).unwrap();
    let real = open(manifest_of(&package_root(), REAL));
    let changed = open(manifest_of(tmp, CHANGED));
    let walk: AssetId = WALK.parse().unwrap();
    let (before, after) = (
        real.clip_identity(&walk).unwrap(),
        changed.clip_identity(&walk).unwrap(),
    );
    assert_eq!(before.source, after.source);
    assert_ne!(before.payload, after.payload);
    let idle: AssetId = IDLE.parse().unwrap();
    assert_eq!(
        real.clip_identity(&idle).unwrap(),
        changed.clip_identity(&idle).unwrap()
    );
    assert_eq!(
        real.profile_digest().unwrap(),
        changed.profile_digest().unwrap()
    );
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn two_revisions_keep_their_own_clip_when_the_real_one_loads_first() {
    check_order(REAL, CHANGED);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn two_revisions_keep_their_own_clip_when_the_changed_one_loads_first() {
    check_order(CHANGED, REAL);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_clip_that_the_pinned_revision_lacks_is_an_error_even_if_another_revision_has_it() {
    let mut app = test_app();
    let real = spawn(&mut app, walker(REAL, false));
    let without = spawn(&mut app, walker(WITHOUT, false));
    let (real_human, without_human) = (inspection(&app, real), inspection(&app, without));
    let registry = app.world().resource::<HumanPackageRegistry>().clone();
    let walk: AssetId = WALK.parse().unwrap();

    // The registry holds two revisions with `Walk_Loop`, but the human pins another one.
    assert!(registry.adapted_clip(&real_human, &walk).is_ok());
    let error = registry.adapted_clip(&without_human, &walk).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanMissingAsset);
    assert_eq!(error.asset.as_deref(), Some(WALK));
    // The error does not come from the cache: the clip is warm for the real revision.
    assert!(registry.adapted_clip(&real_human, &walk).is_ok());
    assert!(
        registry
            .adapted_clip(&without_human, &IDLE.parse().unwrap())
            .is_ok()
    );

    // A pinned revision that the registry does not hold is a package revision error.
    let mut unknown = real_human.clone();
    unknown.packages = unknown
        .packages
        .iter()
        .map(|pin| PackagePin {
            id: pin.id.clone(),
            revision: if pin.id.as_str() == "ual.core" {
                "no-such-revision".into()
            } else {
                pin.revision.clone()
            },
        })
        .collect();
    let error = registry.adapted_clip(&unknown, &walk).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanPackageRevision);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_warm_request_reads_nothing_from_the_package() {
    let mut app = test_app();
    let root = spawn(&mut app, walker(WARM, true));
    let human = inspection(&app, root);
    let played = clip_of(&app, root);
    let registry = app.world().resource::<HumanPackageRegistry>().clone();
    let walk: AssetId = WALK.parse().unwrap();

    // Break the source rig of the revision on disk. A read of it fails its checksum.
    let rig = manifest_of(fixtures(), WARM)
        .parent()
        .unwrap()
        .join("rigs/in_place.hbin");
    std::fs::write(&rig, b"not a rig").unwrap();
    let idle: AssetId = IDLE.parse().unwrap();
    let cold = registry.adapted_clip(&human, &idle).unwrap_err();
    assert_eq!(cold.code, ErrorCode::HumanIncompatibleAsset);

    // The clip of the build is cached, so the request does not touch the broken file.
    let warm = registry.adapted_clip(&human, &walk).unwrap();
    assert!(Arc::ptr_eq(&warm, &played));
}

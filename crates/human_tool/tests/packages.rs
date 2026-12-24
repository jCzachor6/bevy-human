//! Run with the ignored local packages selected by HUMAN_TEST_PACKAGE_ROOT.
use human_assets::{AssetError, PackageLimits};
use human_core::{
    ValidatedRecipe,
    animation::{ClipVariant, SourceClip},
    recipe::Skinning,
};
use human_tool::{
    ToolError, ToolResult,
    adapters::{LocalClips, LocalPackages, LocalRecipeReader},
    application,
    ports::{ClipSource, HumanResolver, MaterialSource, PreparedHuman},
    requests::{BuildRequest, ClipSelection, ExportRequest, ImportRequest},
};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

fn request(name: &str) -> BuildRequest {
    BuildRequest {
        recipe: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../assets/humans/{name}.human.json")),
        package_root: PathBuf::from(
            std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
        ),
    }
}

struct ObservedClips<'a> {
    inner: LocalClips,
    reads: &'a Cell<usize>,
    variants: &'a Cell<usize>,
    fail_at: Option<usize>,
}

impl ClipSource for ObservedClips<'_> {
    fn clips(
        &self,
        variant: ClipVariant,
    ) -> ToolResult<Box<dyn Iterator<Item = ToolResult<SourceClip>> + '_>> {
        self.variants.set(self.variants.get() + 1);
        Ok(Box::new(self.inner.clips(variant)?.map(|clip| {
            self.reads.set(self.reads.get() + 1);
            if self.fail_at == Some(self.reads.get()) {
                Err(AssetError::data("test clip", "injected read failure").into())
            } else {
                clip
            }
        })))
    }
}

impl MaterialSource for ObservedClips<'_> {
    fn material(
        &self,
        human: &human_core::build::ResolvedHuman,
        mesh: &mut human_core::export::ExportMesh,
        surface: Option<&human_core::recipe::Surface>,
    ) -> ToolResult<human_assets::export::ResolvedMaterial> {
        self.inner.material(human, mesh, surface)
    }
    fn notices(&self) -> ToolResult<Vec<human_core::export::ExportNotice>> {
        self.inner.notices()
    }
}

struct ObservedResolver<'a> {
    inner: LocalPackages,
    calls: &'a Cell<usize>,
    reads: &'a Cell<usize>,
    variants: &'a Cell<usize>,
    fail_at: Option<usize>,
}

impl<'a> HumanResolver for ObservedResolver<'a> {
    type Clips = ObservedClips<'a>;

    fn resolve(
        &self,
        recipe: ValidatedRecipe,
        root: &Path,
    ) -> ToolResult<PreparedHuman<Self::Clips>> {
        self.calls.set(self.calls.get() + 1);
        let prepared = self.inner.resolve(recipe, root)?;
        Ok(PreparedHuman {
            human: prepared.human,
            clips: ObservedClips {
                inner: prepared.clips,
                reads: self.reads,
                variants: self.variants,
                fail_at: self.fail_at,
            },
        })
    }
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn all_240_cases_stream_from_one_prepared_session() {
    let (calls, reads, variants) = (Cell::new(0), Cell::new(0), Cell::new(0));
    let resolver = ObservedResolver {
        inner: LocalPackages::default(),
        calls: &calls,
        reads: &reads,
        variants: &variants,
        fail_at: None,
    };
    let report =
        application::animation_suite(&request("rigged"), &LocalRecipeReader, &resolver).unwrap();
    assert_eq!((calls.get(), reads.get(), variants.get()), (1, 240, 2));
    assert_eq!(report.cases(), 240);
    assert_eq!(report.variants[0].variant, ClipVariant::InPlace);
    assert_eq!(report.variants[1].variant, ClipVariant::RootMotion);
    assert!(
        report
            .variants
            .iter()
            .all(|variant| variant.cases == 120 && variant.min_duration > 0.0)
    );
    let pose = report.pose_units.unwrap();
    assert_eq!((pose.body, pose.face), (57, 43));
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn a_clip_read_failure_stops_the_suite_and_preserves_the_asset_error() {
    let (calls, reads, variants) = (Cell::new(0), Cell::new(0), Cell::new(0));
    let resolver = ObservedResolver {
        inner: LocalPackages::default(),
        calls: &calls,
        reads: &reads,
        variants: &variants,
        fail_at: Some(3),
    };
    let error = application::animation_suite(&request("rigged"), &LocalRecipeReader, &resolver)
        .unwrap_err();
    let ToolError::Asset(error) = error else {
        panic!("expected the original asset error")
    };
    assert_eq!(
        (error.code, error.context.as_str(), error.message.as_str()),
        ("HUMAN_ASSET_DATA", "test clip", "injected read failure")
    );
    assert_eq!((calls.get(), reads.get(), variants.get()), (1, 3, 1));
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn reports_cover_fitted_parts_cpu_gpu_and_root_motion_without_rendering() {
    let packages = LocalPackages::default();
    let dressed =
        application::generate(&request("dressed-walk"), &LocalRecipeReader, &packages).unwrap();
    // The parts of the face, the clothes and the generated hair.
    assert_eq!(dressed.attachments.len(), 11);
    let hair = dressed.attachments.last().unwrap();
    assert_eq!(hair.asset.as_str(), "human.hair/parts/scalp");
    assert!(hair.triangles > 9_000);
    let brows = dressed
        .attachments
        .iter()
        .find(|part| part.asset.as_str() == "human.face/parts/eyebrows")
        .expect("generated brows");
    assert_eq!(brows.material.as_str(), "human.face/materials/eyebrows");
    assert!(brows.triangles > 0);
    assert!(
        dressed
            .attachments
            .iter()
            .all(|part| part.skin_vertices == part.vertices)
    );
    let rig = dressed.rig.unwrap();
    assert_eq!(rig.canonical_joints, 65);
    assert_eq!(rig.skinning, Some(Skinning::CpuFull));
    assert!(rig.bind_pose_max_error < 1e-5);
    assert!(dressed.animation.unwrap().sample_finite);
    let gpu =
        application::generate(&request("rigged-gpu4"), &LocalRecipeReader, &packages).unwrap();
    assert_eq!(gpu.rig.unwrap().skinning, Some(Skinning::Gpu4));
    let root = application::generate(
        &request("ual-walk-root-motion"),
        &LocalRecipeReader,
        &packages,
    )
    .unwrap();
    assert_eq!(root.animation.unwrap().variant, ClipVariant::RootMotion);
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn configured_limits_reach_the_shared_package_resolver() {
    let packages = LocalPackages::new(PackageLimits {
        vertices: 1,
        ..PackageLimits::default()
    });
    let error =
        application::generate(&request("default"), &LocalRecipeReader, &packages).unwrap_err();
    let ToolError::Asset(error) = error else {
        panic!("expected a package resource-limit error")
    };
    assert_eq!(error.code, "HUMAN_RESOURCE_LIMIT");
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn bake_and_glb_use_one_build_and_the_selected_clips() {
    let packages = LocalPackages::default();
    let build = request("dressed-walk");
    let baked = application::bake(&build, &LocalRecipeReader, &packages).unwrap();
    let rig = baked.report.rig.as_ref().unwrap();
    assert_eq!(rig.joints, 129);
    assert!(rig.max_influences > 4);
    assert_eq!(baked.report.packages.len(), 4);

    let mut export = ExportRequest {
        build,
        static_mesh: false,
        clips: ClipSelection::Recipe,
        root_motion: None,
    };
    let recipe_clip = application::export_glb(&export, &LocalRecipeReader, &packages).unwrap();
    assert_eq!(recipe_clip.report.build_key, baked.report.build_key);
    assert_eq!(recipe_clip.report.summary.animations, ["Walk_Loop"]);
    assert_eq!(recipe_clip.report.summary.joints, 129);
    assert!(recipe_clip.report.summary.gpu4_max_discarded_weight > 0.0);

    // Listed clips replace the recipe clip. Each variant keeps its default root policy.
    export.clips = ClipSelection::Listed(vec![
        "ual.core/animations/in_place/Idle_Loop".parse().unwrap(),
        "ual.core/animations/root_motion/Walk_Loop".parse().unwrap(),
    ]);
    let listed = application::export_glb(&export, &LocalRecipeReader, &packages).unwrap();
    assert_eq!(
        listed.report.summary.animations,
        ["Idle_Loop", "Walk_Loop_RM"]
    );
    assert_eq!(
        listed.report.root_motion,
        [
            human_core::recipe::RootMotion::InPlace,
            human_core::recipe::RootMotion::Preserve
        ]
    );
    export.clips = ClipSelection::Listed(vec![
        "ual.core/animations/in_place/No_Such_Clip".parse().unwrap(),
    ]);
    assert!(matches!(
        application::export_glb(&export, &LocalRecipeReader, &packages),
        Err(ToolError::MissingClip(_))
    ));

    export.clips = ClipSelection::Recipe;
    export.static_mesh = true;
    let fixed = application::export_glb(&export, &LocalRecipeReader, &packages).unwrap();
    assert_eq!(fixed.report.summary.joints, 0);
    assert!(fixed.report.summary.animations.is_empty());
    assert_eq!(
        fixed.report.summary.vertices,
        recipe_clip.report.summary.vertices
    );
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn all_clips_export_names_240_animations_once() {
    let export = ExportRequest {
        build: request("rigged"),
        static_mesh: false,
        clips: ClipSelection::All,
        root_motion: None,
    };
    let artifact =
        application::export_glb(&export, &LocalRecipeReader, &LocalPackages::default()).unwrap();
    let names = &artifact.report.summary.animations;
    assert_eq!(names.len(), 240);
    assert_eq!(
        names.iter().filter(|name| name.ends_with("_RM")).count(),
        120
    );
    assert_eq!(
        names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        240
    );
}

/// A rewrite with the encoders of this release gives the same payload bytes, so a package
/// of package format 2 comes back unchanged except for its revision and its report.
#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn a_rewrite_in_the_current_format_keeps_every_payload() {
    let root = request("default").package_root;
    let output = std::env::temp_dir().join(format!("bevy-human-repack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&output);
    let packages = LocalPackages::default();
    for (package, revision, locks) in [
        ("human.core/hm08-v1", "hm08-v1-rewrite", Vec::new()),
        (
            "human.wardrobe/generated-hm08-v3",
            "generated-hm08-v3-rewrite",
            vec![("human.core".parse().unwrap(), "hm08-v1".to_owned())],
        ),
    ] {
        let manifest = root.join(package).join("manifest.human.pack.json");
        let destination = output
            .join(package.split('/').next().unwrap())
            .join(revision);
        let report = application::import(
            &ImportRequest::Repack {
                package: manifest.clone(),
                output: destination.clone(),
                revision: revision.into(),
                locks,
            },
            &packages,
        )
        .unwrap();
        assert_eq!(report.package.revision, revision);
        let open = |path: &Path| {
            human_assets::ValidatedPackage::open(path, &PackageLimits::default()).unwrap()
        };
        let (before, after) = (
            open(&manifest),
            open(&destination.join("manifest.human.pack.json")),
        );
        assert_eq!(before.manifest.assets.len(), after.manifest.assets.len());
        assert_eq!(before.manifest.dependencies, after.manifest.dependencies);
        assert_eq!(
            before.manifest.payloads.len(),
            after.manifest.payloads.len()
        );
        for (old, new) in before
            .manifest
            .payloads
            .iter()
            .zip(&after.manifest.payloads)
        {
            assert_eq!(old.path, new.path);
            if old.path != "import-report.json" {
                assert_eq!(old.digest, new.digest, "{package}: {}", old.path);
            }
        }
        // The same revision and an existing folder are refused.
        for (revision, destination) in [
            (before.manifest.revision.clone(), output.join("other")),
            ("another".to_owned(), destination),
        ] {
            let refused = application::import(
                &ImportRequest::Repack {
                    package: manifest.clone(),
                    output: destination,
                    revision,
                    locks: Vec::new(),
                },
                &packages,
            );
            assert!(refused.is_err());
        }
    }
    std::fs::remove_dir_all(&output).unwrap();
}

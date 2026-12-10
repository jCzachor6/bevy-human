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
    ports::{ClipSource, HumanResolver, MaterialSource, ModelFileConverter, PreparedHuman},
    requests::{BuildRequest, ClipSelection, ExportRequest, MhmRequest},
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
        id: &human_core::AssetId,
        surface: Option<&human_core::recipe::Surface>,
    ) -> ToolResult<human_assets::export::ResolvedMaterial> {
        self.inner.material(human, id, surface)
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
    assert_eq!(dressed.attachments.len(), 7);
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
    assert_eq!(rig.joints, 126);
    assert!(rig.max_influences > 4);
    assert_eq!(baked.report.packages.len(), 3);

    let mut export = ExportRequest {
        build,
        static_mesh: false,
        clips: ClipSelection::Recipe,
        root_motion: None,
    };
    let recipe_clip = application::export_glb(&export, &LocalRecipeReader, &packages).unwrap();
    assert_eq!(recipe_clip.report.build_key, baked.report.build_key);
    assert_eq!(recipe_clip.report.summary.animations, ["Walk_Loop"]);
    assert_eq!(recipe_clip.report.summary.joints, 126);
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

fn mhm(text: &str, wardrobe: bool, normalize: bool) -> human_assets::source::mhm::MhmConversion {
    let directory = std::env::temp_dir().join(format!(
        "bevy-human-mhm-{}-{}",
        std::process::id(),
        human_core::ContentDigest::of(text.as_bytes())
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let input = directory.join("model.mhm");
    std::fs::write(&input, text).unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut packages = vec![("mh2.core".parse().unwrap(), "4f00e666-hm08-v2".to_owned())];
    let mut manifests = vec![repository.join("crates/human_assets/import/makehuman-hm08.json")];
    if wardrobe {
        packages.push((
            "human.wardrobe".parse().unwrap(),
            "system-20240414-hm08-v3".to_owned(),
        ));
        manifests.push(repository.join("crates/human_assets/import/wardrobe-hm08.json"));
    }
    let result = LocalPackages::default().convert(&MhmRequest {
        input,
        package_root: request("default").package_root,
        packages,
        model: None,
        import_manifests: manifests,
        normalize,
    });
    std::fs::remove_dir_all(&directory).unwrap();
    result.unwrap()
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn a_model_file_maps_by_exact_identity_and_reports_the_rest() {
    let text = "version v2.0.1\nname Test Person\nuuid 1234\ntags a;b\n\
        modifier macrodetails/Age 0.75\nmodifier macrodetails/African 0.5\n\
        modifier macrodetails/Asian 0.25\nmodifier macrodetails/Caucasian 0.25\n\
        modifier head/head-oval 0.4\nmodifier head/head-scale-horiz-decr|incr -0.3\n\
        modifier custom/my-target 1.0\nmodifier head/no-such-control 0.1\n\
        skinMaterial skins/young_caucasian_male/young_caucasian_male.mhmat\n\
        skeleton default.mhskel\n\
        eyes HighPolyEyes 2C12F43B-1303-432c-b7ce-d78346baf2e6\n\
        material HighPolyEyes 2c12f43b-1303-432c-b7ce-d78346baf2e6 eyes/materials/brown.mhmat\n\
        teeth Teeth_Base 3a5c6fd0-1f55-4bd7-a3dc-8b9c5ae29d6e\n\
        tongue Tongue01 5d7f7ab0-6c5e-4b5b-9a58-0c5a3a0c2a11\n\
        hair SomeHair 00000000-0000-0000-0000-000000000000\n\
        material SomeHair 00000000-0000-0000-0000-000000000000 hair/x.mhmat\n\
        subdivide 1\n";
    let converted = mhm(text, true, false);
    let recipe = converted.recipe.recipe();
    assert_eq!(recipe.id, "Test Person");
    assert_eq!(recipe.body.age, 0.75);
    assert_eq!(
        (recipe.body.phenotype.african, recipe.body.phenotype.asian),
        (0.5, 0.25)
    );
    assert_eq!(recipe.modifiers["head/head-oval"], 0.4);
    assert_eq!(recipe.modifiers["head/head-scale-horiz-decr|incr"], -0.3);
    assert_eq!(recipe.modifiers.len(), 2);
    // The recipe paints its own skin: the skin line gives no material.
    assert_eq!(recipe.surface.material, None);
    // The recipe builds its own eyes, teeth and tongue: their lines and the eye
    // material give no attachment.
    assert!(recipe.attachments.is_empty());
    assert!(recipe.face.eyes.enabled && recipe.face.teeth.enabled && recipe.face.tongue.enabled);
    assert_eq!(
        recipe.metadata["mhm"]["tags"],
        serde_json::json!(["a", "b"])
    );
    let report = &converted.report;
    assert!(!report.complete);
    let unresolved = report.unresolved.join("\n");
    for expected in [
        "custom/my-target",
        "head/no-such-control",
        "hair SomeHair",
        "material SomeHair",
    ] {
        assert!(unresolved.contains(expected), "{expected}: {unresolved}");
    }
    assert_eq!(report.unresolved.len(), 4);
    // The skeleton, the unknown keyword, the skin line, the eye line, the eye material,
    // the teeth line and the tongue line.
    assert_eq!(report.unsupported.len(), 7, "{:?}", report.unsupported);
    let count = |text: &str| {
        report
            .unsupported
            .iter()
            .filter(|line| line.contains(text))
            .count()
    };
    assert_eq!((count("`face` section"), count("`skin` section")), (4, 1));
    // The sparse document is the same recipe.
    assert_eq!(
        human_core::HumanRecipe::from_json(&converted.document.to_string())
            .unwrap()
            .recipe(),
        recipe
    );
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn out_of_range_values_stay_unresolved_unless_normalization_is_requested() {
    let text = "version v2.0.1\nmodifier macrodetails/Age 1.5\n\
        modifier head/head-oval -0.2\nmodifier macrodetails/African 0.9\n";
    let strict = mhm(text, false, false);
    assert!(!strict.report.complete);
    assert_eq!(
        strict.report.unresolved.len(),
        3,
        "{:?}",
        strict.report.unresolved
    );
    assert_eq!(strict.recipe.recipe().body.age, 0.5);
    assert!(strict.recipe.recipe().modifiers.is_empty());

    let normalized = mhm(text, false, true);
    assert!(
        normalized.report.complete,
        "{:?}",
        normalized.report.unresolved
    );
    assert_eq!(normalized.report.normalized.len(), 3);
    let recipe = normalized.recipe.recipe();
    assert_eq!(recipe.body.age, 1.0);
    assert_eq!(recipe.modifiers["head/head-oval"], 0.0);
    let phenotype = &recipe.body.phenotype;
    assert!((phenotype.african + phenotype.asian + phenotype.caucasian - 1.0).abs() < 1e-9);
    assert!(phenotype.african > 0.5);
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn a_makehuman_1_model_file_is_refused() {
    let directory = std::env::temp_dir().join(format!("bevy-human-mhm1-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let input = directory.join("old.mhm");
    std::fs::write(&input, "version v1.2.0\nmodifier head/head-oval 0.4\n").unwrap();
    let result = LocalPackages::default().convert(&MhmRequest {
        input,
        package_root: request("default").package_root,
        packages: vec![("mh2.core".parse().unwrap(), "4f00e666-hm08-v2".to_owned())],
        model: None,
        import_manifests: Vec::new(),
        normalize: false,
    });
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(result.is_err_and(|error| error.to_string().contains("MakeHuman II")));
}

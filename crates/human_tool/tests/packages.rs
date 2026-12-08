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
    ports::{ClipSource, HumanResolver, PreparedHuman},
    requests::BuildRequest,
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

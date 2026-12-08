//! Use the application without a filesystem, source checkout, or terminal.
use human_core::{
    AssetId, Capabilities, ContentDigest, ErrorCode, HumanRecipe, ValidatedRecipe, Vec2, Vec3,
    animation::{ClipVariant, SourceClip},
    build::ResolvedHuman,
    catalog::{CompatibleAsset, HumanCatalog, ModelEntry, PackageEntry, RigEntry},
    deform::{BodyAssets, DeformationProgram, RenderSurface},
    geometry::{BaseModel, TargetSet},
};
use human_tool::{
    ToolError, ToolResult, application,
    ports::{
        ClipSource, HumanResolver, PackageCatalog, PackageSource, PreparedHuman, RecipeReader,
    },
    reports::PackageReport,
    requests::{BuildRequest, ValidateRequest},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

const RECIPE: &str = include_str!("../../../assets/humans/default.human.json");

struct MemoryRecipes<'a>(&'a str);

impl RecipeReader for MemoryRecipes<'_> {
    fn read(&self, _: &Path) -> ToolResult<ValidatedRecipe> {
        Ok(HumanRecipe::from_json(self.0)?)
    }
}

fn catalog() -> HumanCatalog {
    let recipe = HumanRecipe::from_json(RECIPE).unwrap().into_recipe();
    let material = AssetId::new("mh2.core/materials/skin-default").unwrap();
    let pin = &recipe.packages[0];
    HumanCatalog {
        packages: BTreeMap::from([(
            pin.id.clone(),
            PackageEntry {
                revision: pin.revision.clone(),
                digest: ContentDigest::of(b"package"),
                dependencies: BTreeMap::new(),
            },
        )]),
        models: BTreeMap::from([(
            recipe.model,
            ModelEntry {
                digest: ContentDigest::of(b"triangle"),
                profiles: BTreeSet::from(["human-default".into()]),
                default_material: material.clone(),
                body_controls: BTreeSet::new(),
                controls: BTreeMap::new(),
            },
        )]),
        materials: BTreeSet::from([material]),
        ..HumanCatalog::default()
    }
}

struct MemoryPackages {
    catalog: HumanCatalog,
    reads: Cell<usize>,
}

impl PackageSource for MemoryPackages {
    fn validate_package(&self, _: &Path) -> ToolResult<PackageReport> {
        panic!("recipe validation must not open an individual package")
    }
    fn catalog(&self, _: &Path) -> ToolResult<HumanCatalog> {
        panic!("recipe validation must use its selected catalog")
    }
    fn recipe_catalog(&self, root: &Path, _: &ValidatedRecipe) -> ToolResult<PackageCatalog> {
        assert_eq!(root, Path::new("memory/packs"));
        self.reads.set(self.reads.get() + 1);
        Ok(PackageCatalog {
            catalog: self.catalog.clone(),
            packages: 1,
        })
    }
}

struct NoClips;

impl ClipSource for NoClips {
    fn clips(
        &self,
        _: ClipVariant,
    ) -> ToolResult<Box<dyn Iterator<Item = ToolResult<SourceClip>> + '_>> {
        panic!("a generation report must not enumerate the animation library")
    }
}

#[derive(Default)]
struct MemoryResolver {
    calls: Cell<usize>,
}

impl HumanResolver for MemoryResolver {
    type Clips = NoClips;

    fn resolve(&self, recipe: ValidatedRecipe, root: &Path) -> ToolResult<PreparedHuman<NoClips>> {
        assert_eq!(root, Path::new("memory/packs"));
        self.calls.set(self.calls.get() + 1);
        let surface = RenderSurface {
            render_to_logical: vec![0, 1, 2],
            uvs: vec![Vec2::ZERO, Vec2::X, Vec2::Y],
            indices: vec![0, 1, 2],
        };
        let model = BaseModel {
            id: recipe.recipe().model.clone(),
            digest: ContentDigest::of(b"triangle"),
            logical_positions: vec![Vec3::ZERO, Vec3::Y, Vec3::Z],
            uvs: surface.uvs.clone(),
            polygons: vec![],
            groups: BTreeMap::new(),
            visible_body_vertices: vec![0, 1, 2],
        };
        let body = BodyAssets {
            targets: TargetSet::default(),
            program: DeformationProgram {
                details: BTreeMap::new(),
                components: BTreeMap::new(),
                groups: vec![],
            },
            render: surface,
            ranges: vec![],
            visible_indices: None,
        };
        let human = ResolvedHuman::with_body(
            recipe,
            Arc::new(catalog()),
            Arc::new(model),
            body,
            &Capabilities::rigged_generation(),
        )?;
        Ok(PreparedHuman {
            human,
            clips: NoClips,
        })
    }
}

fn build_request() -> BuildRequest {
    BuildRequest {
        recipe: "memory/human.json".into(),
        package_root: "memory/packs".into(),
    }
}

#[test]
fn generation_returns_a_report_using_only_injected_data() {
    let resolver = MemoryResolver::default();
    let request = build_request();
    let report = application::generate(&request, &MemoryRecipes(RECIPE), &resolver).unwrap();
    assert_eq!(resolver.calls.get(), 1);
    assert_eq!(report.recipe, request.recipe);
    assert_eq!(
        (
            report.logical_vertices,
            report.render_vertices,
            report.triangles
        ),
        (3, 3, 1)
    );
    assert_eq!(report.bounds.min, Vec3::ZERO);
    assert_eq!(report.bounds.max, Vec3::new(0.0, 1.0, 1.0));
    assert!(report.positions_finite);
    assert!(report.rig.is_none() && report.animation.is_none());
}

#[test]
fn invalid_recipe_preserves_typed_error_and_does_not_resolve_assets() {
    let resolver = MemoryResolver::default();
    let error = application::generate(
        &build_request(),
        &MemoryRecipes("{\"unknown\":true}"),
        &resolver,
    )
    .unwrap_err();
    let ToolError::Human(error) = error else {
        panic!("the human error type was lost")
    };
    assert_eq!(error.code, ErrorCode::HumanUnknownField);
    assert_eq!(error.pointer, "/unknown");
    assert_eq!(resolver.calls.get(), 0);
}

#[test]
fn animation_suite_requires_a_rig_after_using_the_shared_resolver() {
    let resolver = MemoryResolver::default();
    let error = application::animation_suite(&build_request(), &MemoryRecipes(RECIPE), &resolver)
        .unwrap_err();
    assert!(matches!(error, ToolError::MissingFittedRig));
    assert_eq!(resolver.calls.get(), 1);
}

#[test]
fn contract_validation_does_not_resolve_packages_without_an_explicit_root() {
    let packages = MemoryPackages {
        catalog: catalog(),
        reads: Cell::new(0),
    };
    for contract_only in [false, true] {
        let request = ValidateRequest {
            recipe: "memory/human.json".into(),
            contract_only,
            package_root: None,
        };
        let report = application::validate(&request, &MemoryRecipes(RECIPE), &packages).unwrap();
        assert_eq!(report.resolved_packages, None);
    }
    assert_eq!(packages.reads.get(), 0);
}

#[test]
fn resolved_contract_validation_checks_package_identity_even_in_contract_only_mode() {
    let mut packages = MemoryPackages {
        catalog: catalog(),
        reads: Cell::new(0),
    };
    let request = ValidateRequest {
        recipe: "memory/human.json".into(),
        contract_only: true,
        package_root: Some("memory/packs".into()),
    };
    let report = application::validate(&request, &MemoryRecipes(RECIPE), &packages).unwrap();
    assert_eq!(report.resolved_packages, Some(1));
    packages
        .catalog
        .packages
        .values_mut()
        .next()
        .unwrap()
        .revision = "wrong".into();
    let ToolError::Human(error) =
        application::validate(&request, &MemoryRecipes(RECIPE), &packages).unwrap_err()
    else {
        panic!("expected a structured human error")
    };
    assert_eq!(error.code, ErrorCode::HumanPackageRevision);
    assert_eq!(error.pointer, "/packages/0");
    assert!(error.asset.is_some());
    assert_eq!(packages.reads.get(), 2);
}

#[test]
fn contract_only_does_not_apply_the_runtime_gpu_joint_limit() {
    let mut value: serde_json::Value = serde_json::from_str(RECIPE).unwrap();
    value["rig"] = serde_json::json!({"asset":"mh2.core/rigs/test", "skinning":"gpu4"});
    let text = value.to_string();
    let mut catalog = catalog();
    catalog.rigs.insert(
        AssetId::new("mh2.core/rigs/test").unwrap(),
        RigEntry {
            compatibility: CompatibleAsset {
                models: BTreeSet::from([ContentDigest::of(b"triangle")]),
            },
            joint_count: 4096,
            body_units: BTreeMap::new(),
            face_units: BTreeMap::new(),
        },
    );
    let packages = MemoryPackages {
        catalog,
        reads: Cell::new(0),
    };
    let mut request = ValidateRequest {
        recipe: "memory/human.json".into(),
        contract_only: true,
        package_root: Some("memory/packs".into()),
    };
    application::validate(&request, &MemoryRecipes(&text), &packages).unwrap();
    request.contract_only = false;
    let ToolError::Human(error) =
        application::validate(&request, &MemoryRecipes(&text), &packages).unwrap_err()
    else {
        panic!("expected a structured capability error")
    };
    assert_eq!(error.code, ErrorCode::HumanUnsupportedFeature);
    assert_eq!(error.pointer, "/rig/skinning");
}

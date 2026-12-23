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
        ClipSource, HumanResolver, MaterialSource, PackageCatalog, PackageSource, PreparedHuman,
        RecipeReader,
    },
    reports::PackageReport,
    requests::{BuildRequest, ClipSelection, ConvertRequest, ExportRequest, ValidateRequest},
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
    fn read_text(&self, _: &Path) -> ToolResult<String> {
        Ok(self.0.to_owned())
    }
}

fn catalog() -> HumanCatalog {
    let recipe = HumanRecipe::from_json(RECIPE).unwrap().into_recipe();
    let material = AssetId::new("human.core/materials/skin-default").unwrap();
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

impl MaterialSource for NoClips {
    fn material(
        &self,
        _human: &human_core::build::ResolvedHuman,
        mesh: &mut human_core::export::ExportMesh,
        surface: Option<&human_core::recipe::Surface>,
    ) -> ToolResult<human_assets::export::ResolvedMaterial> {
        // The single body surface receives the recipe surface values.
        assert!(surface.is_some());
        Ok(human_assets::export::ResolvedMaterial {
            material: human_assets::data::NativeMaterial {
                id: mesh.material.clone(),
                color_srgba: [1.0; 4],
                roughness: 0.5,
                metallic: 0.0,
                double_sided: false,
                alpha_blend: false,
                color_texture: None,
                normal_texture: None,
                occlusion_texture: None,
                alpha_cutoff: None,
                flip_normal_y: false,
                garment: None,
                diagnostics: Vec::new(),
            },
            color: None,
            normal: None,
            occlusion: None,
            maps: Default::default(),
        })
    }

    fn notices(&self) -> ToolResult<Vec<human_core::export::ExportNotice>> {
        Ok(vec![human_core::export::ExportNotice {
            package: "human.core".parse().unwrap(),
            path: "notices/license.txt".into(),
            text: "CC0".into(),
        }])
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
            ..Default::default()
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
    value["rig"] = serde_json::json!({"asset":"human.core/rigs/test", "skinning":"gpu4"});
    let text = value.to_string();
    let mut catalog = catalog();
    catalog.rigs.insert(
        AssetId::new("human.core/rigs/test").unwrap(),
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

#[test]
fn bake_returns_bytes_that_decode_to_the_injected_build() {
    let resolver = MemoryResolver::default();
    let artifact = application::bake(&build_request(), &MemoryRecipes(RECIPE), &resolver).unwrap();
    assert_eq!(artifact.report.bytes, artifact.bytes.len());
    assert_eq!((artifact.report.meshes, artifact.report.vertices), (1, 3));
    assert!(artifact.report.rig.is_none());
    assert_eq!(artifact.report.notices, 1);
    let human = human_assets::codec::baked::decode_baked(
        &artifact.bytes,
        &human_assets::PackageLimits::default(),
    )
    .unwrap();
    assert_eq!(human.identity.build_key, artifact.report.build_key);
    assert_eq!(
        human.identity.packages[0].digest,
        ContentDigest::of(b"package")
    );
    assert_eq!(human.meshes[0].positions, [Vec3::ZERO, Vec3::Y, Vec3::Z]);
    // The stored recipe is the canonical form of the input.
    assert_eq!(
        human.identity.recipe,
        HumanRecipe::from_json(RECIPE)
            .unwrap()
            .canonical_json()
            .unwrap()
    );
}

#[test]
fn glb_export_without_a_rig_is_static_and_refuses_clips() {
    let resolver = MemoryResolver::default();
    let mut request = ExportRequest {
        build: build_request(),
        static_mesh: false,
        clips: ClipSelection::Recipe,
        root_motion: None,
    };
    let artifact = application::export_glb(&request, &MemoryRecipes(RECIPE), &resolver).unwrap();
    assert_eq!(&artifact.bytes[..4], b"glTF");
    let summary = &artifact.report.summary;
    assert_eq!(
        (summary.joints, summary.vertices, summary.triangles),
        (0, 3, 1)
    );
    assert!(summary.animations.is_empty());
    // A clip selection is an error, not a silent static file. The clip source is not read.
    for clips in [
        ClipSelection::All,
        ClipSelection::Listed(vec![
            AssetId::new("ual.core/animations/in_place/Walk_Loop").unwrap(),
        ]),
    ] {
        request.clips = clips;
        let error = application::export_glb(&request, &MemoryRecipes(RECIPE), &resolver);
        assert!(matches!(error, Err(ToolError::ClipsNeedRig)));
    }
}

#[test]
fn recipe_conversion_needs_a_released_source_schema() {
    let convert = |from: &str| {
        application::convert_recipe(
            &ConvertRequest {
                recipe: "memory/human.json".into(),
                from: from.into(),
            },
            &MemoryRecipes(RECIPE),
        )
        .unwrap_err()
    };
    // A recipe of this schema line needs no conversion.
    for other in ["1.0.0", "0.7.0", "0.0.9"] {
        assert!(matches!(convert(other), ToolError::NoConversion(release) if release == other));
    }
    for malformed in ["1.0", "one", "1.0.0.0", "", "v1.0.0"] {
        assert!(
            matches!(convert(malformed), ToolError::InvalidRelease(_)),
            "{malformed}"
        );
    }
}

#[test]
fn a_release_0_recipe_loses_its_face_slots_and_gets_the_new_package_revisions() {
    const OLD: &str = r#"{"format":"bevy-human","id":"old","packages":[
        {"id":"mh2.core","revision":"4f00e666-hm08-v1"},
        {"id":"human.wardrobe","revision":"system-20240414-hm08-v1"},
        {"id":"other.pack","revision":"r1"}],
        "model":"mh2.core/models/hm08","attachments":[
        {"slot":"eyes","asset":"mh2.core/eyes/low","material":"human.wardrobe/materials/eyes-brown"},
        {"slot":"clothes","asset":"human.wardrobe/clothes/tunic"},
        {"slot":"eyelashes","asset":"human.wardrobe/eyelashes/lashes"},
        {"slot":"teeth","asset":"human.wardrobe/teeth/base"}],
        "surface":{"material":"human.wardrobe/materials/skin-light","roughness":0.5}}"#;
    // The current validator refuses the old slots and names their replacement.
    let refused = HumanRecipe::from_json(OLD).unwrap_err();
    assert_eq!(refused.pointer, "/attachments/0/slot");
    assert!(
        refused.message.contains("`face` section"),
        "{}",
        refused.message
    );

    let report = application::convert_recipe(
        &ConvertRequest {
            recipe: "memory/human.json".into(),
            from: "0.1.1".into(),
        },
        &MemoryRecipes(OLD),
    )
    .unwrap();
    assert_eq!(
        report.changes,
        [
            "/attachments/0: removed; `face.eyes` builds this part",
            "/attachments/2: removed; `face.lashes` builds this part",
            "/attachments/3: removed; `face.teeth` builds this part",
            "/surface/material: removed; the `skin` section paints the skin",
            "/packages/0/id: mh2.core -> human.core",
            "/packages/0/revision: 4f00e666-hm08-v1 -> hm08-v1",
            "/packages/1/revision: system-20240414-hm08-v1 -> generated-hm08-v3",
            "/model: mh2.core/models/hm08 -> human.core/models/hm08",
        ]
    );
    let recipe = HumanRecipe::from_json(&report.recipe)
        .unwrap()
        .into_recipe();
    assert_eq!(recipe.id, "old");
    assert_eq!(recipe.attachments.len(), 1);
    assert_eq!(
        recipe.attachments[0].asset.as_str(),
        "human.wardrobe/clothes/tunic"
    );
    assert_eq!(recipe.packages[2].revision, "r1");
    assert!(recipe.face.eyes.enabled && recipe.face.lashes.enabled && recipe.face.teeth.enabled);
    // The other fields of the surface keep their values.
    assert_eq!(
        (recipe.surface.material, recipe.surface.roughness),
        (None, Some(0.5))
    );
    // A recipe that needs no change converts to itself.
    let same = application::convert_recipe(
        &ConvertRequest {
            recipe: "memory/human.json".into(),
            from: "0.1.0".into(),
        },
        &MemoryRecipes(&report.recipe),
    )
    .unwrap();
    assert!(same.changes.is_empty());
    assert_eq!(same.recipe, report.recipe);
}

#[test]
fn a_release_0_2_recipe_loses_its_teeth_tongue_and_skin_image() {
    const OLD: &str = r##"{"format":"bevy-human","id":"old","packages":[
        {"id":"mh2.core","revision":"4f00e666-hm08-v2"},
        {"id":"human.wardrobe","revision":"system-20240414-hm08-v2"}],
        "model":"mh2.core/models/hm08","face":{"seed":5,"eyes":{"inputs":{"iris":"#3a6ea5"}}},
        "attachments":[
        {"slot":"clothes","asset":"human.wardrobe/clothes/casual-suit"},
        {"slot":"teeth","asset":"human.wardrobe/teeth/base"},
        {"slot":"tongue","asset":"human.wardrobe/tongue/base","enabled":false}],
        "surface":{"material":"human.wardrobe/materials/skin-light"}}"##;
    let refused = HumanRecipe::from_json(OLD).unwrap_err();
    assert_eq!(refused.pointer, "/attachments/1/slot");
    assert!(
        refused.message.contains("`face` section"),
        "{}",
        refused.message
    );
    let convert = |from: &str, text: &'static str| {
        application::convert_recipe(
            &ConvertRequest {
                recipe: "memory/human.json".into(),
                from: from.into(),
            },
            &MemoryRecipes(text),
        )
        .unwrap()
    };
    let report = convert("0.2.0", OLD);
    assert_eq!(
        report.changes,
        [
            "/attachments/1: removed; `face.teeth` builds this part",
            "/attachments/2: removed; `face.tongue` builds this part",
            "/surface/material: removed; the `skin` section paints the skin",
            "/packages/0/id: mh2.core -> human.core",
            "/packages/0/revision: 4f00e666-hm08-v2 -> hm08-v1",
            "/packages/1/revision: system-20240414-hm08-v2 -> generated-hm08-v3",
            "/model: mh2.core/models/hm08 -> human.core/models/hm08",
        ]
    );
    let recipe = HumanRecipe::from_json(&report.recipe)
        .unwrap()
        .into_recipe();
    let assets: Vec<_> = recipe
        .attachments
        .iter()
        .map(|attachment| attachment.asset.as_str())
        .collect();
    assert_eq!(assets, ["human.wardrobe/clothes/casual-suit"]);
    assert_eq!(recipe.packages[0].id.as_str(), "human.core");
    assert_eq!(recipe.packages[0].revision, "hm08-v1");
    assert_eq!(recipe.model.as_str(), "human.core/models/hm08");
    assert_eq!(recipe.face.seed, 5);
    assert_eq!(recipe.face.eyes.inputs.len(), 1);
    assert_eq!(recipe.surface.material, None);
    // The surface section had only the material: it goes, and its defaults stay.
    let written: serde_json::Value = serde_json::from_str(&report.recipe).unwrap();
    assert!(written.get("surface").is_none(), "{written}");
    // A material of another package stays: that human gets no painted skin. The material
    // ID changes with the name of its package.
    const OTHER: &str = r#"{"format":"bevy-human","id":"old","packages":[
        {"id":"mh2.core","revision":"4f00e666-hm08-v2"}],
        "model":"mh2.core/models/hm08",
        "surface":{"material":"mh2.core/materials/skin-default"}}"#;
    let other = convert("0.2.0", OTHER);
    assert_eq!(
        other.changes,
        [
            "/packages/0/id: mh2.core -> human.core",
            "/packages/0/revision: 4f00e666-hm08-v2 -> hm08-v1",
            "/model: mh2.core/models/hm08 -> human.core/models/hm08",
            "/surface/material: mh2.core/materials/skin-default -> human.core/materials/skin-default",
        ]
    );
    let recipe = HumanRecipe::from_json(&other.recipe).unwrap().into_recipe();
    assert_eq!(
        recipe.surface.material.unwrap().as_str(),
        "human.core/materials/skin-default"
    );
    // The package revisions of release 0.1 are not the revisions of release 0.2: the
    // step from 0.2 does not move them.
    const MIXED: &str = r#"{"format":"bevy-human","id":"old","packages":[
        {"id":"mh2.core","revision":"4f00e666-hm08-v1"},
        {"id":"human.wardrobe","revision":"system-20240414-hm08-v1"}],
        "model":"mh2.core/models/hm08"}"#;
    assert!(convert("0.2.0", MIXED).changes.is_empty());
}

#[test]
fn a_release_0_5_recipe_gets_the_own_core_package_and_the_new_revisions() {
    const OLD: &str = r#"{"format":"bevy-human","id":"mh2.core/guard",
        "metadata":{"source":{"asset":"mh2.core/original"}},"packages":[
        {"id":"mh2.core","revision":"4f00e666-hm08-v2"},
        {"id":"human.wardrobe","revision":"system-20240414-hm08-v3"},
        {"id":"ual.core","revision":"desktop-ual1-v2"}],
        "model":"mh2.core/models/hm08",
        "attachments":[{"slot":"clothes","asset":"human.wardrobe/clothes/tunic"}],
        "rig":{"asset":"ual.core/rigs/ual1"},
        "pose":{"expression":{"asset":"mh2.core/expressions/smile","weight":0.8}}}"#;
    // Release 0.5 has the clothing slot of this release, so the recipe is valid; its pins are old.
    HumanRecipe::from_json(OLD).unwrap();
    for from in ["0.3.0", "0.4.1", "0.5.0"] {
        let report = application::convert_recipe(
            &ConvertRequest {
                recipe: "memory/human.json".into(),
                from: from.into(),
            },
            &MemoryRecipes(OLD),
        )
        .unwrap();
        assert_eq!(
            report.changes,
            [
                "/packages/0/id: mh2.core -> human.core",
                "/packages/0/revision: 4f00e666-hm08-v2 -> hm08-v1",
                "/packages/1/revision: system-20240414-hm08-v3 -> generated-hm08-v3",
                "/packages/2/revision: desktop-ual1-v2 -> desktop-ual1-v3",
                "/model: mh2.core/models/hm08 -> human.core/models/hm08",
                "/pose/expression/asset: mh2.core/expressions/smile -> human.core/expressions/smile",
            ],
            "{from}"
        );
        let recipe = HumanRecipe::from_json(&report.recipe)
            .unwrap()
            .into_recipe();
        assert_eq!(recipe.id, "mh2.core/guard");
        assert_eq!(recipe.metadata["source"]["asset"], "mh2.core/original");
        assert_eq!(
            recipe.attachments[0].asset.as_str(),
            "human.wardrobe/clothes/tunic"
        );
        assert_eq!(recipe.rig.unwrap().asset.as_str(), "ual.core/rigs/ual1");
    }
}

#[test]
fn a_release_0_6_recipe_gets_the_new_wardrobe_revision() {
    const OLD: &str = r#"{"format":"bevy-human","packages":[
        {"id":"human.core","revision":"hm08-v1"},
        {"id":"human.wardrobe","revision":"generated-hm08-v2"}],
        "model":"human.core/models/hm08",
        "attachments":[{"slot":"clothes","asset":"human.wardrobe/clothes/belt"}],
        "geometry":{"proxy":"human.wardrobe/proxies/male-generic"}}"#;
    let report = application::convert_recipe(
        &ConvertRequest {
            recipe: "memory/human.json".into(),
            from: "0.6.0".into(),
        },
        &MemoryRecipes(OLD),
    )
    .unwrap();
    assert_eq!(
        report.changes,
        ["/packages/1/revision: generated-hm08-v2 -> generated-hm08-v3"]
    );
    HumanRecipe::from_json(&report.recipe).unwrap();
}

#[test]
fn scalp_hair_of_an_earlier_release_has_no_conversion() {
    let base = serde_json::json!({
        "format": "bevy-human",
        "packages": [
            {"id": "human.core", "revision": "hm08-v1"},
            {"id": "human.wardrobe", "revision": "generated-hm08-v2"},
            {"id": "ual.core", "revision": "desktop-ual1-v3"}
        ],
        "model": "human.core/models/hm08",
        "rig": {"asset": "ual.core/rigs/ual1"},
        "attachments": [{"slot": "clothes", "asset": "human.wardrobe/clothes/tunic"}]
    });
    let hair = |slot: &str, asset: &str, enabled: bool| serde_json::json!({"slot": slot, "asset": asset, "enabled": enabled});
    type Case = (Box<dyn Fn(&mut serde_json::Value)>, ErrorCode, &'static str);
    let cases: Vec<Case> = vec![
        (
            Box::new(|v| {
                v["packages"].as_array_mut().unwrap().push(
                    serde_json::json!({"id": "human.hair", "revision": "system-20240414-hm08-v2"}),
                )
            }),
            ErrorCode::HumanPackageRevision,
            "/packages/3/id",
        ),
        (
            Box::new(move |v| {
                v["attachments"].as_array_mut().unwrap().push(hair(
                    "hair",
                    "human.wardrobe/hair/short",
                    true,
                ))
            }),
            ErrorCode::HumanStructure,
            "/attachments/1/slot",
        ),
        (
            Box::new(move |v| {
                v["attachments"].as_array_mut().unwrap().push(hair(
                    "hair",
                    "human.hair/hair/long",
                    false,
                ))
            }),
            ErrorCode::HumanStructure,
            "/attachments/1/slot",
        ),
        (
            Box::new(move |v| {
                v["attachments"].as_array_mut().unwrap().push(hair(
                    "clothes",
                    "human.wardrobe/hair/afro",
                    false,
                ))
            }),
            ErrorCode::HumanMissingAsset,
            "/attachments/1/asset",
        ),
        (
            Box::new(|v| {
                v["attachments"][0]["material"] = "human.wardrobe/materials/hair-short".into()
            }),
            ErrorCode::HumanMissingAsset,
            "/attachments/0/material",
        ),
        (
            Box::new(|v| v["physics"] = serde_json::json!({"hair": {"enabled": false}})),
            ErrorCode::HumanUnknownField,
            "/physics/hair",
        ),
    ];
    for (change, code, pointer) in &cases {
        let mut document = base.clone();
        change(&mut document);
        let text = document.to_string();
        for from in ["0.1.0", "0.2.0", "0.3.0", "0.5.0", "0.6.0"] {
            let error = application::convert_recipe(
                &ConvertRequest {
                    recipe: "memory/human.json".into(),
                    from: from.into(),
                },
                &MemoryRecipes(&text),
            )
            .unwrap_err();
            let ToolError::Human(error) = error else {
                panic!("{from} {pointer}: {error}");
            };
            assert_eq!(
                (error.code, error.pointer.as_str()),
                (*code, *pointer),
                "{from}"
            );
        }
    }
}

#[test]
fn a_schema_or_contract_change_needs_a_greater_major_or_a_greater_0_x_minor() {
    use human_tool::requests::{PreviousRelease, SchemaReleaseRequest};
    let check = |version: &str, previous: Option<(&str, &str, &str)>| {
        application::check_schema_release(&SchemaReleaseRequest {
            version: version.into(),
            schema: "{\"a\": 1,  \"b\": 2}".into(),
            contract: "rule one\nrule two\n".into(),
            previous: previous.map(|(version, schema, contract)| PreviousRelease {
                version: version.into(),
                schema: schema.into(),
                contract: contract.into(),
            }),
        })
    };
    // The first release establishes the baseline.
    assert_eq!(check("0.1.0", None).unwrap().previous, None);
    // Key order, spaces, and line ends are not changes.
    let same = ("0.1.0", "{\"b\":2,\"a\":1}", "rule one  \r\nrule two");
    let report = check("0.1.1", Some(same)).unwrap();
    assert!(!report.schema_changed && !report.contract_changed);
    for (schema, contract) in [("{\"a\":1}", same.2), (same.1, "rule one\nrule 2\n")] {
        // After a 0.x release, a change needs a greater minor or a greater major.
        // A patch release cannot have it.
        for version in ["0.1.1", "0.1.9"] {
            let error = check(version, Some(("0.1.0", schema, contract))).unwrap_err();
            assert!(
                matches!(&error, ToolError::SchemaNeedsRelease { required, .. } if required == "0.2.0"),
                "{error}"
            );
        }
        for version in ["0.2.0", "0.3.1", "1.0.0"] {
            let report = check(version, Some(("0.1.0", schema, contract))).unwrap();
            assert!(report.schema_changed || report.contract_changed);
        }
        // After release 1.0.0, a change needs a greater major. A greater minor is not sufficient.
        for version in ["1.2.1", "1.3.0"] {
            let error = check(version, Some(("1.2.0", schema, contract))).unwrap_err();
            assert!(
                matches!(&error, ToolError::SchemaNeedsRelease { required, .. } if required == "2.0.0"),
                "{error}"
            );
        }
        let report = check("2.0.0", Some(("1.2.0", schema, contract))).unwrap();
        assert!(report.schema_changed || report.contract_changed);
    }
    // The candidate must be later than the previous release.
    for version in ["0.1.0", "0.0.9"] {
        assert!(matches!(
            check(version, Some(same)),
            Err(ToolError::ReleaseNotLater { .. })
        ));
    }
    assert!(matches!(
        check("1.0", None),
        Err(ToolError::InvalidRelease(_))
    ));
}

#[test]
fn measurement_times_each_headless_stage_of_the_injected_build() {
    let resolver = MemoryResolver::default();
    let report = application::measure(
        &human_tool::requests::MeasureRequest {
            build: build_request(),
            runs: 3,
        },
        &MemoryRecipes(RECIPE),
        &resolver,
    )
    .unwrap();
    let stages: Vec<_> = report.stages.iter().map(|s| s.stage.as_str()).collect();
    // No rig: the clip and frame stages are absent.
    assert_eq!(
        stages,
        [
            "resolve",
            "generate",
            "export_model",
            "bake_encode",
            "bake_decode",
            "body_material",
            "materials",
            "glb_write"
        ]
    );
    assert!(report.stages.iter().all(|s| s.runs == 3
        && s.median_ms >= 0.0
        && s.median_ms <= s.p95_ms
        && s.p95_ms <= s.max_ms));
    assert_eq!(
        (report.vertices, report.triangles, report.joints),
        (3, 1, 0)
    );
    // One first resolve and three timed resolves.
    assert_eq!(resolver.calls.get(), 4);
}

//! Host-selected packages. The plugin does not scan source folders.
use bevy::prelude::Resource;
use human_assets::{
    AssetError, PackageLimits, ValidatedPackage, body_assets, package::merge_catalogs,
};
use human_core::{
    AssetId, ErrorCode, HumanError, HumanResult,
    build::{GeneratedHuman, ResolvedHuman, generate},
    deform::visible_body_minimum_y,
    geometry::BaseModel,
    recipe::{Skinning, ValidatedRecipe},
    validation::Capabilities,
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
struct CachedModel {
    base: Arc<BaseModel>,
    assets: Arc<human_core::deform::BodyAssets>,
}

#[derive(Clone)]
struct RegistryInner {
    packages: Vec<Arc<ValidatedPackage>>,
    cache: Arc<Mutex<BTreeMap<(AssetId, human_core::ContentDigest), CachedModel>>>,
}

/// Immutable package selection for one world. Hosts pass manifest paths; duplicate identities must match.
#[derive(Resource, Clone)]
pub struct HumanPackageRegistry {
    inner: RegistryInner,
}

impl HumanPackageRegistry {
    /// Checked identities selected by the host. Payload paths remain package-local.
    pub fn manifests(&self) -> impl Iterator<Item = &human_assets::PackageManifest> {
        self.inner.packages.iter().map(|package| &package.manifest)
    }
    pub fn from_manifests<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> HumanResult<Self> {
        let mut packages = Vec::new();
        for path in paths {
            let package = ValidatedPackage::open(path.as_ref(), &PackageLimits::default())
                .map_err(human_error)?;
            if let Some(existing) = packages.iter().find(|existing: &&ValidatedPackage| {
                existing.manifest.id == package.manifest.id
                    && existing.manifest.revision == package.manifest.revision
            }) {
                if existing.manifest.content_digest != package.manifest.content_digest {
                    return Err(HumanError::new(
                        ErrorCode::HumanIncompatibleAsset,
                        "",
                        "duplicate package identity has different content",
                    )
                    .with_asset(&package.manifest.id));
                }
                continue;
            }
            packages.push(package);
        }
        Ok(Self {
            inner: RegistryInner {
                packages: packages.into_iter().map(Arc::new).collect(),
                cache: Arc::new(Mutex::new(BTreeMap::new())),
            },
        })
    }

    pub(crate) fn build(&self, recipe: ValidatedRecipe) -> HumanResult<BuiltBody> {
        recipe.check_capabilities(&Capabilities::rigged_generation())?;
        let selected = self.selected(&recipe)?;
        let owned: Vec<ValidatedPackage> =
            selected.iter().map(|package| (**package).clone()).collect();
        let catalog = merge_catalogs(&owned).map_err(human_error)?;
        recipe.validate_catalog(&catalog, &Capabilities::rigged_generation())?;
        let model_id = recipe.recipe().model.clone();
        let owner = selected
            .iter()
            .find(|package| package.catalog.models.contains_key(&model_id))
            .ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    "/model",
                    "model is absent from the selected packages",
                )
                .with_asset(&model_id)
            })?;
        let cached = self.cached(owner, &model_id)?;
        let outfit = human_assets::generate::outfit_assets(&owned, &recipe, &cached.base)
            .map_err(human_error)?;
        let rig = human_assets::generate::rig_assets(&owned, &recipe, &cached.base)
            .map_err(human_error)?;
        let skinning = recipe.recipe().rig.as_ref().map(|rig| rig.skinning);
        let mut resolved = ResolvedHuman::with_body(
            recipe,
            Arc::new(catalog),
            Arc::clone(&cached.base),
            (*cached.assets).clone(),
            &Capabilities::rigged_generation(),
        )?;
        resolved.outfit = Some(Arc::new(outfit));
        resolved.rig = rig.map(Arc::new);
        let generated = generate(&resolved)?;
        #[cfg(feature = "render")]
        let surfaces = crate::surfaces::prepare(
            &owned,
            &resolved.recipe,
            &catalog_material(&resolved),
            &generated,
            skinning,
        )?;
        let visible_min_y = visible_body_minimum_y(
            &generated.logical_positions,
            &cached.base.visible_body_vertices,
            &cached.assets.ranges,
        )?;
        Ok(BuiltBody {
            generated,
            visible_min_y,
            skinning,
            #[cfg(feature = "render")]
            surfaces,
            outfit: resolved.outfit.expect("resolved fitting assets"),
        })
    }

    fn selected(&self, recipe: &ValidatedRecipe) -> HumanResult<Vec<Arc<ValidatedPackage>>> {
        recipe
            .recipe()
            .packages
            .iter()
            .enumerate()
            .map(|(index, pin)| {
                self.inner
                    .packages
                    .iter()
                    .find(|package| {
                        package.manifest.id == pin.id && package.manifest.revision == pin.revision
                    })
                    .cloned()
                    .ok_or_else(|| {
                        HumanError::new(
                            ErrorCode::HumanPackageRevision,
                            format!("/packages/{index}"),
                            "missing package revision was not selected",
                        )
                        .with_asset(&pin.id)
                    })
            })
            .collect()
    }

    fn cached(&self, package: &ValidatedPackage, id: &AssetId) -> HumanResult<CachedModel> {
        let mut cache = self
            .inner
            .cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let key = (id.clone(), package.manifest.content_digest);
        if let Some(hit) = cache.get(&key) {
            return Ok(hit.clone());
        }
        let imported = package.load_model(id).map_err(human_error)?;
        let targets = package.load_targets(id).map_err(human_error)?;
        let assets = body_assets(&imported, &targets).map_err(human_error)?;
        let cached = CachedModel {
            base: Arc::new(imported.base),
            assets: Arc::new(assets),
        };
        cache.insert(key, cached.clone());
        Ok(cached)
    }
}

pub(crate) struct BuiltBody {
    pub generated: GeneratedHuman,
    pub visible_min_y: f32,
    pub skinning: Option<Skinning>,
    pub outfit: Arc<human_core::attachment::OutfitAssets>,
    #[cfg(feature = "render")]
    pub surfaces: Vec<crate::surfaces::PreparedSurface>,
}

#[cfg(feature = "render")]
fn catalog_material(resolved: &ResolvedHuman) -> AssetId {
    resolved
        .recipe
        .recipe()
        .surface
        .material
        .clone()
        .unwrap_or_else(|| {
            resolved.catalog.models[&resolved.recipe.recipe().model]
                .default_material
                .clone()
        })
}

fn human_error(error: AssetError) -> HumanError {
    HumanError::new(error_code(error.code), error.context, error.message)
}

fn error_code(code: &str) -> ErrorCode {
    match code {
        "HUMAN_SYNTAX" => ErrorCode::HumanSyntax,
        "HUMAN_STRUCTURE" => ErrorCode::HumanStructure,
        "HUMAN_UNKNOWN_FIELD" => ErrorCode::HumanUnknownField,
        "HUMAN_DUPLICATE_KEY" => ErrorCode::HumanDuplicateKey,
        "HUMAN_RANGE" => ErrorCode::HumanRange,
        "HUMAN_INVALID_ID" => ErrorCode::HumanInvalidId,
        "HUMAN_PACKAGE_REVISION" => ErrorCode::HumanPackageRevision,
        "HUMAN_MISSING_ASSET" => ErrorCode::HumanMissingAsset,
        "HUMAN_UNKNOWN_CONTROL" => ErrorCode::HumanUnknownControl,
        "HUMAN_INCOMPATIBLE_ASSET"
        | "HUMAN_PACKAGE_CHECKSUM"
        | "HUMAN_ASSET_DATA"
        | "HUMAN_ASSET_IO" => ErrorCode::HumanIncompatibleAsset,
        "HUMAN_RIG_REQUIRED" => ErrorCode::HumanRigRequired,
        "HUMAN_UNSUPPORTED_FEATURE" => ErrorCode::HumanUnsupportedFeature,
        "HUMAN_RESOURCE_LIMIT" => ErrorCode::HumanResourceLimit,
        "HUMAN_GEOMETRY" => ErrorCode::HumanGeometry,
        "HUMAN_RIG" => ErrorCode::HumanRig,
        "HUMAN_INFRASTRUCTURE" => ErrorCode::HumanInfrastructure,
        _ => ErrorCode::HumanIncompatibleAsset,
    }
}

//! Host-selected packages. The plugin does not scan source folders.
use bevy::prelude::Resource;
use human_assets::{
    AssetError, PackageLimits, ValidatedPackage, body_assets, package::merge_catalogs,
};
use human_core::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    animation::{ANIMATION_ADAPTER_VERSION, AdaptedClip, adapt_clip},
    build::{GeneratedHuman, ResolvedHuman, generate},
    deform::visible_body_minimum_y,
    geometry::BaseModel,
    recipe::{Skinning, ValidatedRecipe},
    validation::Capabilities,
};
use std::{
    collections::{BTreeMap, VecDeque},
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
    clips: Arc<Mutex<ClipCache>>,
    /// The painted skins of the most recent humans.
    #[cfg(feature = "render")]
    skins: Arc<human_face::skin::SkinCache>,
}

/// The default memory for kept painted skins: four skins of five images of 16 MiB (the
/// colour, the normal directions and three packed material maps).
#[cfg(feature = "render")]
const SKIN_CACHE_BYTES: usize = 320 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ClipKey {
    id: AssetId,
    source: ContentDigest,
    rig: ContentDigest,
    adapter: u32,
}

#[derive(Default)]
struct ClipCache {
    entries: BTreeMap<ClipKey, Arc<AdaptedClip>>,
    order: VecDeque<ClipKey>,
    limit: usize,
}

impl ClipCache {
    fn new(limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            order: VecDeque::new(),
            limit,
        }
    }
    fn get(&mut self, key: &ClipKey) -> Option<Arc<AdaptedClip>> {
        let value = self.entries.get(key).cloned()?;
        self.order.retain(|candidate| candidate != key);
        self.order.push_back(key.clone());
        Some(value)
    }
    fn insert(&mut self, key: ClipKey, value: Arc<AdaptedClip>) {
        if self.entries.insert(key.clone(), value).is_some() {
            self.order.retain(|candidate| candidate != &key);
        }
        self.order.push_back(key);
        while self.order.len() > self.limit.max(1) {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }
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
    /// Open every package revision in a package folder with the layout
    /// `<root>/<package id>/<revision>/manifest.human.pack.json`. This is the layout
    /// that the `human_tool` import commands write. The folder is read once.
    pub fn from_package_root(root: impl AsRef<Path>) -> HumanResult<Self> {
        let root = root.as_ref();
        let failure = |message: String| HumanError::new(ErrorCode::HumanMissingAsset, "", message);
        let mut found = Vec::new();
        let packages = std::fs::read_dir(root)
            .map_err(|error| failure(format!("package folder {}: {error}", root.display())))?;
        for package in packages.flatten() {
            let Ok(revisions) = std::fs::read_dir(package.path()) else {
                continue;
            };
            for revision in revisions.flatten() {
                let manifest = revision.path().join("manifest.human.pack.json");
                if manifest.is_file() {
                    found.push(manifest);
                }
            }
        }
        found.sort();
        if found.is_empty() {
            return Err(failure(format!(
                "no package manifests under {}",
                root.display()
            )));
        }
        Self::from_manifests(found)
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
                clips: Arc::new(Mutex::new(ClipCache::new(32))),
                #[cfg(feature = "render")]
                skins: Arc::new(human_face::skin::SkinCache::new(SKIN_CACHE_BYTES)),
            },
        })
    }

    /// Keep at most this number of bytes of painted skins. A painted skin has 80 MiB.
    /// The plugin keeps the skins of the most recent humans, so a human that is built
    /// again for new clothes or a new pose is not painted again. The default is 320 MiB.
    /// With 0 the plugin keeps no skin and paints at each build.
    #[cfg(feature = "render")]
    pub fn with_skin_memory(mut self, bytes: usize) -> Self {
        self.inner.skins = Arc::new(human_face::skin::SkinCache::new(bytes));
        self
    }

    /// The number of kept painted skins, and their bytes.
    #[cfg(feature = "render")]
    pub fn skin_memory(&self) -> (usize, usize) {
        self.inner.skins.usage()
    }

    /// Adapt one clip of the selected packages to the fitted rig of a ready human.
    /// Give the result to [`crate::HumanAnimation::set_clip`] or
    /// [`crate::HumanAnimation::for_human`].
    ///
    /// The first call for a clip and a body shape reads the clip from the package and adapts it.
    /// Later calls use a cache of the most recent clips. Do not call this for each frame.
    pub fn adapted_clip(
        &self,
        human: &crate::HumanInspection,
        clip: &AssetId,
    ) -> HumanResult<Arc<AdaptedClip>> {
        let rig =
            human.generated.rig.as_ref().ok_or_else(|| {
                HumanError::new(ErrorCode::HumanRig, "/rig", "the human has no rig")
            })?;
        {
            let mut cache = self
                .inner
                .clips
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let hit = cache
                .entries
                .keys()
                .find(|key| {
                    key.id == *clip
                        && key.rig == rig.signature
                        && key.adapter == ANIMATION_ADAPTER_VERSION
                })
                .cloned();
            if let Some(hit) = hit.and_then(|key| cache.get(&key)) {
                return Ok(hit);
            }
        }
        let package = self
            .inner
            .packages
            .iter()
            .find(|package| package.catalog.animations.contains_key(clip))
            .ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    "/pose/animation/asset",
                    "no selected package has this animation",
                )
                .with_asset(clip)
            })?;
        let source = (|| {
            let variant = package.load_ual_rig(package.clip_variant(clip)?)?;
            let imported = package.load_clip_with_rig(clip, &variant)?;
            Ok((
                human_assets::generate::rig_profile(package)?,
                human_assets::generate::source_clip(&variant, imported)?,
            ))
        })()
        .map_err(human_error)?;
        self.adapted(&source.0, rig, &source.1)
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
        let (pose, expression, clip) =
            human_assets::generate::pose_data(&owned, &recipe, &cached.base)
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
        resolved.pose = pose.map(Arc::new);
        resolved.expression = expression.map(Arc::new);
        resolved.clip = clip.map(Arc::new);
        let generated = generate(&resolved)?;
        let animation = match (generated.rig.as_ref(), resolved.clip.as_deref()) {
            (Some(rig), Some(clip)) => {
                let profile = &resolved
                    .rig
                    .as_ref()
                    .ok_or_else(|| {
                        HumanError::new(
                            ErrorCode::HumanRig,
                            "/rig",
                            "source profile is absent while adapting a clip",
                        )
                    })?
                    .profile;
                Some(self.adapted(profile, rig, clip)?)
            }
            _ => None,
        };
        let playback = resolved
            .recipe
            .recipe()
            .pose
            .animation
            .as_ref()
            .map(|selected| {
                // The contract accepts times and speeds that `f32` cannot hold.
                // Limit the start time to the clip before the conversion.
                let time = match animation.as_deref() {
                    Some(clip) => human_core::animation::clip_time(
                        selected.time_seconds,
                        clip.duration,
                        selected.looping,
                    ),
                    None => selected.time_seconds as f32,
                };
                human_core::animation::ClipPlayback::new(
                    time,
                    selected.speed.min(f64::from(f32::MAX)) as f32,
                    selected.looping,
                    false,
                    selected.root_motion,
                )
            });
        #[cfg(feature = "render")]
        let surfaces = crate::surfaces::prepare(
            &human_assets::export::Materials {
                packages: &owned,
                human: &resolved,
                skins: Some(&self.inner.skins),
                threads: human_assets::export::paint_threads(),
            },
            &generated,
            skinning,
        )?;
        let visible_min_y = visible_body_minimum_y(
            &generated.logical_positions,
            &cached.base.visible_body_vertices,
            &cached.assets.ranges,
        )?;
        #[cfg(feature = "tinynedo")]
        let config = resolved.recipe.recipe();
        Ok(BuiltBody {
            #[cfg(feature = "tinynedo")]
            physics: config.physics,
            #[cfg(feature = "tinynedo")]
            hair_profile: crate::cloth::HairKind::resolve(config),
            #[cfg(feature = "tinynedo")]
            profile: crate::cloth::Profile {
                firmness: config.body.breast_firmness as f32,
                eligible: config.model.as_str() == "human.core/models/hm08"
                    && config.geometry.proxy.is_none()
                    && config.body.age >= 0.5
                    && config
                        .packages
                        .iter()
                        .any(|p| p.id.as_str() == "human.core" && p.revision == "hm08-v1"),
            },
            #[cfg(feature = "tinynedo")]
            cloth_profile: resolved.recipe.recipe().packages.iter().any(|p| {
                p.id.as_str() == "human.wardrobe"
                    && p.revision.as_str() == crate::cloth::WARDROBE_REVISION
            }),
            generated,
            visible_min_y,
            skinning,
            animation,
            playback,
            #[cfg(feature = "render")]
            surfaces,
            outfit: resolved.outfit.expect("resolved fitting assets"),
        })
    }

    fn adapted(
        &self,
        profile: &human_core::rig::Ual1Profile,
        rig: &human_core::rig::FittedRig,
        clip: &human_core::animation::SourceClip,
    ) -> HumanResult<Arc<AdaptedClip>> {
        let key = ClipKey {
            id: clip.id.clone(),
            source: clip.source_digest,
            rig: rig.signature,
            adapter: ANIMATION_ADAPTER_VERSION,
        };
        {
            let mut cache = self
                .inner
                .clips
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if let Some(hit) = cache.get(&key) {
                return Ok(hit);
            }
        }
        let adapted = Arc::new(adapt_clip(profile, clip, rig)?);
        if adapted.adapter_version != ANIMATION_ADAPTER_VERSION
            || adapted.rig_signature != rig.signature
        {
            return Err(HumanError::new(
                ErrorCode::HumanRig,
                "/pose/animation",
                "adapted clip identity differs from its cache key",
            ));
        }
        let mut cache = self
            .inner
            .clips
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.insert(key, Arc::clone(&adapted));
        Ok(adapted)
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
    #[cfg(feature = "tinynedo")]
    pub cloth_profile: bool,
    #[cfg(feature = "tinynedo")]
    pub profile: crate::cloth::Profile,
    #[cfg(feature = "tinynedo")]
    pub physics: human_core::recipe::Physics,
    #[cfg(feature = "tinynedo")]
    pub hair_profile: Option<crate::cloth::HairKind>,
    pub generated: GeneratedHuman,
    pub visible_min_y: f32,
    pub skinning: Option<Skinning>,
    pub animation: Option<Arc<AdaptedClip>>,
    pub playback: Option<human_core::animation::ClipPlayback>,
    pub outfit: Arc<human_core::attachment::OutfitAssets>,
    #[cfg(feature = "render")]
    pub surfaces: Vec<crate::surfaces::PreparedSurface>,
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

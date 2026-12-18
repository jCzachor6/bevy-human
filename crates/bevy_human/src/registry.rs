//! Host-selected packages. The plugin does not scan source folders.
use bevy::prelude::Resource;
use human_assets::{
    AssetError, PackageLimits, ValidatedPackage, body_assets,
    package::{ClipIdentity, merge_catalogs},
};
use human_core::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    animation::{ANIMATION_ADAPTER_VERSION, AdaptedClip, adapt_clip},
    build::{GeneratedHuman, ResolvedHuman, generate},
    deform::visible_body_minimum_y,
    geometry::BaseModel,
    recipe::{PackagePin, Skinning, ValidatedRecipe},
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
    /// The source file digest of the source rig of each clip namespace of a package, by the
    /// content digest of the package. A package of this digest never changes, so an entry
    /// never goes stale. It keeps a cache hit of a clip free of any read of the package.
    sources: Arc<Mutex<BTreeMap<(ContentDigest, &'static str), ContentDigest>>>,
    /// The painted skins of the most recent humans.
    #[cfg(feature = "render")]
    skins: Arc<human_face::skin::SkinCache>,
}

/// The default memory for kept painted skins: four skins of five images of 16 MiB (the
/// colour, the normal directions and three packed material maps).
#[cfg(feature = "render")]
const SKIN_CACHE_BYTES: usize = 320 * 1024 * 1024;

/// Everything that the adapted clip depends on. A key changes when the output can change.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ClipKey {
    id: AssetId,
    /// The digest of the source file of the clip. Two revisions made from the same file
    /// have the same one, so it never names a revision alone.
    source: ContentDigest,
    /// The digest of the stored bytes of the clip and of the rig that decodes them.
    payload: ContentDigest,
    /// The digest of the stored source rigs that give the rest profile for the adaptation.
    profile: ContentDigest,
    /// The signature of the fitted rig: the body, the bones and the source profile file.
    rig: ContentDigest,
    adapter: u32,
}

impl ClipKey {
    fn new(
        id: &AssetId,
        identity: ClipIdentity,
        profile: ContentDigest,
        rig: ContentDigest,
    ) -> Self {
        Self {
            id: id.clone(),
            source: identity.source,
            payload: identity.payload,
            profile,
            rig,
            adapter: ANIMATION_ADAPTER_VERSION,
        }
    }
}

/// The packages that give a clip, and the cache key of its adaptation.
struct ClipSelection {
    /// The package that has the clip.
    package: Arc<ValidatedPackage>,
    /// The package that has the rig of the human and so the source rest profile.
    rig_package: Arc<ValidatedPackage>,
    /// The source rig of the clip, if the selection had to read it for the key.
    variant: Option<human_assets::data::UalRig>,
    key: ClipKey,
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
                sources: Arc::new(Mutex::new(BTreeMap::new())),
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

    /// Adapt one clip to the fitted rig of a ready human. Give the result to
    /// [`crate::HumanAnimation::set_clip`] or [`crate::HumanAnimation::for_human`].
    ///
    /// The clip comes from the package revision that the recipe of the human pins, never from
    /// another revision of the registry that has the same clip id. A clip that no pinned
    /// package has is an error ([`ErrorCode::HumanMissingAsset`]), and so is a pinned revision
    /// that the registry does not hold ([`ErrorCode::HumanPackageRevision`]).
    ///
    /// The cache key has the clip id, the digest of the source file of the clip, the digest of
    /// the stored clip bytes, the digest of the stored source rigs, the signature of the fitted
    /// rig and the version of the adapter. Two revisions with the same clip id and the same
    /// source file keep their own result when their stored bytes differ.
    ///
    /// The first call for a clip and a body shape reads the clip from the package and adapts it.
    /// Later calls use a cache of the most recent clips and read nothing from the packages.
    /// Do not call this for each frame.
    pub fn adapted_clip(
        &self,
        human: &crate::HumanInspection,
        clip: &AssetId,
    ) -> HumanResult<Arc<AdaptedClip>> {
        let rig =
            human.generated.rig.as_ref().ok_or_else(|| {
                HumanError::new(ErrorCode::HumanRig, "/rig", "the human has no rig")
            })?;
        let pinned = self.pinned(&human.packages)?;
        let selection = self.clip_selection(&pinned, rig, clip)?;
        if let Some(hit) = self.cached_clip(&selection.key) {
            return Ok(hit);
        }
        let package = &selection.package;
        let source = (|| {
            let variant = match selection.variant {
                Some(variant) => variant,
                None => package.load_ual_rig(package.clip_variant(clip)?)?,
            };
            let imported = package.load_clip_with_rig(clip, &variant)?;
            Ok((
                human_assets::generate::rig_profile(&selection.rig_package)?,
                human_assets::generate::source_clip(&variant, imported)?,
            ))
        })()
        .map_err(human_error)?;
        self.adapted(selection.key, &source.0, rig, &source.1)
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
                let key = self.clip_selection(&selected, rig, &clip.id)?.key;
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
                Some(self.adapted(key, profile, rig, clip)?)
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
        let mut landmarks = generated
            .rig
            .as_ref()
            .map(|rig| rig.landmarks())
            .unwrap_or_default();
        landmarks.eye_anchors =
            human_core::face::eye_anchors(&cached.base, &generated.logical_positions);
        let dimensions = human_core::deform::body_dimensions(
            &generated.logical_positions,
            &cached.base.visible_body_vertices,
            &cached.assets.ranges,
            &landmarks,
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
            dimensions,
            skinning,
            animation,
            playback,
            #[cfg(feature = "render")]
            surfaces,
            packages: resolved.recipe.recipe().packages.as_slice().into(),
            outfit: resolved.outfit.expect("resolved fitting assets"),
        })
    }

    /// Find the clip and the rig of a human among its pinned packages and build the cache key.
    /// A clip id names its package, so at most one pinned package has it. The first key of a
    /// clip namespace of a package reads its source rig; later keys read nothing.
    fn clip_selection(
        &self,
        pinned: &[Arc<ValidatedPackage>],
        rig: &human_core::rig::FittedRig,
        clip: &AssetId,
    ) -> HumanResult<ClipSelection> {
        let missing = |context: &str, message: &str, asset: &AssetId| {
            HumanError::new(ErrorCode::HumanMissingAsset, context, message).with_asset(asset)
        };
        let package = pinned
            .iter()
            .find(|package| package.catalog.animations.contains_key(clip))
            .ok_or_else(|| {
                missing(
                    "/pose/animation/asset",
                    "no pinned package has this animation",
                    clip,
                )
            })?;
        let rig_package = pinned
            .iter()
            .find(|package| package.catalog.rigs.contains_key(&rig.id))
            .ok_or_else(|| missing("/rig/asset", "no pinned package has the rig", &rig.id))?;
        let (namespace, payload) = package.clip_payload(clip).map_err(human_error)?;
        let profile = rig_package.profile_digest().map_err(human_error)?;
        let memo = (package.manifest.content_digest, namespace);
        let known = self
            .inner
            .sources
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&memo)
            .copied();
        let (source, variant) = match known {
            Some(source) => (source, None),
            None => {
                let variant = package.load_ual_rig(namespace).map_err(human_error)?;
                let source = variant.source_digest;
                self.inner
                    .sources
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .insert(memo, source);
                (source, Some(variant))
            }
        };
        let identity = ClipIdentity { source, payload };
        Ok(ClipSelection {
            package: Arc::clone(package),
            rig_package: Arc::clone(rig_package),
            variant,
            key: ClipKey::new(clip, identity, profile, rig.signature),
        })
    }

    fn cached_clip(&self, key: &ClipKey) -> Option<Arc<AdaptedClip>> {
        self.inner
            .clips
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(key)
    }

    fn adapted(
        &self,
        key: ClipKey,
        profile: &human_core::rig::Ual1Profile,
        rig: &human_core::rig::FittedRig,
        clip: &human_core::animation::SourceClip,
    ) -> HumanResult<Arc<AdaptedClip>> {
        if let Some(hit) = self.cached_clip(&key) {
            return Ok(hit);
        }
        if key.id != clip.id || key.source != clip.source_digest || key.rig != rig.signature {
            return Err(HumanError::new(
                ErrorCode::HumanRig,
                "/pose/animation",
                "source clip identity differs from its cache key",
            ));
        }
        let adapted = Arc::new(adapt_clip(profile, clip, rig)?);
        if adapted.adapter_version != key.adapter || adapted.rig_signature != key.rig {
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
        self.pinned(&recipe.recipe().packages)
    }

    /// The registry package of each pin. A revision that the registry lacks is an error.
    fn pinned(&self, pins: &[PackagePin]) -> HumanResult<Vec<Arc<ValidatedPackage>>> {
        pins.iter()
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
    /// The size of the fitted body without clothes.
    pub dimensions: human_core::deform::BodyDimensions,
    pub skinning: Option<Skinning>,
    pub animation: Option<Arc<AdaptedClip>>,
    pub playback: Option<human_core::animation::ClipPlayback>,
    pub outfit: Arc<human_core::attachment::OutfitAssets>,
    /// The package pins of the recipe that gave this body.
    pub packages: Arc<[PackagePin]>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(byte: u8) -> ContentDigest {
        ContentDigest([byte; 32])
    }

    fn key(source: u8, payload: u8, profile: u8, rig: u8) -> ClipKey {
        ClipKey::new(
            &"ual.core/animations/in_place/Walk_Loop".parse().unwrap(),
            ClipIdentity {
                source: digest(source),
                payload: digest(payload),
            },
            digest(profile),
            digest(rig),
        )
    }

    #[test]
    fn a_key_changes_with_each_input_of_the_adaptation() {
        let base = key(1, 2, 3, 4);
        assert_eq!(base, key(1, 2, 3, 4));
        // Two revisions imported from the same source file differ in their stored bytes only.
        assert_ne!(base, key(1, 9, 3, 4));
        assert_ne!(base, key(9, 2, 3, 4));
        assert_ne!(base, key(1, 2, 9, 4));
        assert_ne!(base, key(1, 2, 3, 9));
        let mut other = base.clone();
        other.adapter += 1;
        assert_ne!(base, other);
        let mut other = base.clone();
        other.id = "ual.core/animations/in_place/Idle_Loop".parse().unwrap();
        assert_ne!(base, other);
    }

    #[test]
    fn the_cache_keeps_the_clips_of_two_revisions_of_one_source_file() {
        let clip = |name: &str| {
            Arc::new(AdaptedClip {
                id: "ual.core/animations/in_place/Walk_Loop".parse().unwrap(),
                source_name: name.into(),
                variant: human_core::animation::ClipVariant::InPlace,
                source_digest: digest(1),
                rig_signature: digest(4),
                adapter_version: ANIMATION_ADAPTER_VERSION,
                duration: 1.0,
                times: Vec::new(),
                samples: Vec::new(),
                rest_root: human_core::rig::LocalTransform::default(),
            })
        };
        let (first, second) = (clip("first"), clip("second"));
        let mut cache = ClipCache::new(4);
        cache.insert(key(1, 2, 3, 4), Arc::clone(&first));
        cache.insert(key(1, 9, 3, 4), Arc::clone(&second));
        assert!(Arc::ptr_eq(&cache.get(&key(1, 2, 3, 4)).unwrap(), &first));
        assert!(Arc::ptr_eq(&cache.get(&key(1, 9, 3, 4)).unwrap(), &second));
        assert!(cache.get(&key(1, 2, 9, 4)).is_none());
    }
}

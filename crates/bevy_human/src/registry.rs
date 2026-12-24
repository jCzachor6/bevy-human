//! Host-selected packages. The plugin does not scan source folders.
use crate::{HumanStage, cache::Cache};
use bevy::prelude::Resource;
use human_assets::{
    AssetError, PackageLimits, PackageSource, ValidatedPackage,
    generate::BodyTopology,
    package::{ClipIdentity, merge_catalogs},
};
use human_core::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult,
    animation::{ANIMATION_ADAPTER_VERSION, AdaptedClip, adapt_clip},
    attachment::AttachmentDefinition,
    build::{ProductKeys, ResolvedHuman},
    catalog::HumanCatalog,
    deform::visible_body_minimum_y,
    geometry::BaseModel,
    recipe::{PackagePin, Skinning, ValidatedRecipe},
    rig::RigAssets,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the stages of a build took on its worker. A product that an earlier build left in a
/// cache takes no time. The game layer adds the time of the detail level that it shows first.
#[derive(bevy::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HumanBuildTimes {
    /// Reading the packages: the body, the garments, the rig and the clip.
    pub data: Duration,
    /// The shape of the body, the garments, the face parts and the hair, and the rig.
    pub shape: Duration,
    /// Painting the images, and decoding those of the packages.
    pub paint: Duration,
    /// The smaller levels of the images, and their compression.
    pub blocks: Duration,
    /// The meshes for the renderer.
    pub meshes: Duration,
}

impl HumanBuildTimes {
    /// All stages with their names.
    pub fn stages(&self) -> [(&'static str, Duration); 5] {
        [
            ("data", self.data),
            ("shape", self.shape),
            ("paint", self.paint),
            ("blocks", self.blocks),
            ("meshes", self.meshes),
        ]
    }

    #[cfg(feature = "render")]
    pub(crate) fn add(&mut self, other: &Self) {
        self.data += other.data;
        self.shape += other.shape;
        self.paint += other.paint;
        self.blocks += other.blocks;
        self.meshes += other.meshes;
    }
}

/// Add the time of some work to a stage.
pub(crate) fn timed<T>(stage: &mut Duration, work: impl FnOnce() -> T) -> T {
    let begin = Instant::now();
    let result = work();
    *stage += begin.elapsed();
    result
}

struct CachedModel {
    package: Arc<ValidatedPackage>,
    base: Arc<BaseModel>,
    topology: BodyTopology,
    assets: Mutex<Option<Arc<human_core::deform::BodyAssets>>>,
}

impl CachedModel {
    /// Defer target decoding until generation is actually needed.
    fn for_generation(&self) -> HumanResult<Arc<human_core::deform::BodyAssets>> {
        let mut slot = self.assets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(assets) = &*slot {
            return Ok(assets.clone());
        }
        let targets = self.package.targets_of(&self.base).map_err(human_error)?;
        let assets = Arc::new(
            self.topology
                .clone()
                .with_targets(&targets)
                .map_err(human_error)?,
        );
        *slot = Some(assets.clone());
        Ok(assets)
    }
}

#[derive(Clone)]
struct Prebuilt {
    source: PackageSource,
    path: String,
    limits: PackageLimits,
}

impl Prebuilt {
    fn load(
        &self,
        resolved: &ResolvedHuman,
        topology: &BodyTopology,
    ) -> human_assets::AssetResult<human_assets::generate::Assembled> {
        let bytes = self.source.read(&self.path, self.limits.file_bytes)?;
        human_assets::codec::baked::decode_prebuilt(&bytes, &self.limits, resolved, topology)
    }
}

// The geometry key omits paint. A registered bake must also pass its own
// dependency checks, even when an actor with different paint is already live.
type VariantKey = (ContentDigest, Option<ContentDigest>, HumanStage);

/// The packages of a set of pins, with their catalogs in one.
struct Selection {
    packages: Vec<ValidatedPackage>,
    catalog: Arc<HumanCatalog>,
}

/// An asset of a package.
type AssetKey = (AssetId, ContentDigest);

/// What builds read from the packages. Every human with the same garments, rig or pins shares it.
#[derive(Clone)]
struct Reads {
    selections: Arc<Cache<Vec<ContentDigest>, Selection>>,
    garments: Arc<Cache<(AssetKey, ContentDigest), AttachmentDefinition>>,
    /// The rig and its package, and the package of the model.
    rigs: Arc<Cache<(AssetKey, ContentDigest), RigAssets>>,
}

impl Reads {
    fn new(count: usize) -> Self {
        Self {
            selections: Arc::new(Cache::new(count)),
            // The clothes of some different outfits.
            garments: Arc::new(Cache::new(count * 8)),
            rigs: Arc::new(Cache::new(count)),
        }
    }

    fn selection(&self, packages: &[Arc<ValidatedPackage>]) -> HumanResult<Arc<Selection>> {
        let digests = packages
            .iter()
            .map(|package| package.manifest.content_digest);
        self.selections.get_or_build(digests.collect(), || {
            let packages = packages.iter().map(|package| (**package).clone());
            let packages = packages.collect::<Vec<_>>();
            let catalog = Arc::new(merge_catalogs(&packages).map_err(human_error)?);
            Ok(Selection { packages, catalog })
        })
    }

    /// The garments and the proxy of a recipe that its packages have. Several threads read them.
    fn garments(
        &self,
        packages: &[ValidatedPackage],
        recipe: &ValidatedRecipe,
        model: &BaseModel,
    ) -> HumanResult<Vec<Arc<AttachmentDefinition>>> {
        let recipe = recipe.recipe();
        let worn = recipe.attachments.iter().filter(|part| part.enabled);
        let worn = worn.map(|part| &part.asset).chain(&recipe.geometry.proxy);
        let found = worn.filter_map(|id| {
            let has = |package: &&ValidatedPackage| {
                let catalog = &package.catalog;
                catalog.attachments.contains_key(id) || catalog.proxies.contains_key(id)
            };
            Some((id, packages.iter().find(has)?))
        });
        let found = found.collect::<Vec<_>>();
        let read = |(id, package): &(&AssetId, &ValidatedPackage)| {
            let key = ((*id).clone(), package.manifest.content_digest);
            self.garments.get_or_build((key, model.digest), || {
                human_assets::generate::garment(package, id, model).map_err(human_error)
            })
        };
        each(&found, read)
    }

    fn rig(
        &self,
        packages: &[ValidatedPackage],
        recipe: &ValidatedRecipe,
        model: &BaseModel,
    ) -> HumanResult<Option<Arc<RigAssets>>> {
        let read = || human_assets::generate::rig_assets(packages, recipe, model);
        let owner = |has: &dyn Fn(&HumanCatalog) -> bool| {
            let package = packages.iter().find(|package| has(&package.catalog))?;
            Some(package.manifest.content_digest)
        };
        let rig = recipe.recipe().rig.as_ref().map(|rig| &rig.asset);
        let Some((rig, own, body)) = rig.and_then(|rig| {
            let own = owner(&|catalog| catalog.rigs.contains_key(rig))?;
            let body = owner(&|catalog| catalog.models.contains_key(&model.id))?;
            Some((rig, own, body))
        }) else {
            return Ok(read().map_err(human_error)?.map(Arc::new));
        };
        let missing = || HumanError::new(ErrorCode::HumanRig, "/rig", "the package has no rig");
        let rigs = &self.rigs;
        let rig = rigs.get_or_build(((rig.clone(), own), body), || {
            read().map_err(human_error)?.ok_or_else(missing)
        })?;
        Ok(Some(rig))
    }
}

impl Reads {
    /// Read the rig that most humans have.
    fn usual_rig(&self, packages: &[Arc<ValidatedPackage>], model: &CachedModel) {
        let id: AssetId = human_core::profile::ual1::RIG
            .parse()
            .expect("the name of the rig is valid");
        let owner = packages.iter();
        let owner = owner.filter(|package| package.catalog.rigs.contains_key(&id));
        for package in owner {
            let digest = package.manifest.content_digest;
            let key = ((id.clone(), digest), model.package.manifest.content_digest);
            let _ = self.rigs.get_or_build(key, || {
                human_assets::generate::read_rig(package, &id, &model.package, &model.base)
                    .map_err(human_error)
            });
        }
    }
}

/// Work on each item, on as many threads as the skin uses. The results have the order of the
/// items.
pub(crate) fn each<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(&T) -> HumanResult<R> + Sync,
) -> HumanResult<Vec<R>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = Mutex::new(items.iter().map(|_| None).collect::<Vec<_>>());
    let run = || {
        loop {
            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                break;
            };
            let result = work(item);
            results.lock().unwrap_or_else(|e| e.into_inner())[index] = Some(result);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..human_assets::export::paint_threads().min(items.len()) {
            // A platform without threads does all of it on this one.
            let _ = std::thread::Builder::new().spawn_scoped(scope, run);
        }
        run();
    });
    let results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    let results = results.into_iter();
    results
        .map(|result| result.expect("each item has a result"))
        .collect()
}

#[derive(Clone)]
struct RegistryInner {
    reads: Reads,
    prebuilt: BTreeMap<ContentDigest, Prebuilt>,
    packages: Vec<Arc<ValidatedPackage>>,
    cache: Arc<Cache<(AssetId, ContentDigest), CachedModel>>,
    variants: Arc<Cache<VariantKey, Variant>>,
    // A neutral recipe has no pose product. Share its units only if an
    // actor subsequently opts in to automatic face motion.
    face_units: Arc<Cache<(AssetId, ContentDigest), human_core::animation::PoseLibrary>>,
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
/// colour, the normal directions and three packed material maps), or two whose fine colour
/// takes 64 MiB.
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
    source: Option<human_assets::data::UalRig>,
    key: ClipKey,
}

#[derive(Default)]
struct ClipCache {
    entries: BTreeMap<ClipKey, Arc<AdaptedClip>>,
    live: BTreeMap<ClipKey, std::sync::Weak<AdaptedClip>>,
    order: VecDeque<ClipKey>,
    limit: usize,
}

impl ClipCache {
    fn new(limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            live: BTreeMap::new(),
            order: VecDeque::new(),
            limit,
        }
    }
    fn get(&mut self, key: &ClipKey) -> Option<Arc<AdaptedClip>> {
        let value = self.live.get(key)?.upgrade()?;
        if !self.entries.contains_key(key) {
            self.insert(key.clone(), value.clone());
            return Some(value);
        }
        self.order.retain(|candidate| candidate != key);
        self.order.push_back(key.clone());
        Some(value)
    }
    fn insert(&mut self, key: ClipKey, value: Arc<AdaptedClip>) {
        self.live.retain(|_, weak| weak.strong_count() > 0);
        self.live.insert(key.clone(), Arc::downgrade(&value));
        if self.entries.insert(key.clone(), value).is_some() {
            self.order.retain(|candidate| candidate != &key);
        }
        self.order.push_back(key);
        while self.order.len() > self.limit {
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
    pub(crate) fn same_source(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner.variants, &other.inner.variants)
    }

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
        if !root.is_dir() {
            return Err(failure(format!(
                "package folder {} is not there",
                root.display()
            )));
        }
        let source = PackageSource::disk(root).map_err(human_error)?;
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
                    let relative = manifest
                        .strip_prefix(root)
                        .map_err(|_| failure("manifest outside package root".into()))?
                        .to_str()
                        .ok_or_else(|| failure("invalid package path".into()))?;
                    found.push(relative.replace(std::path::MAIN_SEPARATOR, "/"));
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
        Self::from_source(&source, found, &PackageLimits::default())
    }

    /// Select manifest paths in a shipped archive, virtual file system or explicit disk root.
    pub fn from_source(
        source: &PackageSource,
        manifests: impl IntoIterator<Item = impl AsRef<str>>,
        limits: &PackageLimits,
    ) -> HumanResult<Self> {
        Self::collect_packages(
            manifests
                .into_iter()
                .map(|path| ValidatedPackage::open_from(source, path.as_ref(), limits)),
        )
    }

    /// Select only the packages that a recipe pins, without directory discovery.
    pub fn for_recipe(
        source: &PackageSource,
        recipe: &ValidatedRecipe,
        limits: &PackageLimits,
    ) -> HumanResult<Self> {
        let packages = human_assets::package::packages_from_source(source, recipe, limits)
            .map_err(human_error)?;
        Self::collect_packages(packages.into_iter().map(Ok))
    }

    pub fn from_manifests<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> HumanResult<Self> {
        Self::collect_packages(
            paths
                .into_iter()
                .map(|path| ValidatedPackage::open(path.as_ref(), &PackageLimits::default())),
        )
    }

    fn collect_packages(
        input: impl IntoIterator<Item = human_assets::AssetResult<ValidatedPackage>>,
    ) -> HumanResult<Self> {
        let mut packages = Vec::new();
        for package in input {
            let package = package.map_err(human_error)?;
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
                reads: Reads::new(4),
                prebuilt: BTreeMap::new(),
                packages: packages.into_iter().map(Arc::new).collect(),
                cache: Arc::new(Cache::new(4)),
                variants: Arc::new(Cache::new(8)),
                face_units: Arc::new(Cache::new(4)),
                clips: Arc::new(Mutex::new(ClipCache::new(32))),
                sources: Arc::new(Mutex::new(BTreeMap::new())),
                #[cfg(feature = "render")]
                skins: Arc::new(human_face::skin::SkinCache::new(SKIN_CACHE_BYTES)),
            },
        })
    }

    /// Prepare what every human needs on a thread of its own: the body with its targets, the usual
    /// rig, the units of the face and the layout of the painted skin, and then `more`. A build that
    /// comes earlier waits for it and reads nothing twice. A fault shows in the build that needs
    /// the data.
    pub(crate) fn read_ahead(&self, more: impl FnOnce() + Send + 'static) {
        let registry = self.clone();
        let read = move || {
            let packages = &registry.inner.packages;
            let models = packages.iter().flat_map(|package| {
                let models = package.catalog.models.keys();
                models.map(move |id| (package, id))
            });
            for (package, id) in models {
                let Ok(model) = registry.cached(package, id) else {
                    continue;
                };
                std::thread::scope(|scope| {
                    let _ = std::thread::Builder::new()
                        .spawn_scoped(scope, || registry.inner.reads.usual_rig(packages, &model));
                    let _ = model.for_generation();
                });
                for package in packages {
                    for id in package.catalog.pose_sets.keys() {
                        let _ = registry.face_units(package, id);
                    }
                }
                // A simple human needs no layout, so it comes last.
                let _ = human_core::skin::layout(&model.base);
            }
            more();
        };
        let thread = std::thread::Builder::new().name("human packages".into());
        // A platform without threads reads it with the first human.
        let _ = thread.spawn(read);
    }

    /// Register a runtime bake for this recipe. The worker checks dependencies
    /// on a cache miss. An absent, corrupt or stale file falls back to the
    /// pinned source build and records the reason in HumanDiagnostics.
    pub fn with_prebuilt(
        mut self,
        recipe: &ValidatedRecipe,
        source: PackageSource,
        path: impl Into<String>,
        limits: &PackageLimits,
    ) -> HumanResult<Self> {
        let path = path.into();
        human_assets::path::relative_path(&path).map_err(human_error)?;
        limits.validate().map_err(human_error)?;
        self.selected(recipe)?;
        let key = prebuilt_key(recipe)?;
        self.inner.prebuilt.insert(
            key,
            Prebuilt {
                source,
                path,
                limits: limits.clone(),
            },
        );
        self.inner.variants = Arc::new(self.inner.variants.empty());
        Ok(self)
    }

    /// Keep up to this many recent rest builds and source models. Zero releases
    /// each entry as soon as the last actor or worker releases it.
    pub fn with_variant_limit(mut self, count: usize) -> Self {
        self.inner.variants = Arc::new(Cache::new(count));
        self.inner.cache = Arc::new(Cache::new(count));
        self.inner.reads = Reads::new(count);
        self
    }

    /// Keep up to this many recent adapted clips. Live playback holds its own reference.
    pub fn with_clip_limit(mut self, count: usize) -> Self {
        self.inner.clips = Arc::new(Mutex::new(ClipCache::new(count)));
        self
    }

    /// Keep at most this number of bytes of painted skins. A painted skin has 80 MiB, or 128 MiB
    /// with the fine colour that every human but an NPC gets.
    /// The plugin keeps the skins of the most recent humans, so a human that is built
    /// again for new clothes or a new pose is not painted again. The default is 320 MiB.
    /// With 0 the registry keeps no raw skin after painting. The render cache can still reuse the uploaded maps.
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
        if !rig.profile().ual_clips {
            return Err(HumanError::new(
                ErrorCode::HumanUnsupportedFeature,
                "/rig",
                "no UAL clip adapter for this rig",
            )
            .with_asset(&rig.id));
        }
        let pinned = self.pinned(&human.packages)?;
        let selection = self.clip_selection(&pinned, rig, clip)?;
        if let Some(hit) = self.cached_clip(&selection.key) {
            return Ok(hit);
        }
        let package = &selection.package;
        let source = (|| {
            let rig = match selection.source {
                Some(rig) => rig,
                None => rig_owner(package, &selection.rig_package)
                    .load_ual_rig(package.clip_variant(clip)?)?,
            };
            let imported = package.load_clip_with_rig(clip, &rig)?;
            Ok((
                human_assets::generate::rig_profile(&selection.rig_package)?,
                human_assets::generate::source_clip(&rig, imported)?,
            ))
        })()
        .map_err(human_error)?;
        self.adapted(selection.key, &source.0, rig, &source.1)
    }

    /// Full text of the notice files in the packages pinned by this recipe.
    pub fn notices(
        &self,
        recipe: &ValidatedRecipe,
    ) -> HumanResult<Vec<human_core::export::ExportNotice>> {
        let selected = self.selected(recipe)?;
        human_assets::export::notices_from(selected.iter().map(Arc::as_ref)).map_err(human_error)
    }

    /// Exact identities in deterministic order for saves and prebuilt dependencies.
    pub fn source_locks(
        &self,
        recipe: &ValidatedRecipe,
    ) -> HumanResult<Vec<human_core::export::SourceLock>> {
        let mut locks: Vec<_> = self
            .selected(recipe)?
            .into_iter()
            .map(|package| {
                let m = &package.manifest;
                human_core::export::SourceLock {
                    package: m.id.clone(),
                    revision: m.revision.clone(),
                    digest: m.content_digest,
                }
            })
            .collect();
        locks.sort_by(|a, b| a.package.cmp(&b.package));
        Ok(locks)
    }

    pub(crate) fn build(
        &self,
        recipe: ValidatedRecipe,
        stage: HumanStage,
        cancelled: &std::sync::atomic::AtomicBool,
        #[cfg(feature = "render")] render: &crate::surfaces::RenderCache,
    ) -> HumanResult<BuiltBody> {
        check_cancelled(cancelled)?;
        let mut times = HumanBuildTimes::default();
        // The capabilities of human_assets carry the identity of the hair generator.
        let capabilities = human_assets::generate::capabilities();
        recipe.check_capabilities(&capabilities)?;
        let selected = self.selected(&recipe)?;
        let selection = timed(&mut times.data, || self.inner.reads.selection(&selected))?;
        let Selection { packages, catalog } = &*selection;
        recipe.validate_catalog(catalog, &capabilities)?;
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
        let cached = timed(&mut times.data, || self.cached(owner, &model_id))?;
        let skinning = recipe.recipe().rig.as_ref().map(|rig| rig.skinning);
        let mut resolved =
            ResolvedHuman::new(recipe, catalog.clone(), cached.base.clone(), &capabilities)?;
        let keys = resolved.product_keys()?;
        check_cancelled(cancelled)?;
        let prebuilt = if self.inner.prebuilt.is_empty() {
            None
        } else {
            self.inner
                .prebuilt
                .get_key_value(&prebuilt_key(&resolved.recipe)?)
        };
        // A human whose images are all there needs no simple form.
        #[cfg(feature = "render")]
        let stage = if stage != HumanStage::Complete {
            let worn = self
                .inner
                .reads
                .garments(packages, &resolved.recipe, &cached.base)?;
            let materials = self.materials(packages, &resolved, render);
            match crate::surfaces::at_hand(&materials, &worn, &keys, render) {
                true => HumanStage::Complete,
                false => stage,
            }
        } else {
            stage
        };
        // A bake has the hair already, and so has a variant that is here.
        let mut variant_key = (
            keys.variant,
            prebuilt.map(|(key, _)| *key),
            HumanStage::Complete,
        );
        if stage != HumanStage::Complete
            && prebuilt.is_none()
            && !keys.hair.is_empty()
            && !self.inner.variants.contains(&variant_key)
        {
            variant_key.2 = stage;
        }
        let bald = variant_key.2 != HumanStage::Complete;
        // The shape of the hair needs the tiles of its fibers.
        #[cfg(all(feature = "render", feature = "ips"))]
        if let Some(disk) = render.disk.as_ref().filter(|_| !bald) {
            timed(&mut times.data, || {
                let hairs = keys.hair.keys();
                let mut hairs = hairs.filter_map(|kind| resolved.recipe.hair_of(*kind));
                hairs.try_for_each(|spec| crate::surfaces::recall(disk, &spec))
            })?;
        }
        let variant = self.inner.variants.get_or_build(variant_key, || {
            let previous = self.inner.variants.best(|old| {
                let prior = &old.products.keys;
                (
                    keys.hair
                        .iter()
                        .filter(|(kind, key)| prior.hair.get(kind) == Some(key))
                        .count(),
                    prior.coverage == keys.coverage,
                    prior.rig == keys.rig,
                    prior.body == keys.body,
                    keys.fits
                        .iter()
                        .filter(|(id, key)| prior.fits.get(id) == Some(key))
                        .count(),
                    prior.face == keys.face,
                    prior.pose == keys.pose,
                    prior.clip == keys.clip,
                )
            });
            build_variant(
                &mut resolved,
                packages,
                &self.inner.reads,
                &cached,
                &keys,
                previous.as_deref(),
                prebuilt.map(|(_, bake)| bake),
                bald,
                &mut times,
            )
        })?;
        check_cancelled(cancelled)?;
        let generated = &variant.products.generated;
        let animation = match (generated.rig.as_ref(), generated.clip.as_deref()) {
            (Some(rig), Some(clip)) => {
                let selection = self.clip_selection(&selected, rig, &clip.id)?;
                if let Some(hit) = self.cached_clip(&selection.key) {
                    Some(hit)
                } else if let Some(source) = &variant.rig {
                    Some(self.adapted(selection.key, &source.profile, rig, clip)?)
                } else {
                    let profile = human_assets::generate::rig_profile(&selection.rig_package)
                        .map_err(human_error)?;
                    Some(self.adapted(selection.key, &profile, rig, clip)?)
                }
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
        let surfaces = {
            let materials = self.materials(packages, &resolved, render);
            let prepare = match stage {
                HumanStage::Simple => crate::surfaces::simple::prepare,
                HumanStage::Complete => crate::surfaces::prepare,
            };
            prepare(&materials, &variant.products, skinning, render, cancelled)?
        };
        #[cfg(feature = "cloth-motion")]
        let moves = resolved.recipe.recipe().physics.cloth.enabled;
        #[cfg(feature = "cloth-motion")]
        let surfaces = {
            let mut surfaces = surfaces;
            if moves && stage == HumanStage::Complete && !surfaces.has_source() {
                surfaces.fit_cloth(&variant, skinning, render);
            }
            surfaces
        };
        #[cfg(feature = "render")]
        times.add(&surfaces.times);
        Ok(BuiltBody {
            variant,
            stage,
            times,
            skinning,
            animation,
            playback,
            #[cfg(feature = "render")]
            surfaces,
            #[cfg(feature = "cloth-motion")]
            moves,
            sources: self.source_locks(&resolved.recipe)?.into(),
            packages: resolved.recipe.recipe().packages.as_slice().into(),
        })
    }

    #[cfg(feature = "render")]
    fn materials<'a>(
        &'a self,
        packages: &'a [ValidatedPackage],
        human: &'a ResolvedHuman,
        render: &crate::surfaces::RenderCache,
    ) -> human_assets::export::Materials<'a> {
        human_assets::export::Materials {
            packages,
            human,
            skins: Some(&self.inner.skins),
            fine_skin: render.fine_skin,
            threads: human_assets::export::paint_threads(),
        }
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
        let (source, rig_data) = match known {
            Some(source) => (source, None),
            None => {
                let rig_data = rig_owner(package, rig_package)
                    .load_ual_rig(namespace)
                    .map_err(human_error)?;
                let source = rig_data.source_digest;
                self.inner
                    .sources
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .insert(memo, source);
                (source, Some(rig_data))
            }
        };
        let identity = ClipIdentity { source, payload };
        Ok(ClipSelection {
            package: Arc::clone(package),
            rig_package: Arc::clone(rig_package),
            source: rig_data,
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
        if let Some(hit) = cache.get(&key) {
            return Ok(hit);
        }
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

    pub(crate) fn neutral_face(
        &self,
        recipe: &human_core::HumanRecipe,
        rig: &human_core::rig::FittedRig,
        positions: &[human_core::Vec3],
    ) -> HumanResult<Option<human_core::animation::FaceLayer>> {
        let pins = self.pinned(&recipe.packages)?;
        let Some((owner, model)) = pins
            .iter()
            .find_map(|p| p.catalog.models.get(&recipe.model).map(|model| (p, model)))
        else {
            return Ok(None);
        };
        for package in &pins {
            for (id, entry) in &package.catalog.pose_sets {
                if entry.rig != rig.id || !entry.models.contains(&model.digest) {
                    continue;
                }
                let units = self.face_units(package, id)?;
                units.validate(rig)?;
                let mut layer = human_core::animation::FaceLayer::new(
                    rig,
                    units.face.clone(),
                    BTreeMap::new(),
                )?;
                let cached = self.cached(owner, &recipe.model)?;
                layer.fit_eyelids(rig, &cached.base, positions);
                return Ok(Some(layer));
            }
        }
        Ok(None)
    }

    fn face_units(
        &self,
        package: &ValidatedPackage,
        id: &AssetId,
    ) -> HumanResult<Arc<human_core::animation::PoseLibrary>> {
        let key = (id.clone(), package.manifest.content_digest);
        self.inner.face_units.get_or_build(key, || {
            let set = package.load_pose_set(id).map_err(human_error)?;
            human_assets::generate::convert_pose_set(set).map_err(human_error)
        })
    }

    fn cached(
        &self,
        package: &Arc<ValidatedPackage>,
        id: &AssetId,
    ) -> HumanResult<Arc<CachedModel>> {
        self.inner
            .cache
            .get_or_build((id.clone(), package.manifest.content_digest), || {
                let imported = package.load_model(id).map_err(human_error)?;
                Ok(CachedModel {
                    topology: BodyTopology::from_model(&imported).map_err(human_error)?,
                    base: Arc::new(imported.base),
                    package: package.clone(),
                    assets: Mutex::default(),
                })
            })
    }
}

/// The package with the source rig of a clip: a package of clips alone uses the rig of the
/// human.
fn rig_owner<'a>(clip: &'a ValidatedPackage, rig: &'a ValidatedPackage) -> &'a ValidatedPackage {
    if clip.has_source_rigs() { clip } else { rig }
}

/// Products shared by actors whose initial pose and rest build match. Playback,
/// physics and the editable material factors are outside this snapshot.
pub(crate) struct Variant {
    pub source: crate::HumanBuildSource,
    pub rebuild_reason: Option<String>,
    pub products: human_assets::generate::Assembled,
    rig: Option<Arc<human_core::rig::RigAssets>>,
    pub inverse_binds: Arc<Vec<human_core::Mat4>>,
    pub visible_min_y: f32,
    pub dimensions: human_core::deform::BodyDimensions,
    pub position_digest: ContentDigest,
    pub skin_stats: crate::HumanSkinning,
    pub outfit: Arc<human_core::attachment::OutfitAssets>,
    /// What the arms keep out of: the body with the clothes of this variant.
    pub outline: Option<Arc<human_core::outline::Outline>>,
}

fn prebuilt_key(recipe: &ValidatedRecipe) -> HumanResult<ContentDigest> {
    let mut r = recipe.recipe().clone();
    r.id.clear();
    r.metadata.clear();
    r.physics = Default::default();
    // A file has no motion. The same bake serves still and moving hair.
    if let Some(hair) = &mut r.hair {
        hair.motion = false;
    }
    if let Some(beard) = &mut r.beard {
        beard.motion = false;
    }
    Ok(ContentDigest::of(
        r.validate()?.canonical_json()?.as_bytes(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_variant(
    resolved: &mut ResolvedHuman,
    packages: &[ValidatedPackage],
    reads: &Reads,
    cached: &CachedModel,
    keys: &ProductKeys,
    previous: Option<&Variant>,
    prebuilt: Option<&Prebuilt>,
    bald: bool,
    times: &mut HumanBuildTimes,
) -> HumanResult<Variant> {
    let begin = Instant::now();
    let recipe = &resolved.recipe;
    let skinning = recipe.recipe().rig.as_ref().map(|rig| rig.skinning);
    let same_rig = previous.filter(|old| old.products.keys.rig == keys.rig);
    let same_coverage = same_rig.filter(|old| old.products.keys.coverage == keys.coverage);
    let outfit = match same_coverage {
        Some(old) => old.outfit.clone(),
        None => {
            let worn = reads.garments(packages, recipe, &cached.base)?;
            let known = |id: &AssetId| worn.iter().find(|of| of.id == *id).map(|of| &**of);
            let outfit = human_assets::generate::outfit_assets_reusing(
                packages,
                recipe,
                &cached.base,
                known,
            );
            Arc::new(outfit.map_err(human_error)?)
        }
    };
    resolved.outfit = Some(outfit.clone());
    let pose = &recipe.recipe().pose;
    if (prebuilt.is_some() || same_rig.is_none_or(|old| old.products.keys.pose != keys.pose))
        && (!pose.body_units.is_empty() || !pose.face_units.is_empty() || pose.expression.is_some())
    {
        resolved.pose = human_assets::generate::pose_library(packages, recipe, &cached.base)
            .map_err(human_error)?
            .map(Arc::new);
        resolved.expression = human_assets::generate::pose_expression(packages, recipe)
            .map_err(human_error)?
            .map(Arc::new);
    }
    resolved.clip = match previous.filter(|old| old.products.keys.clip == keys.clip) {
        Some(old) => old.products.generated.clip.clone(),
        None => human_assets::generate::clip_source(packages, recipe)
            .map_err(human_error)?
            .map(Arc::new),
    };
    use crate::HumanBuildSource;
    let (products, source, rebuild_reason) = match prebuilt
        .map(|p| p.load(resolved, &cached.topology))
    {
        Some(Ok(products)) => {
            times.data += begin.elapsed();
            (products, HumanBuildSource::Prebuilt, None)
        }
        rejected => {
            resolved.body = Some(cached.for_generation()?);
            resolved.rig = match same_rig {
                Some(old) => old.rig.clone(),
                None => reads.rig(packages, recipe, &cached.base)?,
            };
            times.data += begin.elapsed();
            let products = timed(&mut times.shape, || {
                let previous = previous.map(|old| &old.products);
                if bald {
                    human_assets::generate::assemble_bald(resolved, previous)
                } else {
                    human_assets::generate::assemble(resolved, previous)
                }
            })?;
            match rejected {
                Some(Err(error)) => (products, HumanBuildSource::Rebuilt, Some(error.to_string())),
                _ => (products, HumanBuildSource::Generated, None),
            }
        }
    };
    let generated = &products.generated;
    let (visible_min_y, dimensions, position_digest, inverse_binds) = match same_rig {
        Some(old) => (
            old.visible_min_y,
            old.dimensions,
            old.position_digest,
            old.inverse_binds.clone(),
        ),
        None => {
            let positions = &generated.logical_positions;
            let visible = &cached.base.visible_body_vertices;
            let ranges = &cached.topology.ranges;
            let mut landmarks = generated
                .rig
                .as_ref()
                .map(|rig| rig.landmarks())
                .unwrap_or_default();
            landmarks.eye_anchors = human_core::face::eye_anchors(&cached.base, positions);
            (
                visible_body_minimum_y(positions, visible, ranges)?,
                human_core::deform::body_dimensions(positions, visible, ranges, &landmarks)?,
                human_core::deform::logical_position_digest(positions),
                Arc::new(
                    generated
                        .rig
                        .as_ref()
                        .map(|rig| rig.inverse_binds.clone())
                        .unwrap_or_default(),
                ),
            )
        }
    };
    let skin_stats = match same_coverage.filter(|old| {
        old.products.keys.face == keys.face
            && old.products.keys.hair == keys.hair
            && old.products.hair.len() == products.hair.len()
            && old.skin_stats.mode == skinning
    }) {
        Some(old) => old.skin_stats.clone(),
        None => crate::lifecycle::skin_statistics(generated, skinning)?,
    };
    let outline = match same_coverage {
        Some(old) => old.outline.clone(),
        None => human_core::outline::Outline::of(generated).map(Arc::new),
    };
    Ok(Variant {
        source,
        rebuild_reason,
        products,
        outline,
        rig: resolved.rig.clone(),
        inverse_binds,
        visible_min_y,
        dimensions,
        position_digest,
        skin_stats,
        outfit,
    })
}

#[derive(Clone)]
pub(crate) struct BuiltBody {
    pub variant: Arc<Variant>,
    pub stage: HumanStage,
    pub times: HumanBuildTimes,
    pub skinning: Option<Skinning>,
    pub animation: Option<Arc<AdaptedClip>>,
    pub playback: Option<human_core::animation::ClipPlayback>,
    /// The package pins of the recipe that gave this body.
    pub sources: Arc<[human_core::export::SourceLock]>,
    pub packages: Arc<[PackagePin]>,
    #[cfg(feature = "render")]
    pub surfaces: crate::surfaces::Prepared,
    /// The recipe asks for moving garments.
    #[cfg(feature = "cloth-motion")]
    pub moves: bool,
}

/// A decoder already running finishes its current product. Abandoned jobs stop
/// at the next boundary. Results are discarded by the queue without a host error.
pub(crate) fn check_cancelled(cancelled: &std::sync::atomic::AtomicBool) -> HumanResult<()> {
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(HumanError::new(
            ErrorCode::HumanInfrastructure,
            "",
            "build cancelled",
        ));
    }
    Ok(())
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
                holds: Vec::new(),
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

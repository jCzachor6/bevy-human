use crate::{
    ToolError, ToolResult,
    ports::{
        ClipSource, HumanResolver, MaterialSource, PackageCatalog, PackageSource, PreparedHuman,
        RecipeReader,
    },
    reports::PackageReport,
};
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    export::{Materials, ResolvedMaterial, garment, notices, resolve_material},
    generate::{outfit_assets, pose_data, rig_assets, source_clip},
    package::{merge_catalogs, packages_for_recipe},
};
use human_core::{
    AssetId, HumanRecipe, RecipeLimits, ValidatedRecipe,
    animation::{ClipVariant, SourceClip},
    build::ResolvedHuman,
    catalog::HumanCatalog,
    export::{ExportMesh, ExportNotice},
    recipe::Surface,
};
use std::{io::Read, path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalRecipeReader;

impl RecipeReader for LocalRecipeReader {
    fn read(&self, path: &Path) -> ToolResult<ValidatedRecipe> {
        Ok(HumanRecipe::from_json(&self.read_text(path)?)?)
    }

    fn read_text(&self, path: &Path) -> ToolResult<String> {
        // One byte more than the limit, so the validator reports an oversized file.
        let limit = RecipeLimits::default().bytes;
        let mut text = String::new();
        std::fs::File::open(path)?
            .take((limit + 1) as u64)
            .read_to_string(&mut text)?;
        Ok(text)
    }
}

#[derive(Clone, Debug, Default)]
pub struct LocalPackages {
    pub(super) limits: PackageLimits,
}

impl LocalPackages {
    pub fn new(limits: PackageLimits) -> Self {
        Self { limits }
    }
}

pub(super) fn package_report(package: &ValidatedPackage) -> PackageReport {
    PackageReport {
        id: package.manifest.id.clone(),
        revision: package.manifest.revision.clone(),
        assets: package.manifest.assets.len(),
        payloads: package.manifest.payloads.len(),
        content_digest: package.manifest.content_digest,
    }
}

impl PackageSource for LocalPackages {
    fn validate_package(&self, manifest: &Path) -> ToolResult<PackageReport> {
        Ok(package_report(&ValidatedPackage::open(
            manifest,
            &self.limits,
        )?))
    }

    fn catalog(&self, manifest: &Path) -> ToolResult<HumanCatalog> {
        Ok(ValidatedPackage::open(manifest, &self.limits)?.catalog)
    }

    fn recipe_catalog(&self, root: &Path, recipe: &ValidatedRecipe) -> ToolResult<PackageCatalog> {
        let packages = packages_for_recipe(root, recipe, &self.limits)?;
        Ok(PackageCatalog {
            catalog: merge_catalogs(&packages)?,
            packages: packages.len(),
        })
    }
}

impl crate::ports::ModelSource for LocalPackages {
    fn base_model(&self, manifest: &Path) -> ToolResult<human_core::geometry::BaseModel> {
        let package = ValidatedPackage::open(manifest, &self.limits)?;
        let mut models = package.catalog.models.keys();
        match (models.next(), models.next()) {
            (Some(id), None) => Ok(package.load_model(id)?.base),
            _ => Err(human_assets::AssetError::data(
                manifest.display(),
                "the package does not hold one model",
            )
            .into()),
        }
    }
}

impl HumanResolver for LocalPackages {
    type Clips = LocalClips;

    fn resolve(
        &self,
        recipe: ValidatedRecipe,
        root: &Path,
    ) -> ToolResult<PreparedHuman<LocalClips>> {
        let packages = packages_for_recipe(root, &recipe, &self.limits)?;
        let catalog = merge_catalogs(&packages)?;
        let model_id = &recipe.recipe().model;
        let owner = packages
            .iter()
            .find(|package| package.catalog.models.contains_key(model_id))
            .ok_or(ToolError::MissingModel)?;
        let imported = owner.load_model(model_id)?;
        let targets = owner.load_targets(model_id)?;
        let body = body_assets(&imported, &targets)?;
        let outfit = outfit_assets(&packages, &recipe, &imported.base)?;
        let rig = rig_assets(&packages, &recipe, &imported.base)?;
        let (pose, expression, clip) = pose_data(&packages, &recipe, &imported.base)?;
        let mut human = ResolvedHuman::with_body(
            recipe,
            Arc::new(catalog),
            Arc::new(imported.base),
            body,
            &human_assets::generate::capabilities(),
        )?;
        human.outfit = Some(Arc::new(outfit));
        human.rig = rig.map(Arc::new);
        human.pose = pose.map(Arc::new);
        human.expression = expression.map(Arc::new);
        human.clip = clip.map(Arc::new);
        Ok(PreparedHuman {
            human,
            clips: LocalClips { packages },
        })
    }
}

/// Owns the checked package session. Each variant decodes its source rig once.
pub struct LocalClips {
    packages: Vec<ValidatedPackage>,
}

impl ClipSource for LocalClips {
    fn clips(
        &self,
        variant: ClipVariant,
    ) -> ToolResult<Box<dyn Iterator<Item = ToolResult<SourceClip>> + '_>> {
        let ual = self
            .packages
            .iter()
            .find(|package| package.manifest.id.as_str() == "ual.core")
            .ok_or(ToolError::MissingUal)?;
        let rig = ual.load_ual_rig(variant.as_str())?;
        let prefix = format!("ual.core/animations/{}/", variant.as_str());
        let ids = ual
            .catalog
            .animations
            .keys()
            .filter(move |id| id.as_str().starts_with(&prefix));
        Ok(Box::new(ids.map(move |id| {
            let clip = ual.load_clip_with_rig(id, &rig)?;
            Ok(source_clip(&rig, clip)?)
        })))
    }

    fn clip(&self, id: &AssetId) -> ToolResult<SourceClip> {
        let package = self
            .packages
            .iter()
            .find(|package| package.catalog.animations.contains_key(id))
            .ok_or_else(|| ToolError::MissingClip(id.clone()))?;
        let rig = package.load_ual_rig(package.clip_variant(id)?)?;
        Ok(source_clip(&rig, package.load_clip_with_rig(id, &rig)?)?)
    }
}

impl MaterialSource for LocalClips {
    fn material(
        &self,
        human: &human_core::build::ResolvedHuman,
        mesh: &mut ExportMesh,
        surface: Option<&Surface>,
    ) -> ToolResult<ResolvedMaterial> {
        let materials = Materials::new(&self.packages, human);
        let material = resolve_material(&materials, &mesh.material, surface)?;
        Ok(garment::plain(&materials, mesh, material)?)
    }

    fn notices(&self) -> ToolResult<Vec<ExportNotice>> {
        Ok(notices(&self.packages)?)
    }
}

//! Replaceable data boundaries. No terminal, Bevy, or source-format details.
use crate::{
    ToolResult,
    reports::{ImportReport, PackageReport},
    requests::{ImportRequest, MhmRequest},
};
use human_assets::{export::ResolvedMaterial, source::mhm::MhmConversion};
use human_core::{
    AssetId, ValidatedRecipe,
    animation::{ClipVariant, SourceClip},
    build::ResolvedHuman,
    catalog::HumanCatalog,
    export::ExportNotice,
    recipe::Surface,
};
use std::path::Path;

pub trait RecipeReader {
    fn read(&self, path: &Path) -> ToolResult<ValidatedRecipe>;
    /// The text of a recipe file, bounded by the contract byte limit and not validated.
    /// A recipe of an earlier release is read with this function.
    fn read_text(&self, path: &Path) -> ToolResult<String>;
}

pub struct PackageCatalog {
    pub catalog: HumanCatalog,
    pub packages: usize,
}

pub trait PackageSource {
    fn validate_package(&self, manifest: &Path) -> ToolResult<PackageReport>;
    fn catalog(&self, manifest: &Path) -> ToolResult<HumanCatalog>;
    fn recipe_catalog(&self, root: &Path, recipe: &ValidatedRecipe) -> ToolResult<PackageCatalog>;
}

/// A prepared session retains its selected packages for lazy clip and material reads.
pub struct PreparedHuman<C> {
    pub human: ResolvedHuman,
    pub clips: C,
}

pub trait HumanResolver {
    type Clips: ClipSource + MaterialSource;

    fn resolve(
        &self,
        recipe: ValidatedRecipe,
        package_root: &Path,
    ) -> ToolResult<PreparedHuman<Self::Clips>>;
}

/// Read clips one at a time. Do not retain the complete decoded animation library.
pub trait ClipSource {
    fn clips(
        &self,
        variant: ClipVariant,
    ) -> ToolResult<Box<dyn Iterator<Item = ToolResult<SourceClip>> + '_>>;

    /// Read one clip by its catalog ID.
    fn clip(&self, id: &AssetId) -> ToolResult<SourceClip> {
        for variant in [ClipVariant::InPlace, ClipVariant::RootMotion] {
            for clip in self.clips(variant)? {
                let clip = clip?;
                if &clip.id == id {
                    return Ok(clip);
                }
            }
        }
        Err(crate::ToolError::MissingClip(id.clone()))
    }
}

/// Surface data and notices of the selected packages, for build outputs.
pub trait MaterialSource {
    /// Only the body material receives the recipe `surface` values.
    /// The material of a face part and the painted skin are painted from the recipe
    /// of `human`.
    fn material(
        &self,
        human: &ResolvedHuman,
        id: &AssetId,
        surface: Option<&Surface>,
    ) -> ToolResult<ResolvedMaterial>;
    fn notices(&self) -> ToolResult<Vec<ExportNotice>>;
}

/// The base model of one package, for tools that look at its geometry.
pub trait ModelSource {
    /// The package must hold one model.
    fn base_model(&self, manifest: &Path) -> ToolResult<human_core::geometry::BaseModel>;
}

pub trait PackageImporter {
    fn import(&self, request: &ImportRequest) -> ToolResult<ImportReport>;
}

pub trait ModelFileConverter {
    fn convert(&self, request: &MhmRequest) -> ToolResult<MhmConversion>;
}

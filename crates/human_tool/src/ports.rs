//! Replaceable data boundaries. No terminal, Bevy, or source-format details.
use crate::{
    ToolResult,
    reports::{ImportReport, PackageReport},
    requests::ImportRequest,
};
use human_core::{
    ValidatedRecipe,
    animation::{ClipVariant, SourceClip},
    build::ResolvedHuman,
    catalog::HumanCatalog,
};
use std::path::Path;

pub trait RecipeReader {
    fn read(&self, path: &Path) -> ToolResult<ValidatedRecipe>;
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

/// A prepared session retains its selected packages for lazy clip reads.
pub struct PreparedHuman<C> {
    pub human: ResolvedHuman,
    pub clips: C,
}

pub trait HumanResolver {
    type Clips: ClipSource;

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
}

pub trait PackageImporter {
    fn import(&self, request: &ImportRequest) -> ToolResult<ImportReport>;
}

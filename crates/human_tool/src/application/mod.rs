//! Use cases return data and never read files or write to a terminal directly.
mod animation;
mod clothing;
mod conversion;
mod export;
mod generation;
mod measure;
mod recipes;
mod skin;

pub use animation::animation_suite;
pub use clothing::export_reference;
pub use conversion::{check_schema_release, convert_recipe};
pub use export::{bake, export_glb};
pub use generation::generate;
pub use measure::measure;
pub use recipes::{canonical, schema, validate};
pub use skin::skin_guide;

use crate::{
    ToolResult,
    ports::{HumanResolver, PackageImporter, PackageSource, PreparedHuman, RecipeReader},
    reports::{ImportReport, PackageReport},
    requests::{BuildRequest, ImportRequest},
};
use human_assets::generate::{assemble, capabilities};
use human_core::{
    build::{GeneratedHuman, ResolvedHuman},
    catalog::HumanCatalog,
};
use std::{path::Path, sync::Arc};

pub fn import(
    request: &ImportRequest,
    importer: &impl PackageImporter,
) -> ToolResult<ImportReport> {
    importer.import(request)
}

pub fn validate_package(
    manifest: &Path,
    packages: &impl PackageSource,
) -> ToolResult<PackageReport> {
    packages.validate_package(manifest)
}

pub fn catalog(manifest: &Path, packages: &impl PackageSource) -> ToolResult<HumanCatalog> {
    packages.catalog(manifest)
}

fn prepare<H: HumanResolver>(
    request: &BuildRequest,
    recipes: &impl RecipeReader,
    resolver: &H,
) -> ToolResult<PreparedHuman<H::Clips>> {
    let recipe = recipes.read(&request.recipe)?;
    recipe.check_capabilities(&capabilities())?;
    resolver.resolve(recipe, &request.package_root)
}

/// Build a prepared human as the package registry builds it.
fn generate_human(human: &ResolvedHuman) -> ToolResult<GeneratedHuman> {
    Ok(Arc::unwrap_or_clone(assemble(human, None)?.core.generated))
}

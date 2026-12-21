use crate::{
    ToolResult,
    ports::{PackageSource, RecipeReader},
    reports::ValidationReport,
    requests::ValidateRequest,
};
use human_assets::generate::capabilities;
use human_core::{Capabilities, HumanRecipe};
use std::path::Path;

pub fn validate(
    request: &ValidateRequest,
    recipes: &impl RecipeReader,
    packages: &impl PackageSource,
) -> ToolResult<ValidationReport> {
    let checked = recipes.read(&request.recipe)?;
    let resolved_packages = if let Some(root) = &request.package_root {
        let selected = packages.recipe_catalog(root, &checked)?;
        let capabilities = if request.contract_only {
            Capabilities {
                body_controls: true,
                modifiers: true,
                materials: true,
                attachments: true,
                proxy: true,
                rig: true,
                pose: true,
                animation: true,
                gpu_joint_limit: Some(usize::MAX),
                ..capabilities()
            }
        } else {
            capabilities()
        };
        checked.validate_catalog(&selected.catalog, &capabilities)?;
        Some(selected.packages)
    } else {
        if !request.contract_only {
            checked.check_capabilities(&capabilities())?;
        }
        None
    };
    Ok(ValidationReport {
        recipe: request.recipe.clone(),
        resolved_packages,
    })
}

pub fn canonical(recipe: &Path, recipes: &impl RecipeReader) -> ToolResult<String> {
    Ok(recipes.read(recipe)?.canonical_json()?)
}

pub fn schema() -> schemars::Schema {
    HumanRecipe::schema()
}

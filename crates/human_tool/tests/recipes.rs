//! Every recipe in `assets/humans` opens, as `human_tool validate` opens it. So no example keeps a
//! field that the reader does not know any more.
use human_tool::{
    adapters::{LocalPackages, LocalRecipeReader},
    application,
    requests::ValidateRequest,
};
use std::path::{Path, PathBuf};

/// All recipes of the repository. The files in `bodies` are parts of a recipe, and a test of
/// `human_core` reads them.
fn recipes() -> Vec<PathBuf> {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/humans")];
    let mut recipes = Vec::new();
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("bodies") {
                    folders.push(path);
                }
            } else if path.extension().is_some_and(|end| end == "json") {
                recipes.push(path);
            }
        }
    }
    recipes.sort();
    recipes
}

/// Validate every recipe, and tell all that fail at once.
fn check(package_root: Option<PathBuf>) {
    let recipes = recipes();
    assert!(recipes.len() > 50, "only {} recipes", recipes.len());
    let errors = recipes.into_iter().filter_map(|recipe| {
        let request = ValidateRequest {
            recipe,
            contract_only: false,
            package_root: package_root.clone(),
        };
        let report = application::validate(&request, &LocalRecipeReader, &LocalPackages::default());
        Some(format!("{}: {}", request.recipe.display(), report.err()?))
    });
    let errors = errors.collect::<Vec<_>>();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn every_recipe_of_the_repository_opens() {
    check(None);
}

#[test]
#[ignore = "requires imported native packages; set HUMAN_TEST_PACKAGE_ROOT"]
fn every_recipe_of_the_repository_finds_its_assets() {
    let root = std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT");
    check(Some(root.into()));
}

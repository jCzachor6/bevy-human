//! The game carries its recipe. Only the package folder comes from disk.
use bevy_human::prelude::*;
use std::path::PathBuf;

pub fn walker() -> Result<(HumanRecipe, HumanPackageRegistry), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let root = args
        .next()
        .map_or_else(|| PathBuf::from("assets/packs"), PathBuf::from);
    if args.next().is_some() {
        return Err("Supply only the path to the packs folder.".into());
    }
    let recipe = HumanRecipe::from_json(include_str!("walker.human.json"))?;
    let registry = HumanPackageRegistry::for_recipe(
        &PackageSource::disk(root)?,
        &recipe,
        &PackageLimits::default(),
    )?;
    Ok((recipe.into_recipe(), registry))
}

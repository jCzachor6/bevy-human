use bevy::{
    asset::{AssetLoader, LoadContext, io::Reader},
    prelude::*,
    reflect::TypePath,
};
use human_core::{
    HumanError, HumanRecipe,
    recipe::{RecipeLimits, ValidatedRecipe},
};

#[derive(Asset, TypePath, Debug)]
pub struct HumanRecipeAsset(pub ValidatedRecipe);

#[derive(Default, TypePath)]
pub struct HumanRecipeLoader;

#[derive(Debug, thiserror::Error)]
pub enum RecipeLoadError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Recipe(#[from] HumanError),
}

impl AssetLoader for HumanRecipeLoader {
    type Asset = HumanRecipeAsset;
    type Settings = ();
    type Error = RecipeLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        _: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        use futures_lite::AsyncReadExt;
        let limits = RecipeLimits::default();
        let mut bytes = Vec::new();
        reader
            .take((limits.bytes + 1) as u64)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() > limits.bytes {
            return Err(HumanError::new(
                human_core::ErrorCode::HumanResourceLimit,
                "",
                "recipe byte limit exceeded",
            )
            .into());
        }
        let text = std::str::from_utf8(&bytes).map_err(|error| {
            HumanError::new(
                human_core::ErrorCode::HumanSyntax,
                "",
                format!("recipe must be UTF-8: {error}"),
            )
        })?;
        Ok(HumanRecipeAsset(HumanRecipe::from_json(text)?))
    }

    fn extensions(&self) -> &[&str] {
        &["human.json"]
    }
}

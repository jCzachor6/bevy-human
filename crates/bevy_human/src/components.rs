use crate::HumanRecipeAsset;
use bevy::prelude::*;
use human_core::{HumanError, HumanRecipe};

#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub enum HumanRequest {
    Asset(Handle<HumanRecipeAsset>),
    Recipe(Box<HumanRecipe>),
}

impl HumanRequest {
    pub fn from_asset(asset: Handle<HumanRecipeAsset>) -> Self {
        Self::Asset(asset)
    }
    pub fn from_recipe(recipe: HumanRecipe) -> Self {
        Self::Recipe(Box::new(recipe))
    }
}

#[derive(Component, Clone, Debug)]
pub enum HumanBuildState {
    Pending,
    Loading,
    Building,
    Ready,
    Failed(HumanError),
}

#[derive(Message, Clone, Debug)]
pub struct HumanFailed {
    pub entity: Entity,
    pub error: HumanError,
    pub previous_generation_active: bool,
}

/// Emitted after a generation is installed and can be drawn.
#[derive(Message, Clone, Copy, Debug)]
pub struct HumanReady {
    pub entity: Entity,
    pub generation: u64,
}

/// The generation currently shown on a root. It stays in place while a newer build runs or fails.
#[derive(Component, Clone, Debug)]
pub struct HumanActive {
    pub generation: u64,
    pub build_key: human_core::ContentDigest,
    pub logical_vertices: usize,
    pub render_vertices: usize,
    pub triangles: usize,
    pub rest_bounds: human_core::geometry::Bounds,
    pub visible_min_y: f32,
    pub position_digest: human_core::ContentDigest,
}

/// Marks every entity the plugin creates for one human root.
#[derive(Component, Clone, Copy, Debug)]
pub struct HumanOwned {
    pub root: Entity,
    pub generation: u64,
}

/// Role of an instance-owned surface.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum HumanPart {
    Body,
    Attachment(human_core::AssetId),
}

/// Immutable rest data for inspection and later rig fitting. Helpers are not production surfaces.
#[derive(Component, Clone, Debug)]
pub struct HumanInspection {
    pub generated: std::sync::Arc<human_core::build::GeneratedHuman>,
    pub outfit: std::sync::Arc<human_core::attachment::OutfitAssets>,
}

/// Errors for the latest request. `in_flight` counts builds that have not been committed or discarded.
#[derive(Component, Clone, Debug, Default)]
pub struct HumanDiagnostics {
    pub errors: Vec<HumanError>,
    pub warnings: Vec<String>,
    pub generation: u64,
    pub in_flight: usize,
}

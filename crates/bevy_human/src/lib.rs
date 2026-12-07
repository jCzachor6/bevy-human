//! Bevy integration: typed recipe loading and generated human instances.
pub mod assets;
pub mod components;
mod lifecycle;
mod registry;
#[cfg(feature = "render")]
mod skin;
#[cfg(feature = "render")]
mod surfaces;

pub use assets::HumanRecipeAsset;
use bevy::{asset::AssetApp, prelude::*};
pub use components::*;
pub use human_assets::PackageManifest;
pub use human_core;
pub use human_core::{HumanError, HumanRecipe};
pub use lifecycle::HumanSet;
pub use registry::HumanPackageRegistry;

#[derive(Default)]
pub struct HumanPlugin;

impl Plugin for HumanPlugin {
    fn build(&self, app: &mut App) {
        assert!(
            app.world().contains_resource::<AssetServer>(),
            "HUMAN_INFRASTRUCTURE: install Bevy AssetPlugin before HumanPlugin"
        );
        app.init_asset::<HumanRecipeAsset>()
            .init_asset_loader::<assets::HumanRecipeLoader>()
            .add_message::<HumanFailed>()
            .add_message::<HumanReady>()
            .init_resource::<lifecycle::BuildJobs>()
            .configure_sets(Update, HumanSet::Collect.before(HumanSet::Commit))
            .add_systems(
                Update,
                (
                    lifecycle::collect.in_set(HumanSet::Collect),
                    lifecycle::commit.in_set(HumanSet::Commit),
                ),
            );
        #[cfg(feature = "render")]
        {
            if app.world().get_resource::<Assets<Mesh>>().is_none() {
                app.init_asset::<Mesh>();
            }
            if app
                .world()
                .get_resource::<Assets<StandardMaterial>>()
                .is_none()
            {
                app.init_asset::<StandardMaterial>();
            }
            if app.world().get_resource::<Assets<Image>>().is_none() {
                app.init_asset::<Image>();
            }
            if app
                .world()
                .get_resource::<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>()
                .is_none()
            {
                app.init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>();
            }
            app.add_systems(
                PostUpdate,
                skin::update_cpu_skins.after(bevy::transform::TransformSystems::Propagate),
            );
        }
    }
}

pub mod prelude {
    pub use crate::{
        HumanActive, HumanBuildState, HumanCpuSkin, HumanDiagnostics, HumanFailed, HumanInspection,
        HumanJoint, HumanOwned, HumanPackageRegistry, HumanPart, HumanPlugin, HumanReady,
        HumanRecipeAsset, HumanRequest, HumanSet, HumanSkeleton, HumanSkinning,
    };
    pub use human_core::{HumanError, HumanRecipe, recipe::ValidatedRecipe};
}

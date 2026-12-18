#![doc = include_str!("../README.md")]
pub mod assets;
#[cfg(feature = "tinynedo")]
mod cloth;
pub mod components;
#[cfg(feature = "tinynedo")]
pub use cloth::{
    HumanCloth, HumanClothPlugin, HumanClothStatus, HumanHair, HumanHairPlugin, HumanHairStatus,
    HumanHairWind, HumanSimulationSettings, HumanSoftBody, HumanSoftBodyPlugin,
    HumanSoftBodyStatus,
};
mod dimensions;
mod game;
mod lifecycle;
mod playback;
mod registry;
#[cfg(feature = "render")]
mod skin;
mod sockets;
#[cfg(feature = "render")]
mod surfaces;

pub use assets::HumanRecipeAsset;
use bevy::{asset::AssetApp, prelude::*};
pub use components::*;
pub use dimensions::{HumanDimensions, HumanDimensionsOverride, HumanFittedDimensions};
pub use game::{
    COURSE_MIN_SPEED, CROSSFADE_SECONDS, DEFAULT_FADE_IN, DEFAULT_FADE_OUT, DEFAULT_RUN_SPEED,
    DEFAULT_SPRINT_SPEED, DEFAULT_WALK_SPEED, Gaits, HumanAction, HumanActionCancel,
    HumanActionClips, HumanActionMarker, HumanActionMask, HumanActionPlaying, HumanActionProblem,
    HumanActionProblemKind, HumanActionSet, HumanActions, HumanAnimationEvent,
    HumanAnimationEventKind, HumanCharacter, HumanCharacterKind, HumanClock, HumanClockMode,
    HumanFacing, HumanFoot, HumanGameDriven, HumanGamePlugin, HumanGameSet, HumanLocomotion,
    HumanMotion, HumanMotionClip, HumanMotionClips, HumanMotionPlayback, HumanMotionProblem,
    HumanMotionProblemKind, HumanMotionSet, HumanMotionSettings, HumanMotionState,
    HumanPlayInstance, JUMP_MIN_SPEED, LAND_MOVING_MIN, LocomotionInput, LocomotionMachine,
    LocomotionRole, OneShots,
};
pub use human_assets::PackageManifest;
pub use human_core;
pub use human_core::{HumanError, HumanRecipe, rig::JointRole};
/// The painter of the eyes, eyelashes and eyebrows. A game that does not use the
/// `ips` feature gives its own painter with `human_face::set_painter`.
pub use human_face;
pub use lifecycle::HumanSet;
pub use registry::HumanPackageRegistry;

/// Post-update ordering for native animation and facial layers.
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum HumanPlaybackSet {
    Animation,
    Face,
    /// Places the items with a [`HumanSocket`]. It runs after `Face` and before the transforms
    /// propagate. Order a correction of a joint before it to let the item follow the joint.
    Sockets,
}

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
            )
            .configure_sets(
                PostUpdate,
                (
                    HumanPlaybackSet::Animation,
                    HumanPlaybackSet::Face,
                    HumanPlaybackSet::Sockets,
                )
                    .chain()
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(PostUpdate, dimensions::refresh)
            .add_systems(
                PostUpdate,
                (
                    playback::update_animations.in_set(HumanPlaybackSet::Animation),
                    playback::update_faces.in_set(HumanPlaybackSet::Face),
                    sockets::place_sockets.in_set(HumanPlaybackSet::Sockets),
                )
                    .chain()
                    .before(bevy::transform::TransformSystems::Propagate),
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
            )
            .add_systems(
                PostUpdate,
                lifecycle::apply_hidden_parts
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            );
        }
    }
}

pub mod prelude {
    pub use crate::{
        HumanAction, HumanActionCancel, HumanActionClips, HumanActionMask, HumanActionSet,
        HumanActions, HumanActive, HumanAnimation, HumanAnimationEvent, HumanAnimationEventKind,
        HumanBuildState, HumanCharacter, HumanCharacterKind, HumanClock, HumanClockMode,
        HumanCpuSkin, HumanDiagnostics, HumanDimensions, HumanDimensionsOverride, HumanFacialPose,
        HumanFacing, HumanFailed, HumanFittedDimensions, HumanFoot, HumanGameDriven,
        HumanGamePlugin, HumanGameSet, HumanHiddenParts, HumanInspection, HumanJoint,
        HumanJointRoles, HumanLocomotion, HumanMotion, HumanMotionClip, HumanMotionClips,
        HumanMotionPlayback, HumanMotionSet, HumanMotionSettings, HumanMotionState, HumanOwned,
        HumanPackageRegistry, HumanPart, HumanPlayInstance, HumanPlaybackSet, HumanPlugin,
        HumanReady, HumanRecipeAsset, HumanRequest, HumanRootMotion, HumanSet, HumanSkeleton,
        HumanSkinning, HumanSocket, HumanSocketBinding, HumanSocketMissing, JointRole,
        LocomotionRole,
    };
    #[cfg(feature = "tinynedo")]
    pub use crate::{
        HumanCloth, HumanClothPlugin, HumanClothStatus, HumanHair, HumanHairPlugin,
        HumanHairStatus, HumanHairWind, HumanSimulationSettings, HumanSoftBody,
        HumanSoftBodyPlugin, HumanSoftBodyStatus,
    };
    pub use human_core::{HumanError, HumanRecipe, recipe::ValidatedRecipe};
}

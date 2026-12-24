#![doc = include_str!("../README.md")]
pub mod assets;
mod cache;
#[cfg(feature = "tinynedo")]
mod cloth;
pub mod components;
#[cfg(feature = "tinynedo")]
pub use cloth::{
    HumanCloth, HumanClothPlugin, HumanClothStatus, HumanSimulationSettings,
    HumanSimulationSupport, HumanSoftBody, HumanSoftBodyPlugin, HumanSoftBodyStatus,
};
#[cfg(feature = "cloth-motion")]
mod cloth_motion;
#[cfg(feature = "cloth-motion")]
pub use cloth_motion::{HumanClothMotion, HumanClothMotionStatus};
mod dimensions;
mod face_motion;
pub use face_motion::HumanFaceMotion;
mod game;
#[cfg(feature = "hair-motion")]
mod hair_motion;
#[cfg(feature = "hair-motion")]
pub use hair_motion::{HumanHairMotion, HumanHairMotionStatus};
mod lifecycle;
#[cfg(feature = "render")]
mod lod;
mod partner;
pub use partner::HumanPartner;
mod playback;
mod registry;
#[cfg(any(
    feature = "tinynedo",
    feature = "hair-motion",
    feature = "cloth-motion"
))]
mod simulation;
#[cfg(any(
    feature = "tinynedo",
    feature = "hair-motion",
    feature = "cloth-motion"
))]
pub use simulation::HumanSimulationReset;
#[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
pub use simulation::HumanWind;
#[cfg(feature = "render")]
pub mod shading;
#[cfg(feature = "render")]
pub use shading::{edit_human_material, human_material};
#[cfg(feature = "render")]
mod skin;
mod sockets;
#[cfg(feature = "render")]
mod surfaces;
#[cfg(feature = "render")]
pub use surfaces::edit_human_image;

pub use assets::HumanRecipeAsset;
use bevy::{asset::AssetApp, prelude::*};
/// The scalp hair. With `render`, [`HumanPlugin`] installs its `HairPlugin` when the
/// app does not have it yet.
pub use bevy_human_hair;
pub use components::*;
pub use dimensions::{HumanDimensions, HumanDimensionsOverride, HumanFittedDimensions};
pub use game::{
    COURSE_MIN_SPEED, CROSSFADE_SECONDS, DEFAULT_FADE_IN, DEFAULT_FADE_OUT, DEFAULT_RUN_SPEED,
    DEFAULT_SPRINT_SPEED, DEFAULT_WALK_SPEED, Gaits, HumanAction, HumanActionCancel,
    HumanActionClips, HumanActionMarker, HumanActionMask, HumanActionPlaying, HumanActionProblem,
    HumanActionProblemKind, HumanActionSet, HumanActions, HumanAnimationEvent,
    HumanAnimationEventKind, HumanCharacter, HumanCharacterKind, HumanClock, HumanClockMode,
    HumanFacing, HumanFoot, HumanGameDriven, HumanGameId, HumanGamePlugin, HumanGameSet,
    HumanLocomotion, HumanMotion, HumanMotionClip, HumanMotionClips, HumanMotionPlayback,
    HumanMotionProblem, HumanMotionProblemKind, HumanMotionSet, HumanMotionSettings,
    HumanMotionState, HumanPlayInstance, HumanRestoreFailed, HumanRestoring, HumanSnapshot,
    JUMP_MIN_SPEED, LAND_MOVING_MIN, LocomotionInput, LocomotionMachine, LocomotionRole, OneShots,
    RELAXED_STAND,
};
pub use human_assets::{PackageLimits, PackageManifest, PackageSource};
pub use human_core;
pub use human_core::{HumanError, HumanRecipe, rig::JointRole};
/// The painter of the eyes, eyelashes and eyebrows. A game that does not use the
/// `ips` feature gives its own painter with `human_face::set_painter`.
pub use human_face;
pub use lifecycle::{HumanBuildFocus, HumanResourceLimits, HumanSet};
pub use registry::{HumanBuildTimes, HumanPackageRegistry};

/// The order in which the pose of a human is made in each frame, in `PostUpdate`.
///
/// The sets run in the order of the variants. `Animation`, `Face`, `Corrections`, `Ik`, `Helpers`
/// and `Sockets` run one after the other before the transforms propagate
/// (`TransformSystems::Propagate`), and `Skinning` runs after it. The game layer, when you add it,
/// runs its [`HumanGameSet`] before `Animation`. So in one frame:
///
/// 1. [`HumanGameSet`]: the clock, the motion, the locomotion, the actions and the pose of each
///    actor that the game layer drives.
/// 2. `Animation`: the clip of each [`HumanAnimation`] that the game layer does not drive.
/// 3. `Face`: the joints of the face.
/// 4. `Corrections`: your changes to the pose that the clips made.
/// 5. `Ik`: your inverse kinematics.
/// 6. `Helpers`: the joints that only shape the skin follow the joints of the pose.
/// 7. `Sockets`: the items with a [`HumanSocket`] follow their joints.
/// 8. The transforms propagate: every joint, item and child of an item gets its
///    `GlobalTransform`.
/// 9. `Skinning`: the CPU-skinned meshes take the pose.
///
/// The plugin puts no system in `Corrections` and `Ik`: they are places for the systems of your
/// game. A system there reads the joints that the clips wrote in this frame and writes the local
/// `Transform` of joints. The clips and the game layer write each canonical joint again
/// in every frame, so a correction of a canonical joint applies to the pose of this frame and
/// never adds up over frames. The joints of the face and the other supplementary joints are
/// written only when the facial pose changes: set them, do not add to them. To take all
/// canonical joints over, for an animation graph or a ragdoll, use [`HumanHostPose`].
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum HumanPlaybackSet {
    /// Plays the clip of each [`HumanAnimation`] and writes [`HumanRootMotion`]. Then the arms move
    /// out of the body and its clothes ([`human_core::outline::Outline`]), also those of the game
    /// layer.
    Animation,
    /// Applies the facial layer of each [`HumanFacialPose`] to the joints of the face.
    Face,
    /// The place for the corrections of the host: a system here changes the local `Transform`
    /// of joints after the clips and the face wrote them. The plugin puts nothing here.
    Corrections,
    /// The place for inverse kinematics after the corrections, for example a hand that reaches a
    /// target or a foot on the ground. The plugin joins the hands of two humans here when their
    /// clips hold them ([`HumanPartner`]). A system here can read the world transforms of the pose
    /// with `TransformHelper`, and [`human_core::reach`] moves an arm.
    Ik,
    /// Turns the joints that only shape the skin, such as the twist of a forearm, by a part of
    /// the joints that they follow ([`human_core::rig::Helper`]). It runs after every set that
    /// can write a joint of the pose. The plugin owns the transforms of these joints.
    Helpers,
    /// Places the items with a [`HumanSocket`]. It runs after `Helpers` and before the transforms
    /// propagate, so an item follows a joint that any earlier set wrote in the same frame.
    Sockets,
    /// Writes the vertices of the CPU-skinned meshes ([`HumanCpuSkin`]) from the propagated
    /// joints, after `TransformSystems::Propagate`. It is configured with and without the
    /// `render` feature, so that your systems can order against it in both builds; without
    /// `render` it is empty.
    Skinning,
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
            .init_resource::<HumanResourceLimits>()
            .init_resource::<lifecycle::RequestChanges>()
            .init_resource::<lifecycle::BuildJobs>()
            .configure_sets(Update, HumanSet::Collect.before(HumanSet::Commit))
            .add_systems(
                Update,
                (
                    (lifecycle::watch, lifecycle::collect)
                        .chain()
                        .in_set(HumanSet::Collect),
                    lifecycle::commit.in_set(HumanSet::Commit),
                ),
            )
            .configure_sets(
                PostUpdate,
                (
                    HumanPlaybackSet::Animation,
                    HumanPlaybackSet::Face,
                    HumanPlaybackSet::Corrections,
                    HumanPlaybackSet::Ik,
                    HumanPlaybackSet::Helpers,
                    HumanPlaybackSet::Sockets,
                )
                    .chain()
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .configure_sets(
                PostUpdate,
                HumanPlaybackSet::Skinning.after(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(PostUpdate, dimensions::refresh)
            .add_systems(
                PostUpdate,
                (
                    (playback::update_animations, playback::clear_arms)
                        .chain()
                        .in_set(HumanPlaybackSet::Animation),
                    (
                        face_motion::bind,
                        face_motion::sample,
                        playback::update_faces,
                    )
                        .chain()
                        .in_set(HumanPlaybackSet::Face),
                    partner::hold_hands.in_set(HumanPlaybackSet::Ik),
                    playback::follow_joints.in_set(HumanPlaybackSet::Helpers),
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
            app.add_plugins(shading::ShadingPlugin);
            // A host may add the hair plugin itself, with its own order of plugins.
            if !app.is_plugin_added::<bevy_human_hair::HairPlugin>() {
                app.add_plugins(bevy_human_hair::HairPlugin);
            }
            use bevy::camera::visibility::{VisibilityPlugin, VisibilitySystems};
            app.insert_resource(skin::VisibilitySupport(
                app.is_plugin_added::<VisibilityPlugin>(),
            ))
            .init_resource::<skin::PoseFrames>()
            .init_resource::<surfaces::RenderCache>()
            .init_resource::<surfaces::Residency>()
            .add_systems(Update, surfaces::trim.after(HumanSet::Commit))
            .add_systems(
                PostUpdate,
                (
                    skin::prepare_bounds
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(VisibilitySystems::CalculateBounds)
                        .after(VisibilitySystems::VisibilityPropagate)
                        .before(VisibilitySystems::CheckVisibility),
                    skin::update_cpu_skins
                        .in_set(HumanPlaybackSet::Skinning)
                        .after(VisibilitySystems::MarkNewlyHiddenEntitiesInvisible)
                        .after(bevy::asset::AssetEventSystems),
                )
                    .chain(),
            )
            .add_systems(
                PostUpdate,
                lifecycle::apply_hidden_parts
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            );
        }
        #[cfg(any(
            feature = "tinynedo",
            feature = "hair-motion",
            feature = "cloth-motion"
        ))]
        simulation::install(app);
        #[cfg(feature = "hair-motion")]
        hair_motion::plugin(app);
        #[cfg(feature = "cloth-motion")]
        cloth_motion::plugin(app);
    }

    #[cfg(feature = "render")]
    fn finish(&self, app: &mut App) {
        app.insert_resource(skin::VisibilitySupport(
            app.is_plugin_added::<bevy::camera::visibility::VisibilityPlugin>(),
        ));
    }
}

pub mod prelude {
    #[cfg(any(
        feature = "tinynedo",
        feature = "hair-motion",
        feature = "cloth-motion"
    ))]
    pub use crate::HumanSimulationReset;
    #[cfg(any(feature = "hair-motion", feature = "cloth-motion"))]
    pub use crate::HumanWind;
    pub use crate::{
        HumanAction, HumanActionCancel, HumanActionClips, HumanActionMask, HumanActionSet,
        HumanActions, HumanActive, HumanAnimation, HumanAnimationEvent, HumanAnimationEventKind,
        HumanBuildFocus, HumanBuildSource, HumanBuildState, HumanCameraCut, HumanCharacter,
        HumanCharacterKind, HumanClock, HumanClockMode, HumanCpuSkin, HumanDiagnostics,
        HumanDimensions, HumanDimensionsOverride, HumanFaceMotion, HumanFacialPose, HumanFacing,
        HumanFailed, HumanFittedDimensions, HumanFoot, HumanGameDriven, HumanGameId,
        HumanGamePlugin, HumanGameSet, HumanHiddenParts, HumanHostPose, HumanInspection,
        HumanJoint, HumanJointRoles, HumanLocomotion, HumanLod, HumanLodLevel, HumanLodSettings,
        HumanLodShadows, HumanLodState, HumanLodView, HumanMeshRequired, HumanMotion,
        HumanMotionClip, HumanMotionClips, HumanMotionPlayback, HumanMotionSet,
        HumanMotionSettings, HumanMotionState, HumanOwned, HumanPackageRegistry, HumanPart,
        HumanPlayInstance, HumanPlaybackSet, HumanPlugin, HumanReady, HumanRecipeAsset,
        HumanRequest, HumanResourceLimits, HumanRestoreFailed, HumanRestoring, HumanRigChange,
        HumanRootMotion, HumanSet, HumanShadowProxy, HumanSkeleton, HumanSkinning, HumanSnapshot,
        HumanSocket, HumanSocketBinding, HumanSocketMissing, JointRole, LocomotionRole,
        PackageLimits, PackageSource,
    };
    #[cfg(feature = "tinynedo")]
    pub use crate::{
        HumanCloth, HumanClothPlugin, HumanClothStatus, HumanSimulationSettings,
        HumanSimulationSupport, HumanSoftBody, HumanSoftBodyPlugin, HumanSoftBodyStatus,
    };
    #[cfg(feature = "cloth-motion")]
    pub use crate::{HumanClothMotion, HumanClothMotionStatus};
    #[cfg(feature = "hair-motion")]
    pub use crate::{HumanHairMotion, HumanHairMotionStatus};
    #[cfg(feature = "render")]
    pub use crate::{edit_human_image, edit_human_material, human_material};
    pub use human_core::{HumanError, HumanRecipe, recipe::ValidatedRecipe};
}

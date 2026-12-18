use crate::HumanRecipeAsset;
use bevy::prelude::*;
use human_core::{
    HumanError, HumanRecipe, Mat4,
    animation::{AdaptedClip, ClipPlayback, FaceLayer, PlaybackSample, RootMotionDelta},
    recipe::RootMotion,
    rig::{FittedRig, Influence, LocalTransform},
};
use std::sync::Arc;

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

/// Emitted after a generation is installed. With the `render` feature its surfaces can be drawn.
/// Without it the generation has its skeleton and drivers but no surfaces.
#[derive(Message, Clone, Copy, Debug)]
pub struct HumanReady {
    pub entity: Entity,
    pub generation: u64,
}

/// The generation currently installed on a root. It stays in place while a newer build runs or fails.
/// The counts come from the generated geometry, whether or not surfaces exist.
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

/// Role of an instance-owned surface. Only a build with the `render` feature creates surfaces.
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

/// The canonical first 65 joint entities, followed by supplementary face/deformation joints.
#[derive(Component, Clone, Debug)]
pub struct HumanSkeleton {
    pub root: Entity,
    pub generation: u64,
    pub names: Vec<String>,
    pub joints: Vec<Entity>,
    pub inverse_binds: Arc<Vec<Mat4>>,
    pub canonical_joints: usize,
    pub signature: human_core::ContentDigest,
}

/// Marks one fitted joint entity. Hosts can animate these transforms directly.
#[derive(Component, Clone, Copy, Debug)]
pub struct HumanJoint {
    pub root: Entity,
    pub generation: u64,
    pub index: u32,
}

/// Independent per-instance clip playback. Only the first 65 joints are animated.
#[derive(Component, Clone, Debug)]
pub struct HumanAnimation {
    pub skeleton: Entity,
    pub joints: Vec<Entity>,
    pub clip: Arc<AdaptedClip>,
    pub playback: ClipPlayback,
    /// Rest/body local transforms for supplementary bones not owned by the clip.
    pub base_local: Vec<LocalTransform>,
}

impl HumanAnimation {
    /// The playback time is limited to the clip. A time after the clip end wraps
    /// for a looping playback and stops at the end for other playback.
    pub fn new(
        skeleton: Entity,
        joints: Vec<Entity>,
        clip: Arc<AdaptedClip>,
        mut playback: ClipPlayback,
        base_local: Vec<LocalTransform>,
    ) -> Self {
        playback.set_clip(&clip);
        Self {
            skeleton,
            joints,
            clip,
            playback,
            base_local,
        }
    }
    /// Looping playback of `clip` from its start for a ready human that has a rig.
    /// Insert the result on the human root together with [`HumanRootMotion`].
    /// Use this when the recipe selects no animation. A human whose recipe selects
    /// an animation already has this component; change its clip with [`Self::set_clip`].
    pub fn for_human(
        skeleton: &HumanSkeleton,
        human: &HumanInspection,
        clip: Arc<AdaptedClip>,
    ) -> Option<Self> {
        let generated = &human.generated;
        let rig = generated.rig.as_ref()?;
        let base_local = match generated.pose.as_ref() {
            Some(pose) => pose.base_local.clone(),
            None => rig.bones.iter().map(|bone| bone.rest_local).collect(),
        };
        Some(Self::new(
            skeleton.root,
            skeleton.joints.clone(),
            clip,
            ClipPlayback::default(),
            base_local,
        ))
    }
    /// Seek inside the clip and reset the motion baseline. No root motion is emitted.
    pub fn seek(&mut self, seconds: f32) {
        self.playback.seek_in(&self.clip, seconds);
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.playback.paused = paused;
    }
    pub fn set_speed(&mut self, speed: f32) {
        self.playback.speed = speed.max(0.0);
    }
    pub fn set_root_motion(&mut self, policy: RootMotion) {
        self.playback.set_root_motion(policy);
    }
    pub fn set_clip(&mut self, clip: Arc<AdaptedClip>) {
        self.playback.set_clip(&clip);
        self.clip = clip;
    }
    pub fn advance(&mut self, delta_seconds: f32) -> PlaybackSample {
        self.playback.advance(&self.clip, delta_seconds)
    }
}

/// Root displacement emitted by `extract`. The host chooses whether to apply it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HumanRootMotion {
    pub delta: RootMotionDelta,
}

/// Runtime face layer. It rewrites only supplementary bones named by face controls.
#[derive(Component, Clone, Debug)]
pub struct HumanFacialPose {
    pub skeleton: Entity,
    pub joints: Vec<Entity>,
    pub layer: FaceLayer,
}

impl HumanFacialPose {
    pub fn new(skeleton: Entity, joints: Vec<Entity>, layer: FaceLayer) -> Self {
        Self {
            skeleton,
            joints,
            layer,
        }
    }
}

/// CPU-full skinning data. The mesh stays instance-owned and receives posed vertices.
#[derive(Component, Clone, Debug)]
pub struct HumanCpuSkin {
    pub skeleton: Entity,
    pub joints: Vec<Entity>,
    pub inverse_binds: Arc<Vec<Mat4>>,
    pub weights: Arc<Vec<Vec<Influence>>>,
    pub rest_geometry: Arc<human_core::geometry::RenderGeometry>,
}

impl HumanCpuSkin {
    pub fn from_rig(
        skeleton: Entity,
        rig: &FittedRig,
        joint_entities: &[Entity],
        weights: Vec<Vec<Influence>>,
        rest_geometry: &human_core::geometry::RenderGeometry,
    ) -> Self {
        Self {
            skeleton,
            joints: joint_entities.to_vec(),
            inverse_binds: Arc::new(rig.inverse_binds.clone()),
            weights: Arc::new(weights),
            rest_geometry: Arc::new(rest_geometry.clone()),
        }
    }
}

/// Diagnostics for one generated skinning representation.
#[derive(Component, Clone, Debug, Default)]
pub struct HumanSkinning {
    pub mode: Option<human_core::recipe::Skinning>,
    pub joints: usize,
    pub canonical_joints: usize,
    pub gpu4_max_discarded_weight: f32,
    pub gpu4_total_discarded_weight: f32,
    pub bind_pose_max_error: f32,
    pub attachment_skin_vertices: usize,
}

/// Errors for the latest request. `in_flight` counts builds that have not been committed or discarded.
#[derive(Component, Clone, Debug, Default)]
pub struct HumanDiagnostics {
    pub errors: Vec<HumanError>,
    pub warnings: Vec<String>,
    pub generation: u64,
    pub in_flight: usize,
}

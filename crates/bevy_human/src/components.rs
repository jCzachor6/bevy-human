use crate::HumanRecipeAsset;
use bevy::prelude::*;
use human_core::{
    HumanError, HumanRecipe, Mat4,
    animation::{AdaptedClip, ClipPlayback, FaceLayer, PlaybackSample, RootMotionDelta},
    recipe::RootMotion,
    rig::{FittedRig, Influence, LocalTransform},
};
use std::{collections::BTreeSet, sync::Arc};

/// What a root asks for: a recipe asset or a recipe value. The plugin builds the human on a
/// task and installs it when it is ready. The previous human stays until then.
///
/// The latest request is the only one that counts:
/// - Writing a request that differs from the one in progress cancels that build, even while
///   the new recipe asset still loads. The result of the cancelled build is dropped: it
///   installs nothing and sends neither [`HumanReady`] nor [`HumanFailed`]. A request that
///   equals the installed human cancels the build and keeps the human.
/// - Removing `HumanRequest` from a root that stays cancels the build in the same way.
///   The installed human stays, and the plugin does not despawn it. Despawn the root for that.
///   A request that is added later is a new request.
/// - A request that failed is not tried again. To retry, write it again: insert it, or take
///   it mutably, even with an equal value. A retry is a new generation. If the recipe asset
///   did not load, the plugin loads its file again. Writing the request of an installed
///   human, or of a build in progress, builds nothing. The one exception is a request that
///   found no [`HumanPackageRegistry`](crate::HumanPackageRegistry): no attempt was made,
///   and a registry that is inserted later starts the build.
///
/// A build cannot stop midway. A cancelled build runs to its end, counts in
/// [`HumanDiagnostics::in_flight`] and in the limit of two builds, and then its result is dropped.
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

/// What the plugin does for the request of a root now. Read it on the root.
#[derive(Component, Clone, Debug)]
pub enum HumanBuildState {
    /// The root has no request and no installed human. This is the state after the request
    /// was removed. A root with a request is never `Pending`.
    Pending,
    /// The request waits. Its recipe asset has not loaded, or all build slots are taken.
    /// The installed human, if any, stays.
    Loading,
    /// A build of the request runs. The installed human, if any, stays.
    Building,
    /// The installed human is what the request asks for. A root whose request was removed
    /// is `Ready` too, if a human is installed.
    Ready,
    /// The latest attempt failed. The installed human, if any, stays. The plugin does not
    /// try the request again until the host writes it again.
    Failed(HumanError),
}

/// Emitted once when the latest attempt for a root fails. A build that was cancelled by a
/// new request, a removed request or a despawned root sends nothing. Write the request
/// again to retry.
#[derive(Message, Clone, Debug)]
pub struct HumanFailed {
    pub entity: Entity,
    pub error: HumanError,
    pub previous_generation_active: bool,
}

/// Emitted after a generation is installed. With the `render` feature its surfaces can be drawn.
/// Without it the generation has its skeleton and drivers but no surfaces.
/// Only the build that the request of the root still asks for sends it. A cancelled build does not.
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
#[derive(Component, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HumanPart {
    Body,
    Attachment(human_core::AssetId),
}

/// Parts of a human that the host keeps hidden. Put it on the root. It survives rebuilds:
/// each new generation hides the same parts.
///
/// The visibility policy is this:
/// - Hiding the root hides every part and every item under a joint, whatever this set holds.
/// - Showing the root leaves the parts in this set hidden.
/// - A `Visibility` written directly on a part entity lasts only until the next rebuild.
///   Use this component for a choice that must last.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct HumanHiddenParts(BTreeSet<HumanPart>);

impl HumanHiddenParts {
    /// The given parts are hidden. Parts that are not listed stay visible.
    pub fn new(parts: impl IntoIterator<Item = HumanPart>) -> Self {
        Self(parts.into_iter().collect())
    }
    /// Hide one part. Hiding a part that is already hidden changes nothing.
    pub fn hide(&mut self, part: HumanPart) {
        self.0.insert(part);
    }
    /// Show one part again. Showing a part that is not hidden changes nothing.
    pub fn show(&mut self, part: &HumanPart) {
        self.0.remove(part);
    }
    /// Whether the part is hidden by this set.
    pub fn is_hidden(&self, part: &HumanPart) -> bool {
        self.0.contains(part)
    }
    /// The hidden parts, in order.
    pub fn iter(&self) -> impl Iterator<Item = &HumanPart> {
        self.0.iter()
    }
}

/// Immutable rest data for inspection and later rig fitting. Helpers are not production surfaces.
#[derive(Component, Clone, Debug)]
pub struct HumanInspection {
    pub generated: std::sync::Arc<human_core::build::GeneratedHuman>,
    pub outfit: std::sync::Arc<human_core::attachment::OutfitAssets>,
    /// The package revisions that the recipe of this build pins. A clip that the host asks for
    /// with [`crate::HumanPackageRegistry::adapted_clip`] comes from one of them.
    pub packages: std::sync::Arc<[human_core::recipe::PackagePin]>,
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

/// What the plugin knows about the joint of a [`HumanSocket`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanSocketBinding {
    /// The item is not attached. The actor has no skeleton yet, its rig has no joint of this
    /// name, or the actor is gone. The item keeps its `Transform`.
    #[default]
    Unbound,
    /// The item follows this joint of the skeleton of this generation.
    Bound { joint: Entity, generation: u64 },
}

/// Holds a game item at a joint of a human. Put it on the item, not on the joint. The item
/// is a game entity: a rebuild of the human never despawns it.
///
/// Every frame, after the animation and the face are written and before the transforms are
/// propagated, the plugin sets the `Transform` of the item so that the item is at the joint
/// times [`grip`](Self::grip). The item can have any parent, or none. Its `Transform` is
/// written in the space of that parent.
///
/// The plugin finds the joint by name in the current [`HumanSkeleton`] of the actor. After a
/// rebuild it finds it again, in the same frame. While the item has no joint, it stays alive,
/// keeps its `Transform` and reports [`HumanSocketBinding::Unbound`].
/// That happens before the human is ready, for a recipe without a rig, for a rig without that joint
/// name, and after the actor is despawned. An item that is a child of the actor goes with the actor.
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct HumanSocket {
    /// The root entity of the human that carries the item.
    pub actor: Entity,
    /// The joint, by a name of [`HumanSkeleton::names`], for example `hand_r`.
    pub joint_name: String,
    /// The frame of the item in the space of the joint.
    pub grip: Transform,
    binding: HumanSocketBinding,
    /// The index of the joint name in the skeleton of the actor that was bound last.
    resolved: Option<(Entity, usize)>,
}

impl HumanSocket {
    /// An item at the joint called `joint_name` of `actor`.
    pub fn new(actor: Entity, joint_name: impl Into<String>, grip: Transform) -> Self {
        Self {
            actor,
            joint_name: joint_name.into(),
            grip,
            binding: HumanSocketBinding::Unbound,
            resolved: None,
        }
    }
    /// An item in the right hand (`hand_r`).
    pub fn right_hand(actor: Entity, grip: Transform) -> Self {
        Self::new(actor, "hand_r", grip)
    }
    /// An item in the left hand (`hand_l`).
    pub fn left_hand(actor: Entity, grip: Transform) -> Self {
        Self::new(actor, "hand_l", grip)
    }
    /// Whether the item is attached to a joint now.
    pub fn binding(&self) -> HumanSocketBinding {
        self.binding
    }
    /// The joint entity that the item follows, if it is attached.
    pub fn joint(&self) -> Option<Entity> {
        match self.binding {
            HumanSocketBinding::Bound { joint, .. } => Some(joint),
            HumanSocketBinding::Unbound => None,
        }
    }
    /// Find the joint in the skeleton of the actor. The result of the last call is kept
    /// while the actor, the skeleton generation and the joint name stay the same.
    pub(crate) fn resolve(
        &self,
        skeleton: Option<&HumanSkeleton>,
    ) -> (HumanSocketBinding, Option<(Entity, usize)>) {
        let Some(skeleton) = skeleton else {
            return (HumanSocketBinding::Unbound, None);
        };
        let kept = match (self.binding, self.resolved) {
            (HumanSocketBinding::Bound { generation, .. }, Some((actor, index)))
                if generation == skeleton.generation
                    && actor == self.actor
                    && skeleton.names.get(index) == Some(&self.joint_name) =>
            {
                Some(index)
            }
            _ => None,
        };
        let Some(index) = kept.or_else(|| {
            skeleton
                .names
                .iter()
                .position(|name| *name == self.joint_name)
        }) else {
            return (HumanSocketBinding::Unbound, None);
        };
        match skeleton.joints.get(index) {
            Some(joint) => (
                HumanSocketBinding::Bound {
                    joint: *joint,
                    generation: skeleton.generation,
                },
                Some((self.actor, index)),
            ),
            None => (HumanSocketBinding::Unbound, None),
        }
    }
    /// Record the result of [`Self::resolve`]. Nothing is written when nothing changed, so a
    /// host that watches for a change of the component sees only real changes.
    pub(crate) fn remember(
        this: &mut Mut<Self>,
        binding: HumanSocketBinding,
        resolved: Option<(Entity, usize)>,
    ) {
        if this.binding != binding || this.resolved != resolved {
            this.binding = binding;
            this.resolved = resolved;
        }
    }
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
    /// Seek inside the clip and reset the motion baseline. No root motion is emitted:
    /// the offset starts again at the new time and the next step is measured from it.
    pub fn seek(&mut self, seconds: f32) {
        self.playback.seek_in(&self.clip, seconds);
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.playback.paused = paused;
    }
    pub fn set_speed(&mut self, speed: f32) {
        self.playback.speed = speed.max(0.0);
    }
    /// A different policy resets the motion baseline like a seek does.
    pub fn set_root_motion(&mut self, policy: RootMotion) {
        self.playback.set_root_motion(policy);
    }
    /// Start the root motion again from the current time. Call it after the host moved the
    /// character by itself, for example after a teleport: the move is then no part of the
    /// offset or of the next step. The clip time and the pose stay. The cloth and the hair
    /// of the human start again from the pose, as after a seek.
    pub fn reset_root_motion(&mut self) {
        self.playback.reset_root_motion();
    }
    /// The new clip starts at the current time, limited to it, and resets the motion baseline.
    pub fn set_clip(&mut self, clip: Arc<AdaptedClip>) {
        self.playback.set_clip(&clip);
        self.clip = clip;
    }
    pub fn advance(&mut self, delta_seconds: f32) -> PlaybackSample {
        self.playback.advance(&self.clip, delta_seconds)
    }
}

/// Root motion emitted by `extract`. The host chooses whether to apply it, and which of the
/// two values. The plugin writes both once per frame, after the playback advanced.
///
/// - `delta` is the offset from the playback origin: the baseline time plus the loops since it.
///   Apply it to a stored origin. Do not add the offsets of several frames.
/// - `step` is the motion of the last frame, in the frame of the actor before it. Apply it to a
///   character controller once per frame: `transform.translation += transform.rotation *
///   step.translation` and then `transform.rotation = transform.rotation * step.rotation`.
///   The steps of all frames since the origin compose to `delta`.
///
/// `step` is replaced every frame, not added to. Apply it with a system that runs once per frame,
/// for example in `Update`: it then sees the step of the previous frame once. A host that reads it
/// at another rate, or less often, has to add up the steps itself or lose motion.
/// While the playback is paused, `step` is the identity and `delta` stays. After a seek, a clip
/// change, a policy change, [`HumanAnimation::reset_root_motion`] or a rebuild both values restart
/// from the new baseline, and no frame carries the old offset as a step.
///
/// The plugin refreshes both values only for a root that has a [`HumanAnimation`]. Remove this
/// component together with the animation.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HumanRootMotion {
    pub delta: RootMotionDelta,
    pub step: RootMotionDelta,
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

/// Errors for the latest request.
///
/// `in_flight` counts the builds of the root that have not finished. It includes a build that
/// was cancelled by a new request or by a removed request, until that build ends and its
/// result is dropped, so a root can be `Ready` with `in_flight` above zero.
#[derive(Component, Clone, Debug, Default)]
pub struct HumanDiagnostics {
    pub errors: Vec<HumanError>,
    pub warnings: Vec<String>,
    pub generation: u64,
    pub in_flight: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_parts_hide_show_and_list_in_order() {
        let hair =
            HumanPart::Attachment(human_core::AssetId::new("human.wardrobe/hair/short").unwrap());
        let shoes = HumanPart::Attachment(
            human_core::AssetId::new("human.wardrobe/clothes/shoes").unwrap(),
        );
        let mut hidden = HumanHiddenParts::new([hair.clone()]);
        assert!(hidden.is_hidden(&hair));
        assert!(!hidden.is_hidden(&HumanPart::Body));

        hidden.hide(HumanPart::Body);
        hidden.hide(shoes.clone());
        hidden.hide(shoes.clone());
        assert_eq!(hidden.iter().count(), 3);
        assert_eq!(hidden.iter().next(), Some(&HumanPart::Body));

        hidden.show(&shoes);
        hidden.show(&shoes);
        assert!(!hidden.is_hidden(&shoes));
        assert_eq!(hidden, HumanHiddenParts::new([HumanPart::Body, hair]));
        assert_eq!(HumanHiddenParts::default().iter().count(), 0);
    }
}

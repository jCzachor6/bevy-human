use crate::HumanRecipeAsset;
use bevy::prelude::*;
use human_core::{
    HumanError, HumanRecipe, Mat4,
    animation::{AdaptedClip, ClipPlayback, FaceLayer, PlaybackSample, RootMotionDelta},
    recipe::RootMotion,
    rig::{FittedRig, Influence, JointRole, JointRoleMap, LocalTransform},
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
/// Requests with identical inputs share work. A worker with no subscribers stops
/// between products. Until it stops it counts in [`HumanDiagnostics::in_flight`]
/// and in [`crate::HumanResourceLimits::max_active_builds`].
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
    /// The installed human is what the request asks for, and a game can use it: it has its
    /// skeleton, its animation and its surfaces. [`HumanStage`] tells whether all details are there.
    /// A root whose request was removed is `Ready` too, if a human is installed.
    Ready,
    /// The latest attempt failed. The plugin does not try the request again until the host
    /// writes it again.
    ///
    /// The installed human, if any, stays and is the last valid outfit: its joints, its
    /// surfaces, [`HumanActive`], [`HumanInspection`], its items with a [`HumanSocket`] and
    /// the state of the game layer all go on, and the actor is still drawn and still moves. So
    /// `Failed` with a [`HumanActive`] on the root is no stopped actor. [`HumanFailed`] reports
    /// it with `previous_generation_active` set. A request that is valid and differs from the one
    /// that failed starts a new build, and the request of the installed human shows it again as
    /// `Ready`.
    Failed(HumanError),
}

/// Emitted once when the latest attempt for a root fails. A build that was cancelled by a
/// new request, a removed request or a despawned root sends nothing. Write the request
/// again to retry.
///
/// A failed change of the outfit leaves the last valid one in place: with
/// `previous_generation_active` the root still shows its previous generation, with all its
/// state, and nothing of it was replaced. See [`HumanBuildState::Failed`].
#[derive(Message, Clone, Debug)]
pub struct HumanFailed {
    pub entity: Entity,
    pub error: HumanError,
    /// Whether the root has a generation installed, which then stays: [`HumanActive`] is on the root.
    pub previous_generation_active: bool,
}

/// Emitted after a generation is installed. With the `render` feature its surfaces can be drawn.
/// Without it the generation has its skeleton and drivers but no surfaces. A human that gets its
/// details later sends it once, in its first [`HumanStage`], and [`HumanComplete`] at the end.
/// Only the build that the request of the root still asks for sends it. A cancelled build does not.
///
/// The root already has the components of the generation when a system reads this message, so
/// [`HumanActive::rig_change`] tells whether the joints of the generation before it carry on.
#[derive(Message, Clone, Copy, Debug)]
pub struct HumanReady {
    pub entity: Entity,
    pub generation: u64,
}

/// How much of a human is there. With [`HumanProgressive`] a human appears in a simple form as
/// soon as its shape is known, and gets its details while the game runs. The plugin writes this on
/// the root with each installation.
///
/// The skeleton, the animation, the sockets, the clothes and the size are those of the complete
/// human from the first stage on, so a game can use the human at once. Where the details matter, as
/// for a portrait, wait for [`HumanStage::Complete`].
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HumanStage {
    /// The shape in plain colours. A cap stands for the hair, and no garment moves by itself.
    Simple,
    /// All that the recipe asks for.
    #[default]
    Complete,
}

/// Whether a human appears in a simple form until its details are there. It is on by default.
///
/// It changes only when a human appears, and not what it becomes: the complete human has the same
/// bytes. It has no effect in an app without a renderer. A human that is complete already never
/// gets simple again: it keeps its look until all of a new recipe is ready.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumanProgressive(pub bool);

impl Default for HumanProgressive {
    fn default() -> Self {
        Self(true)
    }
}

/// Emitted when all of a generation is there: the installation with [`HumanStage::Complete`]. A
/// human that needs no simple form sends it together with [`HumanReady`]. Wait for it to take a
/// picture, to end a loading screen, or to change the material of a surface: the surfaces of the
/// simple form go away.
#[derive(Message, Clone, Copy, Debug)]
pub struct HumanComplete {
    pub entity: Entity,
    pub generation: u64,
}

/// Origin of the installed rest geometry. A stale or missing runtime bake
/// triggers normal generation from the same package locks.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HumanBuildSource {
    Generated,
    Prebuilt,
    Rebuilt,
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
    /// How the joints of this generation relate to those of the generation that it replaced.
    pub rig_change: HumanRigChange,
}

/// How the rig of a new generation relates to the rig of the generation that it replaced, see
/// [`HumanActive::rig_change`].
///
/// An outfit or body change can replace the joints. The rigs are [`Compatible`](Self::Compatible)
/// when the joints have the same names in the same order ([`HumanSkeleton::is_compatible_with`]):
/// then everything that follows a joint by its role or its name goes on, the actor keeps its
/// playback and its game state and the items of its sockets stay in their hands. An outfit
/// or tint changes no joint, so each such change of a rigged human is compatible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanRigChange {
    /// The root had no skeleton before this generation: it is the first generation, or the
    /// one before it had no rig. There is no joint of an earlier generation to keep.
    #[default]
    Initial,
    /// The joints have the same names in the same order. The plugin keeps what it can of the
    /// actor: the clip time of a plain actor, the sockets, and all game state.
    Compatible,
    /// The rig has other joints than the one before it, or it has no joint at all. Sockets
    /// that name a joint that the new rig lacks have no joint ([`HumanSocketMissing`]), and
    /// a plain actor starts its clip as its recipe says.
    Incompatible,
}

impl HumanRigChange {
    /// The change from the skeleton of a generation to the skeleton of the next one.
    pub(crate) fn between(before: Option<&HumanSkeleton>, after: Option<&HumanSkeleton>) -> Self {
        match (before, after) {
            (None, _) => Self::Initial,
            (Some(before), Some(after)) if before.is_compatible_with(after) => Self::Compatible,
            _ => Self::Incompatible,
        }
    }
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
    /// The hair of the scalp.
    Hair,
    Beard,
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

impl HumanPart {
    /// The kind of hair that the part shows. `None` for each other part.
    pub fn hair(&self) -> Option<human_core::hair::HairKind> {
        match self {
            Self::Hair => Some(human_core::hair::HairKind::Scalp),
            Self::Beard => Some(human_core::hair::HairKind::Beard),
            Self::Body | Self::Attachment(_) => None,
        }
    }
}

impl From<human_core::hair::HairKind> for HumanPart {
    fn from(kind: human_core::hair::HairKind) -> Self {
        match kind {
            human_core::hair::HairKind::Scalp => Self::Hair,
            human_core::hair::HairKind::Beard => Self::Beard,
        }
    }
}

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
    /// The fitted rest guides of the hair and the beard, in the same generation as the body.
    pub hair: human_assets::generate::HairBuilds,
    pub generated: std::sync::Arc<human_core::build::GeneratedHuman>,
    pub outfit: std::sync::Arc<human_core::attachment::OutfitAssets>,
    /// The package revisions that the recipe of this build pins. A clip that the host asks for
    /// with [`crate::HumanPackageRegistry::adapted_clip`] comes from one of them.
    pub packages: std::sync::Arc<[human_core::recipe::PackagePin]>,
}

/// The canonical joints of the selected profile, then any supplementary joints.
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

impl HumanSkeleton {
    /// Whether `other` has the same joints: the same names in the same order. The entities and
    /// the generation are not compared, and neither is the fit, so a new body of the same rig is
    /// compatible. A rebuild with a compatible skeleton keeps the state that follows the joints
    /// by role or by name, see [`HumanRigChange`].
    pub fn is_compatible_with(&self, other: &HumanSkeleton) -> bool {
        self.names == other.names
    }
}

/// Marks one fitted joint entity. Hosts can animate these transforms directly.
#[derive(Component, Clone, Copy, Debug)]
pub struct HumanJoint {
    pub root: Entity,
    pub generation: u64,
    pub index: u32,
}

/// The joints of the roles of one generation: head, chest, pelvis, shoulders, hands and feet.
/// The plugin installs it with each skeleton and replaces it on every rebuild, in the same
/// frame as the skeleton, so an entity that it names is a joint of the current generation.
/// A root without a rig has none.
///
/// The roles come from a [`JointRoleMap`]. A role that the rig
/// lacks has no entity: [`Self::get`] returns `None` and [`Self::missing`] lists it.
#[derive(Component, Clone, Debug)]
pub struct HumanJointRoles {
    pub root: Entity,
    pub generation: u64,
    map: &'static JointRoleMap,
    joints: [Option<Entity>; JointRole::ALL.len()],
}

impl HumanJointRoles {
    /// Find the joint of each role among the joints of a skeleton.
    pub fn resolve(map: &'static JointRoleMap, skeleton: &HumanSkeleton) -> Self {
        let joints = JointRole::ALL.map(|role| {
            let index = map.joint_index(role, &skeleton.names)?;
            skeleton.joints.get(index).copied()
        });
        Self {
            root: skeleton.root,
            generation: skeleton.generation,
            map,
            joints,
        }
    }
    /// The joint of a role, or `None` when the rig has no joint for it.
    pub fn get(&self, role: JointRole) -> Option<Entity> {
        self.joints[role.index()]
    }
    /// The roles that the rig has no joint for.
    pub fn missing(&self) -> impl Iterator<Item = JointRole> + '_ {
        JointRole::ALL
            .into_iter()
            .filter(|role| self.joints[role.index()].is_none())
    }
    /// The map that gave the roles.
    pub fn map(&self) -> &'static JointRoleMap {
        self.map
    }
}

/// Why a [`HumanSocket`] is not attached to a joint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HumanSocketMissing {
    /// The actor has no skeleton: it is not ready, its recipe has no rig, or it is gone.
    Skeleton,
    /// The socket asks for this role, and the rig has no joint for it.
    Role(JointRole),
    /// The socket asks for a joint by name, and the rig has no joint of that name.
    Joint,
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
/// A socket names its joint in one of two ways:
/// - By role, with [`HumanSocket::at_role`], [`right_hand`](Self::right_hand) and
///   [`left_hand`](Self::left_hand). The role map of the rig gives the joint, so the same code
///   holds an item on every rig. A role socket has an empty [`joint_name`](Self::joint_name).
/// - By joint name, with [`HumanSocket::new`]. A `joint_name` that is not empty always wins,
///   also on a socket that was made with a role, so a host can write it to take another joint.
///
/// The plugin finds the joint in the current [`HumanSkeleton`] of the actor. A rebuild binds
/// the item to the joint of the new skeleton in [`HumanSet::Commit`](crate::HumanSet), before the
/// joints of the previous generation are despawned, so from the commit on the binding names a
/// joint of the new skeleton and never a despawned one. The placement of the item in the pose
/// stays in `PostUpdate` of the same frame. While the item has no joint, it stays alive,
/// keeps its `Transform` and reports [`HumanSocketBinding::Unbound`]. [`HumanSocket::missing`]
/// tells why: before the human is ready, for a recipe without a rig and after the actor is
/// despawned there is no skeleton; a role or a name that the rig lacks is reported with it.
/// An item that is a child of the actor goes with the actor.
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct HumanSocket {
    /// The root entity of the human that carries the item.
    pub actor: Entity,
    /// The joint, by a name of [`HumanSkeleton::names`], for example `hand_r`. When it is
    /// empty, the socket uses [`role`](Self::role).
    pub joint_name: String,
    /// The role of the joint. It is used while `joint_name` is empty.
    pub role: Option<JointRole>,
    /// The frame of the item in the space of the joint.
    pub grip: Transform,
    binding: HumanSocketBinding,
    /// Why the item has no joint. `None` while it is bound.
    missing: Option<HumanSocketMissing>,
    /// The index of the joint name in the skeleton of the actor that was bound last.
    resolved: Option<(Entity, usize)>,
}

impl HumanSocket {
    /// An item at the joint called `joint_name` of `actor`.
    pub fn new(actor: Entity, joint_name: impl Into<String>, grip: Transform) -> Self {
        Self {
            actor,
            joint_name: joint_name.into(),
            role: None,
            grip,
            binding: HumanSocketBinding::Unbound,
            missing: Some(HumanSocketMissing::Skeleton),
            resolved: None,
        }
    }
    /// An item at the joint of `role` of `actor`, on any rig that has the role.
    pub fn at_role(actor: Entity, role: JointRole, grip: Transform) -> Self {
        Self {
            role: Some(role),
            ..Self::new(actor, String::new(), grip)
        }
    }
    /// An item in the right hand ([`JointRole::RightHand`]).
    pub fn right_hand(actor: Entity, grip: Transform) -> Self {
        Self::at_role(actor, JointRole::RightHand, grip)
    }
    /// An item in the left hand ([`JointRole::LeftHand`]).
    pub fn left_hand(actor: Entity, grip: Transform) -> Self {
        Self::at_role(actor, JointRole::LeftHand, grip)
    }
    /// Whether the item is attached to a joint now.
    pub fn binding(&self) -> HumanSocketBinding {
        self.binding
    }
    /// Why the item is not attached, or `None` while it is attached. A role that the rig
    /// has no joint for gives [`HumanSocketMissing::Role`], so the host can tell it from an
    /// actor that is not ready.
    pub fn missing(&self) -> Option<HumanSocketMissing> {
        self.missing
    }
    /// The joint entity that the item follows, if it is attached.
    pub fn joint(&self) -> Option<Entity> {
        match self.binding {
            HumanSocketBinding::Bound { joint, .. } => Some(joint),
            HumanSocketBinding::Unbound => None,
        }
    }
    /// The reason that a socket without a joint reports. A socket that asks for nothing
    /// by name names its role.
    pub(crate) fn missing_joint(&self) -> HumanSocketMissing {
        match self.role {
            Some(role) if self.joint_name.is_empty() => HumanSocketMissing::Role(role),
            _ => HumanSocketMissing::Joint,
        }
    }
    /// The joint name of the socket in a rig with this role map: the name of the socket,
    /// or the name that the map gives to its role.
    fn target_name<'a>(&'a self, map: &JointRoleMap) -> Option<&'a str> {
        if !self.joint_name.is_empty() {
            return Some(&self.joint_name);
        }
        map.joint_name(self.role?)
    }
    /// Find the joint in the skeleton of the actor. The result of the last call is kept
    /// while the actor, the skeleton generation and the joint name stay the same.
    pub(crate) fn resolve(
        &self,
        skeleton: Option<&HumanSkeleton>,
        map: &JointRoleMap,
    ) -> (
        HumanSocketBinding,
        Option<(Entity, usize)>,
        Option<HumanSocketMissing>,
    ) {
        let unbound = |missing| (HumanSocketBinding::Unbound, None, Some(missing));
        let Some(skeleton) = skeleton else {
            return unbound(HumanSocketMissing::Skeleton);
        };
        let Some(name) = self.target_name(map) else {
            return unbound(self.missing_joint());
        };
        let kept = match (self.binding, self.resolved) {
            (HumanSocketBinding::Bound { generation, .. }, Some((actor, index)))
                if generation == skeleton.generation
                    && actor == self.actor
                    && skeleton.names.get(index).map(String::as_str) == Some(name) =>
            {
                Some(index)
            }
            _ => None,
        };
        let Some(index) = kept.or_else(|| skeleton.names.iter().position(|joint| joint == name))
        else {
            return unbound(self.missing_joint());
        };
        match skeleton.joints.get(index) {
            Some(joint) => (
                HumanSocketBinding::Bound {
                    joint: *joint,
                    generation: skeleton.generation,
                },
                Some((self.actor, index)),
                None,
            ),
            None => unbound(self.missing_joint()),
        }
    }
    /// Record the result of [`Self::resolve`]. Nothing is written when nothing changed, so a
    /// host that watches for a change of the component sees only real changes.
    pub(crate) fn remember(
        this: &mut Mut<Self>,
        binding: HumanSocketBinding,
        resolved: Option<(Entity, usize)>,
        missing: Option<HumanSocketMissing>,
    ) {
        if this.binding != binding || this.resolved != resolved || this.missing != missing {
            this.binding = binding;
            this.resolved = resolved;
            this.missing = missing;
        }
    }
}

/// Independent per-instance clip playback. The clip drives only the canonical joints.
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
    /// offset or of the next step. The clip time and the pose stay. The hair and the
    /// garments of the human start again from the pose, as after a seek.
    pub fn reset_root_motion(&mut self) {
        self.playback.reset_root_motion();
    }
    /// The new clip starts at the current time, limited to it, and resets the motion baseline.
    pub fn set_clip(&mut self, clip: Arc<AdaptedClip>) {
        self.playback.set_clip(&clip);
        self.clip = clip;
    }
    /// Continue the playback of `previous` when it plays the same stored clip: the time, the
    /// speed and the paused state stay, and the motion baseline starts at that time, as after
    /// [`Self::seek`], so the next step is one frame of motion and no jump. The looping and the
    /// policy of the root motion stay as they are. Returns whether it did; a different clip
    /// leaves the playback as it is. A rebuild calls it for a compatible rig, see
    /// [`HumanRigChange`].
    pub(crate) fn continue_from(&mut self, previous: &HumanAnimation) -> bool {
        let (before, now) = (&previous.clip, &self.clip);
        if before.id != now.id || before.source_digest != now.source_digest {
            return false;
        }
        self.playback.speed = previous.playback.speed;
        self.playback.paused = previous.playback.paused;
        let clip = Arc::clone(&self.clip);
        self.playback.seek_in(&clip, previous.playback.time);
        true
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
/// The plugin refreshes both values only for a root that has a [`HumanAnimation`], or that the
/// game layer drives ([`HumanGameDriven`](crate::HumanGameDriven)); the game layer writes the
/// identity for its in-place clips. While the host owns the pose ([`HumanHostPose`]), `step` is
/// the identity and `delta` stays. Remove this component together with the animation.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HumanRootMotion {
    pub delta: RootMotionDelta,
    pub step: RootMotionDelta,
}

/// The host owns the pose of the actor: put it on the root while your game writes the 65
/// canonical joints itself, for example from its own animation graph or a ragdoll, and remove it
/// to give the pose back. The plugin never inserts, changes or removes it, so it stays on the
/// root through a rebuild.
///
/// While the root has it, no system of the plugin writes a canonical joint: the clip of
/// [`HumanAnimation`] does not play, and the game layer does not show its pose. A joint keeps
/// what you wrote last. Write the joints before [`HumanPlaybackSet::Sockets`](crate::HumanPlaybackSet),
/// in `Update` or in `HumanPlaybackSet::Corrections`, so that the items of the sockets follow
/// them in the same frame. Find the joints with [`HumanSkeleton`] or [`HumanJointRoles`] in each
/// frame. A rebuild can make new joints, which show the pose of the build until you write them. They
/// appear in [`HumanSet::Commit`](crate::HumanSet), so a system in `Corrections` writes them in
/// the frame of the rebuild. The face layer still writes the joints of the face when the facial
/// pose changes.
///
/// - **An actor that plays a clip** ([`HumanAnimation`]): the clip time stands while the host owns
///   the pose, as on a pause. [`HumanRootMotion::step`] is the identity and `delta` stays. When the
///   host gives the pose back, the clip goes on from the time where it stood, so the first step is
///   one frame of motion and no jump. The joints show the clip again in that frame, without a
///   fade.
/// - **An actor that the game layer drives** ([`HumanGameDriven`](crate::HumanGameDriven)): the
///   simulation goes on. Its clock ticks, the phase runs, the locomotion follows the motion, the
///   actions play and the markers and foot contacts arrive, as without the host; call
///   [`HumanActions::interrupt`](crate::HumanActions::interrupt) for silence. When the host gives
///   the pose back, the pose fades from the last pose that the joints showed to the pose of the
///   game layer in [`CROSSFADE_SECONDS`](crate::CROSSFADE_SECONDS) of the clock of the actor. The
///   phase, the weights, the action and its time are those that ran on: nothing starts again.
///
/// It covers all canonical joints. To change some joints and keep the others, do not take the
/// pose: correct the joints in [`HumanPlaybackSet::Corrections`](crate::HumanPlaybackSet) or
/// [`HumanPlaybackSet::Ik`](crate::HumanPlaybackSet) instead.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HumanHostPose;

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

/// Keep CPU vertices current while hidden, for example for a host mesh query.
/// Put this on a surface or on the root for all of its surfaces.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HumanMeshRequired;

/// CPU-full skinning data. The mesh stays instance-owned and receives posed vertices.
#[derive(Component, Clone, Debug)]
#[cfg_attr(feature = "render", require(crate::skin::CpuState))]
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
    use human_core::{AssetId, ContentDigest, animation::ClipVariant};

    fn skeleton(names: &[&str], generation: u64) -> HumanSkeleton {
        HumanSkeleton {
            root: Entity::PLACEHOLDER,
            generation,
            names: names.iter().map(|name| name.to_string()).collect(),
            joints: vec![Entity::PLACEHOLDER; names.len()],
            inverse_binds: Arc::new(Vec::new()),
            canonical_joints: names.len(),
            signature: ContentDigest::of(&generation.to_le_bytes()),
        }
    }

    #[test]
    fn skeletons_with_the_same_names_in_the_same_order_are_compatible() {
        let rig = skeleton(&["root", "pelvis", "hand_r", "brow_l"], 1);
        // Another generation, other entities and another fit are the same rig.
        let mut again = skeleton(&["root", "pelvis", "hand_r", "brow_l"], 7);
        again.joints = vec![Entity::from_raw_u32(9).unwrap(); 4];
        assert!(rig.is_compatible_with(&again) && again.is_compatible_with(&rig));
        assert!(rig.is_compatible_with(&rig));
        // Another order, a joint more, a joint less and another name are other rigs.
        for other in [
            skeleton(&["root", "hand_r", "pelvis", "brow_l"], 2),
            skeleton(&["root", "pelvis", "hand_r", "brow_l", "jaw"], 2),
            skeleton(&["root", "pelvis", "hand_r"], 2),
            skeleton(&["root", "pelvis", "hand_r", "brow_r"], 2),
            skeleton(&[], 2),
        ] {
            assert!(!rig.is_compatible_with(&other) && !other.is_compatible_with(&rig));
        }
    }

    #[test]
    fn the_rig_change_of_a_rebuild_tells_what_the_host_can_keep() {
        let rig = skeleton(&["root", "pelvis"], 1);
        let same = skeleton(&["root", "pelvis"], 2);
        let other = skeleton(&["root", "pelvis", "jaw"], 2);
        let change = HumanRigChange::between;
        // The first generation, and a generation after one without a rig, have nothing to keep.
        assert_eq!(change(None, Some(&rig)), HumanRigChange::Initial);
        assert_eq!(change(None, None), HumanRigChange::Initial);
        assert_eq!(HumanRigChange::default(), HumanRigChange::Initial);
        assert_eq!(change(Some(&rig), Some(&same)), HumanRigChange::Compatible);
        assert_eq!(
            change(Some(&rig), Some(&other)),
            HumanRigChange::Incompatible
        );
        // A recipe that loses its rig is no compatible change.
        assert_eq!(change(Some(&rig), None), HumanRigChange::Incompatible);
    }

    /// A clip of two seconds whose root goes forward by a metre in each second.
    fn forward(source: &[u8]) -> Arc<AdaptedClip> {
        let samples = [0.0, 2.0]
            .map(|time| {
                let mut local = vec![LocalTransform::default(); 2];
                local[0].translation = Vec3::new(0.0, 0.0, time);
                local
            })
            .to_vec();
        Arc::new(AdaptedClip {
            id: AssetId::new("test.core/animations/root_motion/Forward").unwrap(),
            source_name: "Forward".into(),
            variant: ClipVariant::RootMotion,
            source_digest: ContentDigest::of(source),
            rig_signature: ContentDigest::of(b"rig"),
            adapter_version: 1,
            duration: 2.0,
            times: vec![0.0, 2.0],
            samples,
            rest_root: LocalTransform::default(),
            holds: Vec::new(),
        })
    }

    fn walking(clip: Arc<AdaptedClip>, time: f32, speed: f32) -> HumanAnimation {
        let playback = ClipPlayback::new(time, speed, true, false, RootMotion::Extract);
        HumanAnimation::new(Entity::PLACEHOLDER, Vec::new(), clip, playback, Vec::new())
    }

    #[test]
    fn an_animation_goes_on_from_the_time_of_the_playback_that_it_replaces() {
        let mut old = walking(forward(b"walk"), 0.0, 1.5);
        old.set_speed(2.0);
        old.advance(0.25);
        assert!((old.playback.time - 0.5).abs() < 1e-6);
        // The same stored clip, adapted again: a new `Arc`, a start time of the recipe.
        let mut next = walking(forward(b"walk"), 0.0, 1.0);
        assert!(next.continue_from(&old));
        assert!((next.playback.time - 0.5).abs() < 1e-6);
        assert_eq!(next.playback.speed, 2.0);
        assert!(!next.playback.paused);
        assert!(next.playback.looping);
        assert_eq!(next.playback.root_motion, RootMotion::Extract);
        // The baseline starts at the kept time: one frame of motion, and no offset of 0.5 m.
        let sample = next.advance(0.1);
        let (offset, step) = (sample.root_motion.unwrap(), sample.step.unwrap());
        assert!((offset.translation.z - 0.2).abs() < 1e-5, "{offset:?}");
        assert!((step.translation.z - 0.2).abs() < 1e-5, "{step:?}");
    }

    #[test]
    fn a_paused_playback_stays_paused_at_its_time() {
        let mut old = walking(forward(b"walk"), 1.25, 1.0);
        old.set_paused(true);
        let mut next = walking(forward(b"walk"), 0.0, 1.0);
        assert!(next.continue_from(&old));
        assert!(next.playback.paused);
        let sample = next.advance(0.5);
        assert!((next.playback.time - 1.25).abs() < 1e-6);
        assert!(sample.step.unwrap().is_identity());
        assert!(sample.root_motion.unwrap().is_identity());
    }

    #[test]
    fn another_clip_does_not_continue() {
        let old = walking(forward(b"walk"), 1.0, 2.0);
        // The same id and another stored clip, for example from another revision of a package.
        let mut other = walking(forward(b"another source"), 0.25, 1.0);
        assert!(!other.continue_from(&old));
        assert_eq!(other.playback.time, 0.25);
        assert_eq!(other.playback.speed, 1.0);
        // Another id.
        let mut run = forward(b"walk");
        Arc::make_mut(&mut run).id = AssetId::new("test.core/animations/root_motion/Run").unwrap();
        let mut run = walking(run, 0.25, 1.0);
        assert!(!run.continue_from(&old));
        assert_eq!(run.playback.time, 0.25);
    }

    #[test]
    fn hidden_parts_hide_show_and_list_in_order() {
        let belt =
            HumanPart::Attachment(human_core::AssetId::new("human.wardrobe/clothes/belt").unwrap());
        let shoes = HumanPart::Attachment(
            human_core::AssetId::new("human.wardrobe/clothes/shoes").unwrap(),
        );
        let mut hidden = HumanHiddenParts::new([belt.clone()]);
        assert!(hidden.is_hidden(&belt));
        assert!(!hidden.is_hidden(&HumanPart::Body));

        hidden.hide(HumanPart::Body);
        hidden.hide(shoes.clone());
        hidden.hide(shoes.clone());
        assert_eq!(hidden.iter().count(), 3);
        assert_eq!(hidden.iter().next(), Some(&HumanPart::Body));

        hidden.show(&shoes);
        hidden.show(&shoes);
        assert!(!hidden.is_hidden(&shoes));
        assert_eq!(hidden, HumanHiddenParts::new([HumanPart::Body, belt]));
        assert_eq!(HumanHiddenParts::default().iter().count(), 0);
    }
}

pub use human_core::lod::DetailLevel as HumanLodLevel;

/// Visual detail of a game actor. Remove this component to use automatic selection.
/// A root without a HumanCharacter or an app without HumanGamePlugin stays at L0.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanLod {
    #[default]
    Automatic,
    Fixed(HumanLodLevel),
}

/// On a camera, exclude the view or cap the detail it can request. Other views
/// can still ask for a finer level. Cameras without this component are unrestricted.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HumanLodView {
    Exclude,
    Finest(HumanLodLevel),
}

/// Insert or replace this marker on a camera to bypass hysteresis for one frame.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HumanCameraCut;

/// The shadow policy belongs to the host. Automatic uses full geometry at L0,
/// omits small face casters at L1, uses a proxy at L2 and omits shadows at L3.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanLodShadows {
    #[default]
    Automatic,
    Geometry,
    Proxy,
    Disabled,
}

/// A skinned mesh used only by the light visibility passes.
#[derive(Component, Clone, Copy, Debug)]
pub struct HumanShadowProxy;

/// Read the installed detail independently of the recipe generation and playhead.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct HumanLodState {
    pub requested: HumanLodLevel,
    pub active: HumanLodLevel,
    /// Projected body height in physical pixels of the winning view.
    pub projected_height: Option<f32>,
    /// A rejected replacement leaves the current surfaces in place.
    pub problem: Option<HumanError>,
}

/// Global settings for automatic detail. Boundaries are in descending order,
/// between L0 and L1, L1 and L2, then L2 and L3.
#[derive(Resource, Clone, Copy, Debug)]
pub struct HumanLodSettings {
    pub boundaries: [f32; 3],
    pub hysteresis: f32,
    pub downgrade_seconds: f32,
    pub prefetch: bool,
    /// Sampling rates for L1, L2 and L3. Zero selects the full display rate.
    pub pose_hz: [f32; 3],
}

impl Default for HumanLodSettings {
    fn default() -> Self {
        Self {
            boundaries: [650., 240., 90.],
            hysteresis: 0.15,
            downgrade_seconds: 0.25,
            prefetch: true,
            pose_hz: [30., 15., 8.],
        }
    }
}

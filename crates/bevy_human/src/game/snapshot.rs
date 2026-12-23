//! Portable state at a tick boundary. Local assets and entities are resolved in
//! the receiving world after the normal generation and clip jobs complete.
use super::*;
use crate::{
    HumanAnimation, HumanBuildState, HumanHiddenParts, HumanInspection, HumanPackageRegistry,
    HumanPart, HumanRequest, HumanRootMotion, HumanSkeleton, HumanSocket, lifecycle,
};
use human_core::{
    AssetId, ErrorCode, HumanError, HumanRecipe, HumanResult,
    animation::ClipPlayback,
    export::SourceLock,
    recipe::{Physics, Skinning},
    rig::{JointRole, LocalTransform},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A host-assigned, world-unique ID. Put one on the actor and each saved item.
#[derive(Component, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HumanGameId(pub String);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Equipment {
    id: HumanGameId,
    name: String,
    role: Option<JointRole>,
    grip: LocalTransform,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Animation {
    clip: AssetId,
    playback: ClipPlayback,
}

/// Versioned game data. The camera, LOD, solver settings and state, render handles,
/// joint entities, derived clip buffers and hidden parts other than the hair belong to
/// the receiving world.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanSnapshot {
    version: u32,
    pub id: HumanGameId,
    pub sources: Vec<SourceLock>,
    #[serde(serialize_with = "write_recipe")]
    recipe: HumanRecipe,
    /// The hair is hidden, for example under a helmet. The style and the seed are in the
    /// recipe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hair_hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    beard_hidden: bool,
    transform: LocalTransform,
    equipment: Vec<Equipment>,
    character: HumanCharacter,
    clock: HumanClock,
    motion: HumanMotion,
    state: HumanMotionState,
    motion_set: Option<HumanMotionSet>,
    locomotion: Option<HumanLocomotion>,
    playback: Option<HumanMotionPlayback>,
    action_set: Option<HumanActionSet>,
    actions: Option<HumanActions>,
    animation: Option<Animation>,
}

/// Present until the actor and its local clip bindings are ready.
#[derive(Component)]
pub struct HumanRestoring(Box<HumanSnapshot>);

/// Suppress the native frame step while installing the exact saved playhead.
#[derive(Component)]
pub(crate) struct RestoredPlayback;

pub(super) fn clear_restored(
    mut commands: Commands,
    restored: Query<Entity, With<RestoredPlayback>>,
) {
    for entity in &restored {
        commands.entity(entity).remove::<RestoredPlayback>();
    }
}

/// A build or clip failed during an asynchronous restore.
#[derive(Component, Debug)]
pub struct HumanRestoreFailed(pub HumanError);

fn write_recipe<S: serde::Serializer>(
    recipe: &HumanRecipe,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut value = serde_json::to_value(recipe).map_err(serde::ser::Error::custom)?;
    if let Some(fields) = value.as_object_mut() {
        fields.remove("physics");
        if let Some(rig) = fields.get_mut("rig").and_then(|v| v.as_object_mut()) {
            rig.remove("skinning");
        }
    }
    value.serialize(serializer)
}

fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanIncompatibleAsset, "/snapshot", message)
}

fn local(t: &Transform) -> LocalTransform {
    LocalTransform {
        translation: t.translation,
        rotation: t.rotation,
        scale: t.scale,
    }
}

fn transform(t: LocalTransform) -> Transform {
    Transform {
        translation: t.translation,
        rotation: t.rotation,
        scale: t.scale,
    }
}

fn identities(world: &mut World) -> HumanResult<BTreeMap<HumanGameId, Entity>> {
    let mut ids = BTreeMap::new();
    for (entity, id) in world.query::<(Entity, &HumanGameId)>().iter(world) {
        if id.0.trim().is_empty() || ids.insert(id.clone(), entity).is_some() {
            return Err(error(format!("empty or duplicate game ID {:?}", id.0)));
        }
    }
    Ok(ids)
}

impl HumanSnapshot {
    pub fn tick(&self) -> u64 {
        self.clock.tick()
    }

    /// Save the committed outfit, even if a later build failed. Untagged
    /// sockets (for example a local camera) stay outside the save.
    pub fn capture(world: &mut World, actor: Entity) -> HumanResult<Self> {
        if world.get::<HumanRestoring>(actor).is_some() {
            return Err(error("restore in progress"));
        }
        let ids = identities(world)?;
        let id = world
            .get::<HumanGameId>(actor)
            .ok_or_else(|| error("actor needs a game ID"))?;
        let (recipe, sources) =
            lifecycle::installed(world, actor).ok_or_else(|| error("actor is not ready"))?;
        let mut recipe = recipe.clone();
        recipe.physics = Physics::default();
        if let Some(rig) = &mut recipe.rig {
            rig.skinning = Skinning::default();
        }
        let equipment = ids
            .into_iter()
            .filter_map(|(id, entity)| {
                let socket = world.get::<HumanSocket>(entity)?;
                (socket.actor == actor).then(|| Equipment {
                    id,
                    name: socket.joint_name.clone(),
                    role: socket.role,
                    grip: local(&socket.grip),
                })
            })
            .collect();
        let character = world
            .get::<HumanCharacter>(actor)
            .ok_or_else(|| error("missing HumanCharacter"))?;
        let hidden = world.get::<HumanHiddenParts>(actor);
        let hides = |part| hidden.is_some_and(|hidden| hidden.is_hidden(&part));
        let snapshot = Self {
            version: 1,
            id: id.clone(),
            sources: sources.to_vec(),
            recipe,
            hair_hidden: hides(HumanPart::Hair),
            beard_hidden: hides(HumanPart::Beard),
            equipment,
            transform: local(
                world
                    .get::<Transform>(actor)
                    .ok_or_else(|| error("missing actor transform"))?,
            ),
            character: character.clone(),
            clock: world
                .get::<HumanClock>(actor)
                .ok_or_else(|| error("missing actor clock"))?
                .settled(),
            motion: world.get::<HumanMotion>(actor).copied().unwrap_or_default(),
            state: world
                .get::<HumanMotionState>(actor)
                .copied()
                .unwrap_or_default(),
            motion_set: world.get::<HumanMotionSet>(actor).cloned(),
            locomotion: world.get::<HumanLocomotion>(actor).cloned(),
            playback: world
                .get::<HumanMotionPlayback>(actor)
                .map(HumanMotionPlayback::portable),
            action_set: world.get::<HumanActionSet>(actor).cloned(),
            actions: world.get::<HumanActions>(actor).cloned(),
            animation: world.get::<HumanAnimation>(actor).map(|a| Animation {
                clip: a.clip.id.clone(),
                playback: a.playback.clone(),
            }),
        };
        snapshot.check()?;
        Ok(snapshot)
    }

    fn check(&self) -> HumanResult<()> {
        let mut ids = BTreeSet::from([&self.id]);
        if self.version != 1
            || self.id.0.trim().is_empty()
            || !self.transform.is_valid()
            || self
                .equipment
                .iter()
                .any(|e| e.id.0.trim().is_empty() || !ids.insert(&e.id) || !e.grip.is_valid())
            || !(0.0..1.0).contains(&self.clock.phase())
            || self.clock.tick() == u64::MAX
            || !self.clock.time().is_finite()
            || self.clock.time() < 0.
            || (self.motion_set.is_some() && (self.locomotion.is_none() || self.playback.is_none()))
            || ((self.action_set.is_some() || self.motion_set.is_some()) && self.actions.is_none())
            || self.locomotion.as_ref().is_some_and(|l| !l.machine.valid())
            || self
                .playback
                .as_ref()
                .is_some_and(|p| !p.valid_for_restore())
            || self
                .actions
                .as_ref()
                .is_some_and(|a| !a.valid_for_restore())
        {
            return Err(error(
                "invalid save version, transform, game IDs, clock, motion or action state",
            ));
        }
        Ok(())
    }

    /// Start a load, reconnect or rollback. Existing actors keep local physics
    /// and skinning settings. A new actor uses the default skinned representation.
    pub fn restore(&self, world: &mut World) -> HumanResult<Entity> {
        let ids = identities(world)?;
        let local = ids
            .get(&self.id)
            .and_then(|root| lifecycle::installed(world, *root))
            .map(|r| r.0);
        let skin = local
            .and_then(|r| r.rig.as_ref())
            .map(|r| r.skinning)
            .unwrap_or_default();
        let physics = local.map(|r| r.physics).unwrap_or_default();
        self.start(world, ids, skin, physics)
    }

    /// Override the receiving host's skinning and optional simulation choices.
    pub fn restore_with(
        &self,
        world: &mut World,
        skin: Skinning,
        physics: Physics,
    ) -> HumanResult<Entity> {
        let ids = identities(world)?;
        self.start(world, ids, skin, physics)
    }

    fn start(
        &self,
        world: &mut World,
        ids: BTreeMap<HumanGameId, Entity>,
        skin: Skinning,
        physics: Physics,
    ) -> HumanResult<Entity> {
        self.check()?;
        if !world.contains_resource::<Messages<HumanAnimationEvent>>() {
            return Err(error("restore requires HumanGamePlugin"));
        }
        let mut saved = self.clone();
        saved.recipe.physics = physics;
        if let Some(rig) = &mut saved.recipe.rig {
            rig.skinning = skin;
        }
        let recipe = saved.recipe.clone().validate()?;
        let registry = world
            .get_resource::<HumanPackageRegistry>()
            .ok_or_else(|| error("missing package registry"))?;
        if registry.source_locks(&recipe)? != self.sources {
            return Err(HumanError::new(
                ErrorCode::HumanPackageRevision,
                "/snapshot/sources",
                "saved package content differs from local content",
            ));
        }
        let existing = ids.get(&self.id).copied();
        if existing.is_some_and(|root| world.get::<HumanSocket>(root).is_some()) {
            return Err(error("actor ID belongs to an item"));
        }
        self.check_items(world, existing, &ids)?;
        let root = existing.unwrap_or_else(|| world.spawn(self.id.clone()).id());
        let mut entity = world.entity_mut(root);
        entity.remove::<HumanRestoreFailed>();
        entity.insert((
            HumanRequest::from_recipe(saved.recipe.clone()),
            saved.character.clone(),
        ));
        if let Some(set) = &saved.motion_set {
            entity.insert(set.clone());
        } else {
            entity.remove::<HumanMotionSet>();
        }
        if let Some(set) = &saved.action_set {
            entity.insert(set.clone());
        } else {
            entity.remove::<HumanActionSet>();
        }
        // A new actor never shows hair that the save hides.
        if existing.is_none() {
            saved.show_hair(&mut entity);
        }
        entity.insert(HumanRestoring(Box::new(saved)));
        Ok(root)
    }

    /// Show or hide the hair and the beard as in the save. Other hidden parts stay as they are
    /// here.
    fn show_hair(&self, actor: &mut EntityWorldMut) {
        let mut hidden = actor.get::<HumanHiddenParts>().cloned().unwrap_or_default();
        for (part, hide) in [
            (HumanPart::Hair, self.hair_hidden),
            (HumanPart::Beard, self.beard_hidden),
        ] {
            if hide {
                hidden.hide(part);
            } else {
                hidden.show(&part);
            }
        }
        if actor
            .get::<HumanHiddenParts>()
            .map_or(hidden != default(), |old| *old != hidden)
        {
            actor.insert(hidden);
        }
    }

    fn check_items(
        &self,
        world: &World,
        root: Option<Entity>,
        ids: &BTreeMap<HumanGameId, Entity>,
    ) -> HumanResult<()> {
        for item in &self.equipment {
            if let Some(&entity) = ids.get(&item.id)
                && (world.get::<HumanCharacter>(entity).is_some()
                    || world.get::<HumanSocket>(entity).is_some_and(|s| {
                        Some(s.actor) != root && world.get_entity(s.actor).is_ok()
                    }))
            {
                return Err(error(format!("item ID {:?} is already in use", item.id.0)));
            }
        }
        Ok(())
    }

    fn ready(&self, world: &World, root: Entity) -> HumanResult<bool> {
        if !matches!(world.get::<HumanRequest>(root), Some(HumanRequest::Recipe(r)) if **r == self.recipe)
            || world.get::<HumanGameId>(root) != Some(&self.id)
            || world.get::<HumanMotionSet>(root) != self.motion_set.as_ref()
            || world.get::<HumanActionSet>(root) != self.action_set.as_ref()
        {
            return Err(error("host replaced the restore request"));
        }
        match world.get::<HumanBuildState>(root) {
            Some(HumanBuildState::Failed(e)) => return Err(e.clone()),
            Some(HumanBuildState::Ready) => (),
            _ => return Ok(false),
        }
        let Some((recipe, locks)) = lifecycle::installed(world, root) else {
            return Ok(false);
        };
        if recipe != &self.recipe || locks != self.sources {
            return Err(error("installed content differs from the save"));
        }
        let Some(rig) = world.get::<HumanSkeleton>(root) else {
            return if self.animation.is_some()
                || self
                    .actions
                    .as_ref()
                    .and_then(HumanActions::current)
                    .is_some()
            {
                Err(error("saved playback requires a skeleton"))
            } else {
                Ok(true)
            };
        };
        if let Some(set) = &self.motion_set {
            let Some(clips) = world
                .get::<HumanMotionClips>(root)
                .filter(|c| c.generation == rig.generation && c.set() == set)
            else {
                return Ok(false);
            };
            if let Some(role) = self
                .playback
                .as_ref()
                .and_then(HumanMotionPlayback::current)
                && !clips.is_ready(role)
            {
                return Err(error("saved motion clip is unavailable"));
            }
        }
        let clips = world.get::<HumanActionClips>(root);
        if let Some(set) = &self.action_set
            && !clips.is_some_and(|c| c.generation == rig.generation && c.set() == set)
        {
            return Ok(false);
        }
        if let Some(action) = self.actions.as_ref().and_then(HumanActions::current)
            && (world.get::<HumanGameDriven>(root).is_none()
                || !clips.is_some_and(|c| c.is_ready(&action.action)))
        {
            return Err(error("saved action cannot play on this actor"));
        }
        Ok(true)
    }

    fn apply(&self, world: &mut World, root: Entity) -> HumanResult<()> {
        let ids = identities(world)?;
        self.check_items(world, Some(root), &ids)?;
        let registry = world
            .get_resource::<HumanPackageRegistry>()
            .ok_or_else(|| error("missing package registry"))?;
        if registry.source_locks(&self.recipe.clone().validate()?)? != self.sources {
            return Err(error("package content changed during restore"));
        }
        let animation = self
            .animation
            .as_ref()
            .map(|saved| {
                let human = world
                    .get::<HumanInspection>(root)
                    .ok_or_else(|| error("missing fitted actor"))?;
                let rig = world
                    .get::<HumanSkeleton>(root)
                    .ok_or_else(|| error("missing skeleton"))?;
                let clip = registry.adapted_clip(human, &saved.clip)?;
                let mut animation = HumanAnimation::for_human(rig, human, clip)
                    .ok_or_else(|| error("missing fitted rig"))?;
                animation.playback = saved.playback.clone();
                Ok(animation)
            })
            .transpose()?;
        let mut playback = self.playback.as_ref().map(HumanMotionPlayback::portable);
        if let (Some(p), Some(clips)) = (&mut playback, world.get::<HumanMotionClips>(root)) {
            p.bind(clips);
        }
        let mut actor = world.entity_mut(root);
        self.show_hair(&mut actor);
        actor.insert((
            transform(self.transform),
            self.clock.settled(),
            self.motion,
            self.state,
        ));
        actor.remove::<(
            HumanLocomotion,
            HumanMotionPlayback,
            HumanActions,
            HumanAnimation,
            RestoredPlayback,
        )>();
        if let Some(l) = &self.locomotion {
            actor.insert(l.clone());
        }
        if let Some(p) = playback {
            actor.insert(p);
        }
        if let Some(a) = &self.actions {
            actor.insert(a.clone());
        }
        if let Some(animation) = animation {
            actor.insert((animation, HumanRootMotion::default(), RestoredPlayback));
        }
        #[cfg(any(
            feature = "tinynedo",
            feature = "hair-motion",
            feature = "cloth-motion"
        ))]
        if actor.contains::<crate::simulation::SimulationEpoch>() {
            actor.insert(crate::HumanSimulationReset);
        }
        #[cfg(feature = "render")]
        if let Some(mut display) = actor.get_mut::<crate::lod::pose::Display>() {
            display.invalidate();
        }
        // Unbind removed equipment without destroying any host-owned entities.
        for (id, &item) in &ids {
            if world
                .get::<HumanSocket>(item)
                .is_some_and(|s| s.actor == root)
                && !self.equipment.iter().any(|e| &e.id == id)
            {
                world.entity_mut(item).remove::<HumanSocket>();
            }
        }
        for item in &self.equipment {
            let entity = ids
                .get(&item.id)
                .copied()
                .unwrap_or_else(|| world.spawn(item.id.clone()).id());
            let mut socket = HumanSocket::new(root, &item.name, transform(item.grip));
            socket.role = item.role;
            world.entity_mut(entity).insert(socket);
        }
        crate::sockets::rebind_sockets(world, root);
        Ok(())
    }
}

/// Run after takeover and action dispatch, before the first restored pose. The clock
/// stays still through the frame that installs the saved event cursors.
pub(super) fn finish_restores(world: &mut World) {
    let roots: Vec<_> = world
        .query_filtered::<Entity, With<HumanRestoring>>()
        .iter(world)
        .collect();
    for root in roots {
        let saved = &world.get::<HumanRestoring>(root).unwrap().0;
        let ready = saved.ready(world, root);
        if matches!(ready, Ok(false)) {
            continue;
        }
        let saved = world.entity_mut(root).take::<HumanRestoring>().unwrap().0;
        if let Err(e) = ready.and_then(|_| saved.apply(world, root)) {
            world.entity_mut(root).insert(HumanRestoreFailed(e));
        }
    }
}

//! The actions of an actor as host data: a clip, a mask, fades, a rate and named markers.
use super::actions::HumanActions;
use bevy::prelude::*;
use human_core::AssetId;
use std::sync::Arc;

/// The time in seconds that the layer of an action takes to come in, unless the action says
/// otherwise. It is the value that the first part of an action uses by default.
pub const DEFAULT_FADE_IN: f32 = 0.1;
/// The time in seconds that the layer of an action takes to go out, unless the action says
/// otherwise.
pub const DEFAULT_FADE_OUT: f32 = 0.2;

/// Which joints an action moves.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum HumanActionMask {
    /// The spine from its first joint up, and everything on it: the arms, the hands and the
    /// head. The legs, the pelvis and the root keep following the locomotion. The mask comes
    /// from the hierarchy and the roles of the rig, see
    /// [`JointRoleMap::upper_body_mask`](human_core::rig::JointRoleMap::upper_body_mask).
    #[default]
    UpperBody,
    /// Every canonical joint. The root joint keeps its place over the actor, as in the clips of
    /// the locomotion, so the action never moves the body.
    WholeBody,
}

/// A named place in the clip of an action, in seconds of the clip. The plugin delivers it as a
/// [`HumanAnimationEventKind::Marker`](crate::HumanAnimationEventKind::Marker) when the action
/// plays over it. It is host data: the packs hold no markers.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanActionMarker {
    pub name: Arc<str>,
    /// The time in the clip in seconds, before the rate. It must be in `0..=duration` for a clip
    /// that plays once and in `0..duration` for a looping one; another marker is listed in
    /// [`HumanActionClips::problems`](crate::HumanActionClips::problems) and never delivered.
    pub time: f32,
}

/// One action: a clip that plays over the locomotion of an actor with a mask, and the markers
/// in it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HumanAction {
    /// The name that the host plays the action by. The names of a set are unique.
    pub name: Arc<str>,
    /// The clip. Use an `in_place` clip: the game moves the actor.
    pub clip: AssetId,
    /// The joints that the action moves.
    pub mask: HumanActionMask,
    /// The time in seconds that the action takes to come in, from the first tick on. 0 starts it
    /// at once.
    pub fade_in: f32,
    /// The time in seconds before the end of a clip that plays once in which the action goes
    /// out, and the time that an action that is interrupted takes to go out. 0 ends it at once.
    pub fade_out: f32,
    /// The seconds of the clip for each second of the clock. It must be a positive number.
    pub rate: f32,
    /// A looping action starts again at its end and never completes: only an interrupt ends it.
    pub looping: bool,
    /// The markers, in any order.
    pub markers: Vec<HumanActionMarker>,
}

impl HumanAction {
    /// An action of the upper body that plays once at the pace of its clip, with the default
    /// fades.
    pub fn new(name: impl Into<Arc<str>>, clip: AssetId) -> Self {
        Self {
            name: name.into(),
            clip,
            mask: HumanActionMask::UpperBody,
            fade_in: DEFAULT_FADE_IN,
            fade_out: DEFAULT_FADE_OUT,
            rate: 1.0,
            looping: false,
            markers: Vec::new(),
        }
    }

    /// An action with the `in_place` clip of the UAL package of this library, for example
    /// `HumanAction::ual("attack", "Sword_Attack")`.
    pub fn ual(name: impl Into<Arc<str>>, clip: &str) -> Self {
        let clip =
            AssetId::new(format!("ual.core/animations/in_place/{clip}")).expect("a valid clip id");
        Self::new(name, clip)
    }

    /// The action with a mask.
    pub fn with_mask(mut self, mask: HumanActionMask) -> Self {
        self.mask = mask;
        self
    }

    /// The action with the fades in seconds.
    pub fn with_fades(mut self, fade_in: f32, fade_out: f32) -> Self {
        self.fade_in = fade_in;
        self.fade_out = fade_out;
        self
    }

    /// The action with a rate.
    pub fn with_rate(mut self, rate: f32) -> Self {
        self.rate = rate;
        self
    }

    /// The action that starts again at its end.
    pub fn looped(mut self) -> Self {
        self.looping = true;
        self
    }

    /// The action with a marker at `time` seconds of its clip.
    pub fn with_marker(mut self, name: impl Into<Arc<str>>, time: f32) -> Self {
        self.markers.push(HumanActionMarker {
            name: name.into(),
            time,
        });
        self
    }

    /// The fade in as a time in seconds that cannot be negative or not a number.
    pub(crate) fn fade_in_secs(&self) -> f64 {
        sound(self.fade_in)
    }

    /// The fade out as a time in seconds that cannot be negative or not a number.
    pub(crate) fn fade_out_secs(&self) -> f64 {
        sound(self.fade_out)
    }
}

/// A time that is a number and not negative, or 0.
fn sound(seconds: f32) -> f64 {
    if seconds.is_finite() {
        f64::from(seconds.max(0.0))
    } else {
        0.0
    }
}

/// The actions that an actor can play, by name. This is host data on the root: the plugin never
/// writes it and a rebuild keeps it. Inserting it brings the [`HumanActions`] that play them.
///
/// The plugin prepares the clips for the body of the actor on a task, and keeps the result in a
/// [`HumanActionClips`](crate::HumanActionClips). Change the set to prepare it again.
#[derive(Component, Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(HumanActions)]
pub struct HumanActionSet {
    actions: Vec<HumanAction>,
}

impl HumanActionSet {
    /// A set without actions.
    pub fn new() -> Self {
        Self::default()
    }

    /// The upper-body actions with the UAL clips of this library, without markers: `sword_attack`
    /// (Sword_Attack), `sword_attack_standing` (Sword_Attack_Standing), `punch` (Punch_Jab),
    /// `hit_chest` (Hit_Chest) and `interact` (Interact). Add the markers that your game needs
    /// with [`Self::get_mut`] or replace an action with [`Self::with`].
    pub fn ual() -> Self {
        Self::new()
            .with(HumanAction::ual("sword_attack", "Sword_Attack"))
            .with(HumanAction::ual(
                "sword_attack_standing",
                "Sword_Attack_Standing",
            ))
            .with(HumanAction::ual("punch", "Punch_Jab"))
            .with(HumanAction::ual("hit_chest", "Hit_Chest"))
            .with(HumanAction::ual("interact", "Interact"))
    }

    /// Adds an action. An action of the same name is replaced.
    pub fn set(&mut self, action: HumanAction) {
        match self
            .actions
            .iter_mut()
            .find(|have| have.name == action.name)
        {
            Some(have) => *have = action,
            None => self.actions.push(action),
        }
    }

    /// The set with an action added, see [`Self::set`].
    pub fn with(mut self, action: HumanAction) -> Self {
        self.set(action);
        self
    }

    /// Removes the action with a name. An action that is playing then ends with
    /// [`HumanActionCancel::Removed`](crate::HumanActionCancel::Removed) as soon as the plugin
    /// has prepared the set without it.
    pub fn remove(&mut self, name: &str) -> Option<HumanAction> {
        let index = self
            .actions
            .iter()
            .position(|action| &*action.name == name)?;
        Some(self.actions.remove(index))
    }

    /// The action with a name.
    pub fn get(&self, name: &str) -> Option<&HumanAction> {
        self.actions.iter().find(|action| &*action.name == name)
    }

    /// The action with a name, to change it.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut HumanAction> {
        self.actions.iter_mut().find(|action| &*action.name == name)
    }

    /// The actions, in the order in which they were added.
    pub fn iter(&self) -> impl Iterator<Item = &HumanAction> {
        self.actions.iter()
    }

    /// The number of actions.
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// Whether the set has no action.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_has_the_default_fades_and_a_builder() {
        let action = HumanAction::ual("attack", "Sword_Attack")
            .with_marker("hit", 0.4)
            .with_marker("end", 0.9)
            .with_rate(1.5)
            .with_fades(0.0, 0.3)
            .with_mask(HumanActionMask::WholeBody)
            .looped();
        assert_eq!(&*action.name, "attack");
        assert_eq!(
            action.clip.as_str(),
            "ual.core/animations/in_place/Sword_Attack"
        );
        assert_eq!(action.markers.len(), 2);
        assert_eq!(
            (action.rate, action.fade_in, action.fade_out, action.looping),
            (1.5, 0.0, 0.3, true)
        );
        assert_eq!(action.mask, HumanActionMask::WholeBody);
        let plain = HumanAction::ual("punch", "Punch_Jab");
        assert_eq!(plain.mask, HumanActionMask::UpperBody);
        assert_eq!(
            (plain.fade_in, plain.fade_out, plain.rate),
            (DEFAULT_FADE_IN, DEFAULT_FADE_OUT, 1.0)
        );
        // A fade that is negative or not a number is no fade.
        let bad = plain.with_fades(-1.0, f32::NAN);
        assert_eq!((bad.fade_in_secs(), bad.fade_out_secs()), (0.0, 0.0));
    }

    #[test]
    fn a_set_keeps_unique_names_and_the_order_of_its_actions() {
        let mut set = HumanActionSet::ual();
        assert_eq!(set.len(), 5);
        assert!(set.iter().all(|action| {
            action
                .clip
                .as_str()
                .starts_with("ual.core/animations/in_place/")
        }));
        let before = set.iter().map(|a| a.name.to_string()).collect::<Vec<_>>();
        // The same name replaces the action in its place.
        set.set(HumanAction::ual("punch", "Punch_Cross").with_marker("hit", 0.2));
        assert_eq!(set.len(), 5);
        let after = set.iter().map(|a| a.name.to_string()).collect::<Vec<_>>();
        assert_eq!(before, after);
        assert_eq!(set.get("punch").unwrap().markers.len(), 1);
        set.get_mut("interact").unwrap().rate = 2.0;
        assert_eq!(set.get("interact").unwrap().rate, 2.0);
        assert!(set.remove("interact").is_some());
        assert!(set.remove("interact").is_none());
        assert!(set.get("interact").is_none());
        assert_eq!(set.len(), 4);
        assert!(HumanActionSet::new().is_empty());
    }
}

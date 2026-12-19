//! Preparing the clips of an action set for the body of an actor, off the main thread. It
//! mirrors `prepare.rs` for the motion set: a task belongs to one generation of the skeleton and
//! one value of the set, and the previous [`HumanActionClips`] stay in use until the new ones are
//! ready. `HumanPackageRegistry::adapted_clip` caches the clips, so a set that changes only a
//! marker or a fade is prepared again from the cache.
use super::{
    action::{HumanAction, HumanActionMask, HumanActionSet},
    character::HumanCharacter,
};
use crate::{HumanInspection, HumanPackageRegistry, HumanSkeleton};
use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
use human_core::animation::AdaptedClip;
use std::sync::Arc;

/// Why an action of a set has no clip to play, or why a part of it is not used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HumanActionProblemKind {
    /// The registry could not give the clip for the body of the actor, for example because the
    /// pinned package does not have it, or the clip has no duration. The text has the clip id
    /// and the reason. The action cannot play.
    Clip(String),
    /// The rate is not a positive number. The action cannot play.
    Rate,
    /// The action asks for the upper body and the roles of the rig give no spine. The action
    /// cannot play. [`HumanActionMask::WholeBody`] needs no spine.
    Mask,
    /// A marker is not a time inside the clip, see
    /// [`HumanActionMarker::time`](crate::HumanActionMarker::time). The text is its name. The
    /// marker is never delivered; the action plays.
    Marker(String),
}

/// A part of an action set that is not fully ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HumanActionProblem {
    pub action: Arc<str>,
    pub kind: HumanActionProblemKind,
}

/// An action that can play: its definition, its adapted clip, its mask and its markers.
pub(crate) struct ReadyAction<'a> {
    pub action: &'a HumanAction,
    pub clip: &'a AdaptedClip,
    pub mask: &'a [f32],
    /// The time of each marker in seconds, in the order of [`HumanAction::markers`]. A marker
    /// that is not a time inside the clip has the time NaN.
    pub marker_times: &'a [f64],
}

/// The actions of a [`HumanActionSet`], adapted to the body of one generation of the skeleton.
/// The plugin writes it when the preparation of the set is done and replaces it when the set or
/// the skeleton changes. It stays on the root through a rebuild, with the `generation` that it
/// was made for.
///
/// An action whose clip the package does not have, or that has no usable rate or mask, is absent:
/// a play of it is refused, and the reason is in [`Self::problems`]. The running actions
/// use these clips by name, so after a rebuild they go on with the clips of the new body once
/// these are ready.
#[derive(Component, Clone, Debug)]
pub struct HumanActionClips {
    /// The generation of the skeleton that the clips were adapted for.
    pub generation: u64,
    set: HumanActionSet,
    clips: Vec<Option<Arc<AdaptedClip>>>,
    marker_times: Vec<Vec<f64>>,
    upper: Option<Arc<[f32]>>,
    whole: Arc<[f32]>,
    problems: Vec<HumanActionProblem>,
}

impl HumanActionClips {
    /// The set that these clips were prepared from.
    pub fn set(&self) -> &HumanActionSet {
        &self.set
    }

    /// Whether the action can play.
    pub fn is_ready(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// The adapted clip of an action, or `None` when the action is absent. Read its duration to
    /// place a marker.
    pub fn clip(&self, name: &str) -> Option<&Arc<AdaptedClip>> {
        let index = self.index(name)?;
        self.clips[index].as_ref()
    }

    /// What does not work in the set. A problem of a marker leaves the action ready.
    pub fn problems(&self) -> &[HumanActionProblem] {
        &self.problems
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.set.iter().position(|action| &*action.name == name)
    }

    /// The action with its clip, mask and markers, when it can play.
    pub(crate) fn get(&self, name: &str) -> Option<ReadyAction<'_>> {
        let index = self.index(name)?;
        let action = self.set.iter().nth(index)?;
        let clip = self.clips[index].as_deref()?;
        let mask = match action.mask {
            HumanActionMask::UpperBody => self.upper.as_deref()?,
            HumanActionMask::WholeBody => &self.whole,
        };
        Some(ReadyAction {
            action,
            clip,
            mask,
            marker_times: &self.marker_times[index],
        })
    }

    /// Clips made in code for the tests, with the markers checked as the preparation does.
    #[cfg(test)]
    pub(crate) fn from_parts(
        generation: u64,
        set: HumanActionSet,
        clips: Vec<Option<Arc<AdaptedClip>>>,
        upper: Option<Arc<[f32]>>,
    ) -> Self {
        let mut prepared = Prepared {
            clips,
            marker_times: Vec::new(),
            upper,
            problems: Vec::new(),
        };
        prepared.check(&set);
        Self::from_prepared(generation, set, prepared)
    }

    fn from_prepared(generation: u64, set: HumanActionSet, prepared: Prepared) -> Self {
        Self {
            generation,
            set,
            whole: vec![
                1.0;
                prepared
                    .clips
                    .iter()
                    .flatten()
                    .find_map(|c| c.samples.first().map(Vec::len))
                    .unwrap_or_default()
            ]
            .into(),
            clips: prepared.clips,
            marker_times: prepared.marker_times,
            upper: prepared.upper,
            problems: prepared.problems,
        }
    }
}

/// The result of one preparation.
struct Prepared {
    /// The clip of each action of the set, in its order.
    clips: Vec<Option<Arc<AdaptedClip>>>,
    marker_times: Vec<Vec<f64>>,
    upper: Option<Arc<[f32]>>,
    problems: Vec<HumanActionProblem>,
}

impl Prepared {
    /// Checks the rates, the masks and the markers of the actions against their clips, and
    /// removes the clips of the actions that cannot play.
    fn check(&mut self, set: &HumanActionSet) {
        self.marker_times.clear();
        for (index, action) in set.iter().enumerate() {
            let mut problem = |kind| {
                self.problems.push(HumanActionProblem {
                    action: action.name.clone(),
                    kind,
                })
            };
            let Some(clip) = self.clips[index].clone() else {
                self.marker_times.push(Vec::new());
                continue;
            };
            let duration = f64::from(clip.duration);
            let mut usable = true;
            if !(action.rate.is_finite() && action.rate > 0.0) {
                problem(HumanActionProblemKind::Rate);
                usable = false;
            }
            if !(duration.is_finite() && duration > 0.0) {
                problem(HumanActionProblemKind::Clip(format!(
                    "{}: the clip has no duration",
                    action.clip
                )));
                usable = false;
            }
            if action.mask == HumanActionMask::UpperBody && self.upper.is_none() {
                problem(HumanActionProblemKind::Mask);
                usable = false;
            }
            let times = action
                .markers
                .iter()
                .map(|marker| {
                    let time = f64::from(marker.time);
                    let inside = time.is_finite()
                        && time >= 0.0
                        && if action.looping {
                            time < duration
                        } else {
                            time <= duration
                        };
                    if inside {
                        time
                    } else {
                        problem(HumanActionProblemKind::Marker(marker.name.to_string()));
                        f64::NAN
                    }
                })
                .collect();
            self.marker_times.push(times);
            if !usable {
                self.clips[index] = None;
            }
        }
    }
}

/// Adapts the clips of a set to the body of a human. It blocks: it reads the packages on a
/// cache miss. Run it on a task.
fn prepare(
    registry: &HumanPackageRegistry,
    human: &HumanInspection,
    set: &HumanActionSet,
) -> Prepared {
    let mut prepared = Prepared {
        clips: Vec::with_capacity(set.len()),
        marker_times: Vec::new(),
        upper: human
            .generated
            .rig
            .as_ref()
            .and_then(|rig| rig.upper_body_mask())
            .map(Arc::from),
        problems: Vec::new(),
    };
    for action in set.iter() {
        match registry.adapted_clip(human, &action.clip) {
            Ok(clip) => prepared.clips.push(Some(clip)),
            Err(error) => {
                prepared.clips.push(None);
                prepared.problems.push(HumanActionProblem {
                    action: action.name.clone(),
                    kind: HumanActionProblemKind::Clip(format!("{}: {error}", action.clip)),
                });
            }
        }
    }
    prepared.check(set);
    prepared
}

/// The task that prepares the action set of one root for one generation of its skeleton.
#[derive(Component)]
pub(super) struct HumanActionJob {
    pub(super) generation: u64,
    set: HumanActionSet,
    task: Task<Prepared>,
}

/// The data of a root that may need a preparation.
type Preparing = (
    Entity,
    &'static HumanActionSet,
    &'static HumanInspection,
    &'static HumanSkeleton,
    Option<&'static HumanActionClips>,
    Option<&'static HumanActionJob>,
);

/// Starts a task for each opted-in root whose action clips are not those of its set and
/// skeleton, and drops a task that its root no longer needs.
pub(super) fn start_action_preparation(
    mut commands: Commands,
    registry: Option<Res<HumanPackageRegistry>>,
    actors: Query<Preparing, With<HumanCharacter>>,
) {
    let (Some(registry), Some(pool)) = (registry, AsyncComputeTaskPool::try_get()) else {
        return;
    };
    for (entity, set, inspection, skeleton, clips, job) in &actors {
        let ready = clips
            .is_some_and(|clips| clips.generation == skeleton.generation && clips.set() == set);
        let running =
            job.is_some_and(|job| job.generation == skeleton.generation && job.set == *set);
        if ready {
            if job.is_some() {
                commands.entity(entity).remove::<HumanActionJob>();
            }
            continue;
        }
        if running {
            continue;
        }
        let (registry, inspection, task_set) = (registry.clone(), inspection.clone(), set.clone());
        let task = pool.spawn(async move { prepare(&registry, &inspection, &task_set) });
        commands.entity(entity).insert(HumanActionJob {
            generation: skeleton.generation,
            set: set.clone(),
            task,
        });
    }
}

/// Installs the result of a finished task, unless the set or the skeleton has moved on.
pub(super) fn finish_action_preparation(
    mut commands: Commands,
    mut jobs: Query<(
        Entity,
        &mut HumanActionJob,
        Option<&HumanActionSet>,
        Option<&HumanSkeleton>,
    )>,
) {
    for (entity, mut job, set, skeleton) in &mut jobs {
        let Some(prepared) = future::block_on(future::poll_once(&mut job.task)) else {
            continue;
        };
        commands.entity(entity).remove::<HumanActionJob>();
        let current = set.is_some_and(|set| *set == job.set)
            && skeleton.is_some_and(|skeleton| skeleton.generation == job.generation);
        if current {
            commands
                .entity(entity)
                .insert(HumanActionClips::from_prepared(
                    job.generation,
                    job.set.clone(),
                    prepared,
                ));
        }
    }
}

/// The roots that have something of the action layer but no longer all that it needs.
type Released = (
    Or<(With<HumanActionClips>, With<HumanActionJob>)>,
    Or<(Without<HumanActionSet>, Without<HumanCharacter>)>,
);

/// Takes the prepared clips and the task from a root whose action set or opt-in went away. The
/// state of its actions stays, and an action that runs then ends as removed.
pub(super) fn release_actions(mut commands: Commands, released: Query<Entity, Released>) {
    for entity in &released {
        commands
            .entity(entity)
            .remove::<(HumanActionClips, HumanActionJob)>();
    }
}

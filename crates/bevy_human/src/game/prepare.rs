//! Preparing the clips of a motion set for the body of an actor, off the main thread.
//!
//! `HumanPackageRegistry::adapted_clip` reads the package and adapts the clip on a cache miss,
//! which blocks. The systems here run it on the `AsyncComputeTaskPool`. A task belongs to one
//! generation of the skeleton and one value of the set. When either changes, the task is
//! replaced; the previous [`HumanMotionClips`] stay in use until the new ones are ready.
use super::{
    character::HumanCharacter,
    locomotion::{DEFAULT_SPRINT_SPEED, Gaits, OneShots},
    playback::HumanGameDriven,
    set::{HumanMotionSet, LocomotionRole},
};
use crate::{HumanInspection, HumanPackageRegistry, HumanRootMotion, HumanSkeleton};
use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use futures_lite::future;
use human_core::{animation::AdaptedClip, rig::JointRole};
use std::sync::Arc;

const ROLES: usize = LocomotionRole::ALL.len();

/// Why a role of a set has no clip to show, or no measured speed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HumanMotionProblemKind {
    /// The set leaves the role empty.
    Empty,
    /// The registry could not give the clip for the body of the actor, for example because the
    /// pinned package does not have it. The text has the clip id and the error.
    Clip(String),
    /// The clip is ready, but the speed of its gait is unknown: its `speed_clip` failed or does
    /// not move over the ground. The text says why.
    Speed(String),
}

/// A role of the set that is not fully ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HumanMotionProblem {
    pub role: LocomotionRole,
    pub kind: HumanMotionProblemKind,
}

/// The clips of a [`HumanMotionSet`], adapted to the body of one generation of the skeleton,
/// and the measured speed of each moving role. The plugin writes it when the preparation of
/// the set is done and replaces it when the set or the skeleton changes. It stays on the root
/// through a rebuild, with the `generation` that it was made for.
///
/// A role that the set leaves empty, or whose clip the package does not have, is absent: the
/// actor then plays the role that [`LocomotionRole::fallback`] picks, see [`Self::resolve`],
/// and the reason is in [`Self::problems`]. An absent role never stops the actor.
#[derive(Component, Clone, Debug)]
pub struct HumanMotionClips {
    /// The generation of the skeleton that the clips were adapted for.
    pub generation: u64,
    set: HumanMotionSet,
    clips: [Option<Arc<AdaptedClip>>; ROLES],
    speeds: [Option<f32>; ROLES],
    leads: [f32; ROLES],
    problems: Vec<HumanMotionProblem>,
}

impl HumanMotionClips {
    /// The clips with the leads measured from them, for tests with clips made in code.
    #[cfg(test)]
    pub(crate) fn from_parts(
        generation: u64,
        set: HumanMotionSet,
        clips: [Option<Arc<AdaptedClip>>; ROLES],
        speeds: [Option<f32>; ROLES],
        problems: Vec<HumanMotionProblem>,
    ) -> Self {
        let leads = leads_of(
            &clips,
            human_core::profile::UAL1
                .roles
                .joint_index(JointRole::LeftFoot, human_core::profile::UAL1.names),
        );
        Self {
            generation,
            set,
            clips,
            speeds,
            leads,
            problems,
        }
    }

    /// The set that these clips were prepared from.
    pub fn set(&self) -> &HumanMotionSet {
        &self.set
    }

    /// The adapted clip of a role, or `None` when the role is absent.
    pub fn clip(&self, role: LocomotionRole) -> Option<&Arc<AdaptedClip>> {
        self.clips[role.index()].as_ref()
    }

    /// Whether the role has a clip.
    pub fn is_ready(&self, role: LocomotionRole) -> bool {
        self.clips[role.index()].is_some()
    }

    /// Whether at least one role has a clip.
    pub fn any_ready(&self) -> bool {
        self.clips.iter().any(Option::is_some)
    }

    /// The measured speed of the gait of a role in m/s: the distance per cycle of its
    /// `speed_clip` on this body, divided by the duration. `None` when it is not known.
    pub fn speed(&self, role: LocomotionRole) -> Option<f32> {
        self.speeds[role.index()]
    }

    /// The roles that have no clip, in the order of [`LocomotionRole::ALL`].
    pub fn missing(&self) -> impl Iterator<Item = LocomotionRole> + '_ {
        LocomotionRole::ALL
            .into_iter()
            .filter(|role| !self.is_ready(*role))
    }

    /// Where the left foot of the clip of a moving role comes down, as a share of its cycle in
    /// `0..1` ([`AdaptedClip::contact_phase`]). The plugin samples each moving clip at the shared
    /// phase plus its lead, so the left foot of each comes down at the phase 0 and the feet of all
    /// of them are in step. It is 0 for a role without a clip, for a role that does not move, and
    /// for a clip whose feet do not step.
    pub fn lead(&self, role: LocomotionRole) -> f32 {
        self.leads[role.index()]
    }

    /// Why a role has no clip or no speed. An empty role of the set is listed too.
    pub fn problems(&self) -> &[HumanMotionProblem] {
        &self.problems
    }

    /// The role whose clip plays for a wanted role: the role itself when it has a clip, then the
    /// first of [`LocomotionRole::fallback`] that has one, then the first role of
    /// [`LocomotionRole::ALL`] that has one. `None` only when no role has a clip.
    pub fn resolve(&self, wanted: LocomotionRole) -> Option<LocomotionRole> {
        std::iter::once(wanted)
            .chain(wanted.fallback().iter().copied())
            .chain(LocomotionRole::ALL)
            .find(|role| self.is_ready(*role))
    }

    /// The speeds of the gaits that decide walk, run and sprint. A gait that is not measured
    /// has its default speed. There is a sprint only when the set has a sprint clip.
    pub fn gaits(&self) -> Gaits {
        let sprint = self.is_ready(LocomotionRole::Sprint).then(|| {
            self.speed(LocomotionRole::Sprint)
                .unwrap_or(DEFAULT_SPRINT_SPEED)
        });
        Gaits::new(
            self.speed(LocomotionRole::Walk),
            self.speed(LocomotionRole::Run),
            sprint,
        )
    }

    /// The length of the clips of the jump and the land. A role without a clip has none.
    pub fn shots(&self) -> OneShots {
        let length = |role| self.clip(role).map_or(0.0, |clip| clip.duration.max(0.0));
        OneShots {
            jump: length(LocomotionRole::Jump),
            land: length(LocomotionRole::Land),
        }
    }
}

/// The result of one preparation.
struct Prepared {
    clips: [Option<Arc<AdaptedClip>>; ROLES],
    speeds: [Option<f32>; ROLES],
    leads: [f32; ROLES],
    problems: Vec<HumanMotionProblem>,
}

/// The lead of the clip of each moving role, see [`HumanMotionClips::lead`].
fn leads_of(clips: &[Option<Arc<AdaptedClip>>; ROLES], left: Option<usize>) -> [f32; ROLES] {
    LocomotionRole::ALL.map(|role| match (&clips[role.index()], left) {
        (Some(clip), Some(left)) if role.moving() => clip.contact_phase(left).unwrap_or(0.0),
        _ => 0.0,
    })
}

/// Adapts the clips of a set to the body of a human. It blocks: it reads the packages on a
/// cache miss. Run it on a task.
fn prepare(
    registry: &HumanPackageRegistry,
    human: &HumanInspection,
    set: &HumanMotionSet,
) -> Prepared {
    let mut prepared = Prepared {
        clips: std::array::from_fn(|_| None),
        speeds: [None; ROLES],
        leads: [0.0; ROLES],
        problems: Vec::new(),
    };
    for role in LocomotionRole::ALL {
        let mut problem = |kind| prepared.problems.push(HumanMotionProblem { role, kind });
        let Some(entry) = set.get(role) else {
            problem(HumanMotionProblemKind::Empty);
            continue;
        };
        match registry.adapted_clip(human, &entry.clip) {
            Ok(clip) => prepared.clips[role.index()] = Some(clip),
            Err(error) => {
                problem(HumanMotionProblemKind::Clip(format!(
                    "{}: {error}",
                    entry.clip
                )));
                continue;
            }
        }
        let Some(speed_clip) = entry.speed_clip.as_ref() else {
            continue;
        };
        let measured = registry
            .adapted_clip(human, speed_clip)
            .map_err(|error| error.to_string())
            .and_then(|clip| {
                clip.gait_speed()
                    .ok_or_else(|| format!("{speed_clip} does not move over the ground"))
            });
        match measured {
            Ok(speed) => prepared.speeds[role.index()] = Some(speed),
            Err(error) => problem(HumanMotionProblemKind::Speed(error)),
        }
    }
    prepared.leads = leads_of(
        &prepared.clips,
        human
            .generated
            .rig
            .as_ref()
            .and_then(|r| r.role_index(JointRole::LeftFoot)),
    );
    prepared
}

/// The task that prepares the set of one root for one generation of its skeleton.
#[derive(Component)]
pub(super) struct HumanMotionJob {
    pub(super) generation: u64,
    set: HumanMotionSet,
    task: Task<Prepared>,
}

/// The data of a root that may need a preparation.
type Preparing = (
    Entity,
    &'static HumanMotionSet,
    &'static HumanInspection,
    &'static HumanSkeleton,
    Option<&'static HumanMotionClips>,
    Option<&'static HumanMotionJob>,
);

/// Starts a task for each opted-in root whose clips are not those of its set and skeleton, and
/// drops a task that its root no longer needs.
pub(super) fn start_preparation(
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
                commands.entity(entity).remove::<HumanMotionJob>();
            }
            continue;
        }
        if running {
            continue;
        }
        let (registry, inspection, task_set) = (registry.clone(), inspection.clone(), set.clone());
        let task = pool.spawn(async move { prepare(&registry, &inspection, &task_set) });
        commands.entity(entity).insert(HumanMotionJob {
            generation: skeleton.generation,
            set: set.clone(),
            task,
        });
    }
}

/// Installs the result of a finished task, unless the set or the skeleton has moved on.
pub(super) fn finish_preparation(
    mut commands: Commands,
    mut jobs: Query<(
        Entity,
        &mut HumanMotionJob,
        Option<&HumanMotionSet>,
        Option<&HumanSkeleton>,
    )>,
) {
    for (entity, mut job, set, skeleton) in &mut jobs {
        let Some(prepared) = future::block_on(future::poll_once(&mut job.task)) else {
            continue;
        };
        commands.entity(entity).remove::<HumanMotionJob>();
        let current = set.is_some_and(|set| *set == job.set)
            && skeleton.is_some_and(|skeleton| skeleton.generation == job.generation);
        if current {
            commands.entity(entity).insert(HumanMotionClips {
                generation: job.generation,
                set: job.set.clone(),
                clips: prepared.clips,
                speeds: prepared.speeds,
                leads: prepared.leads,
                problems: prepared.problems,
            });
        }
    }
}

/// The roots with ready clips: whether they are driven, and whether they have a root motion.
type Owned = (
    Entity,
    &'static HumanMotionClips,
    Has<HumanGameDriven>,
    Has<HumanRootMotion>,
);

/// The roots that have something of the game layer but no longer all that it needs.
type Released = (
    Or<(
        With<HumanGameDriven>,
        With<HumanMotionClips>,
        With<HumanMotionJob>,
    )>,
    Or<(Without<HumanMotionSet>, Without<HumanCharacter>)>,
);

/// Keeps the pose ownership of each root in line with its clips: a root with a ready clip is
/// driven by the game layer, and a root whose set, clips or opt-in went away gets its recipe
/// clip back.
pub(super) fn update_ownership(
    mut commands: Commands,
    ready: Query<Owned, (With<HumanCharacter>, With<HumanMotionSet>)>,
    released: Query<Entity, Released>,
) {
    for (entity, clips, driven, has_root_motion) in &ready {
        if clips.any_ready() && !driven {
            commands.entity(entity).insert(HumanGameDriven);
        } else if !clips.any_ready() && driven {
            commands.entity(entity).remove::<HumanGameDriven>();
        }
        if clips.any_ready() && !has_root_motion {
            commands.entity(entity).insert(HumanRootMotion::default());
        }
    }
    for entity in &released {
        commands
            .entity(entity)
            .remove::<(HumanGameDriven, HumanMotionClips, HumanMotionJob)>();
    }
}

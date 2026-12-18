//! The playback of the prepared clips: one cursor for each clip of an actor, switching between
//! them with a short crossfade, and the one writer of the canonical joints of a driven actor.
use super::{locomotion::HumanLocomotion, prepare::HumanMotionClips, set::LocomotionRole};
use crate::{HumanRootMotion, HumanSkeleton};
use bevy::prelude::*;
use human_core::{
    animation::{AdaptedClip, ClipPlayback, blend_poses},
    recipe::RootMotion,
    rig::{LocalTransform, UAL1_JOINT_COUNT},
};
use std::sync::Arc;

const ROLES: usize = LocomotionRole::ALL.len();

/// The time in seconds in which a new role takes the pose over from the previous one.
pub const CROSSFADE_SECONDS: f32 = 0.15;

/// Marks a root whose canonical joints the game layer writes. The low-level
/// `HumanPlaybackSet::Animation` system skips such a root: its `HumanAnimation` does not
/// advance and does not write the joints, so that each joint has one writer.
///
/// The plugin inserts it when the root has a [`HumanCharacter`](crate::HumanCharacter), a
/// [`HumanMotionSet`](crate::HumanMotionSet) and at least one ready clip in its
/// [`HumanMotionClips`], and removes it when one of them goes away or no clip is ready. The root keeps
/// playing its recipe clip until then. The face layer is not affected: it writes the
/// supplementary joints only.
///
/// This marker is the first form of the pose ownership of a root. A later part of the game layer
/// replaces it with an owner that the host can take over.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HumanGameDriven;

/// The pose of one role is being left, and the pose of the next role replaces it.
#[derive(Clone, Copy, Debug)]
struct Fade {
    from: LocomotionRole,
    elapsed: f32,
}

/// The cursors of an actor: one [`ClipPlayback`] for each role, so two actors never share a time
/// and the clips of one actor keep their own times. It is on the root, comes with a
/// [`HumanMotionSet`](crate::HumanMotionSet), and survives a rebuild: a new generation of the
/// clips takes over the times of the cursors.
///
/// The plugin advances the cursor of the role that plays, and of the role that it is leaving
/// during the crossfade. The other cursors wait where they are. A switch between two looping
/// roles starts the new clip at the phase of the old one, so the feet do not jump. A switch to
/// the jump or the land starts the clip at its beginning.
#[derive(Component, Clone, Debug)]
pub struct HumanMotionPlayback {
    cursors: [ClipPlayback; ROLES],
    /// The clip that each cursor was last bound to.
    bound: [Option<Arc<AdaptedClip>>; ROLES],
    current: Option<LocomotionRole>,
    fade: Option<Fade>,
}

impl Default for HumanMotionPlayback {
    fn default() -> Self {
        Self {
            cursors: LocomotionRole::ALL.map(|role| {
                ClipPlayback::new(0.0, 1.0, role.looping(), false, RootMotion::InPlace)
            }),
            bound: std::array::from_fn(|_| None),
            current: None,
            fade: None,
        }
    }
}

impl HumanMotionPlayback {
    /// The role that plays now, or `None` before the first pose.
    pub fn current(&self) -> Option<LocomotionRole> {
        self.current
    }

    /// The role that the pose is leaving, while the crossfade lasts.
    pub fn leaving(&self) -> Option<LocomotionRole> {
        self.fade.map(|fade| fade.from)
    }

    /// The time of the cursor of a role in seconds, in the clip of that role.
    pub fn time(&self, role: LocomotionRole) -> f32 {
        self.cursors[role.index()].time
    }

    /// The cursor of a role.
    pub fn cursor(&self, role: LocomotionRole) -> &ClipPlayback {
        &self.cursors[role.index()]
    }

    /// Binds each cursor to the clip that its role has now. A cursor whose clip was adapted
    /// again for a new body keeps its time. A cursor whose role has another clip starts again.
    fn bind(&mut self, clips: &HumanMotionClips) {
        for role in LocomotionRole::ALL {
            let index = role.index();
            let Some(clip) = clips.clip(role) else {
                self.bound[index] = None;
                continue;
            };
            let time = match self.bound[index].as_ref() {
                Some(bound) if Arc::ptr_eq(bound, clip) => continue,
                Some(bound) if bound.id == clip.id => self.cursors[index].time,
                _ => 0.0,
            };
            self.cursors[index].seek_in(clip, time);
            self.bound[index] = Some(Arc::clone(clip));
        }
    }

    /// Changes the role that plays. The new cursor takes the phase of the old one when both
    /// loop, and starts at its beginning otherwise.
    fn switch(&mut self, role: LocomotionRole, clips: &HumanMotionClips) {
        let Some(clip) = clips.clip(role) else {
            return;
        };
        let from = self.current.filter(|from| clips.is_ready(*from));
        let phase = from
            .filter(|from| from.looping() && role.looping())
            .and_then(|from| {
                let duration = clips.clip(from)?.duration;
                (duration > 1e-6).then(|| self.cursors[from.index()].time / duration)
            });
        let start = phase.map_or(0.0, |phase| phase * clip.duration);
        self.cursors[role.index()].seek_in(clip, start);
        self.fade = from.map(|from| Fade { from, elapsed: 0.0 });
        self.current = Some(role);
    }

    /// Plays `role` for `dt` seconds and returns the pose of the canonical joints. The clip of
    /// the role must be ready; otherwise it returns `None` and changes nothing.
    pub(crate) fn play(
        &mut self,
        role: LocomotionRole,
        clips: &HumanMotionClips,
        dt: f32,
    ) -> Option<Vec<LocalTransform>> {
        clips.clip(role)?;
        self.bind(clips);
        if self.current != Some(role) {
            self.switch(role, clips);
        }
        let clip = clips.clip(role)?;
        let incoming = self.cursors[role.index()].advance(clip, dt).local;
        let Some(mut fade) = self.fade else {
            return Some(incoming);
        };
        fade.elapsed += dt.max(0.0);
        let weight = (fade.elapsed / CROSSFADE_SECONDS).min(1.0);
        let outgoing = clips
            .clip(fade.from)
            .map(|clip| self.cursors[fade.from.index()].advance(clip, dt).local);
        self.fade = (weight < 1.0).then_some(fade);
        Some(match outgoing {
            Some(outgoing) => blend_poses(&outgoing, &incoming, weight),
            None => incoming,
        })
    }
}

/// The data that the game layer needs of a driven actor.
type Driven = (
    &'static HumanLocomotion,
    &'static HumanMotionClips,
    &'static HumanSkeleton,
    &'static mut HumanMotionPlayback,
    Option<&'static mut HumanRootMotion>,
);

/// Advances the cursors of each driven actor, and writes its canonical joints and its
/// [`HumanRootMotion`]. The joints are the only ones that `update_animations` would write; it
/// skips these actors.
///
/// The clips are in place, so the root motion has no offset and no step.
pub(super) fn play_motion(
    time: Res<Time>,
    mut actors: Query<Driven, With<HumanGameDriven>>,
    mut transforms: Query<&mut Transform>,
) {
    let dt = time.delta_secs();
    for (locomotion, clips, skeleton, mut playback, root_motion) in &mut actors {
        let Some(role) = locomotion.playing else {
            continue;
        };
        let Some(pose) = playback.play(role, clips, dt) else {
            continue;
        };
        if let Some(mut root_motion) = root_motion
            && (!root_motion.delta.is_identity() || !root_motion.step.is_identity())
        {
            *root_motion = HumanRootMotion::default();
        }
        let count = pose.len().min(skeleton.joints.len()).min(UAL1_JOINT_COUNT);
        for index in 0..count {
            if let Ok(mut transform) = transforms.get_mut(skeleton.joints[index]) {
                *transform = Transform::from_matrix(pose[index].matrix());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::set::HumanMotionSet;
    use human_core::{AssetId, ContentDigest, Vec3, animation::ClipVariant};

    /// A clip of `duration` seconds in which the joint 1 is at `x` at the start and at
    /// `x + duration` at the end, so the pose shows the time of the cursor.
    fn clip(name: &str, duration: f32, x: f32) -> Arc<AdaptedClip> {
        let samples = [0.0, duration]
            .map(|time| {
                let mut local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
                local[1].translation = Vec3::new(x + time, 0.0, 0.0);
                local
            })
            .to_vec();
        Arc::new(AdaptedClip {
            id: AssetId::new(format!("test.core/animations/in_place/{name}")).unwrap(),
            source_name: name.into(),
            variant: ClipVariant::InPlace,
            source_digest: ContentDigest::of(name.as_bytes()),
            rig_signature: ContentDigest::of(b"rig"),
            adapter_version: 1,
            duration,
            times: vec![0.0, duration],
            samples,
            rest_root: LocalTransform::default(),
        })
    }

    fn clips(entries: &[(LocomotionRole, Arc<AdaptedClip>)]) -> HumanMotionClips {
        let mut ready: [Option<Arc<AdaptedClip>>; ROLES] = std::array::from_fn(|_| None);
        for (role, clip) in entries {
            ready[role.index()] = Some(Arc::clone(clip));
        }
        HumanMotionClips::from_parts(1, HumanMotionSet::new(), ready, [None; ROLES], Vec::new())
    }

    fn x(pose: &[LocalTransform]) -> f32 {
        pose[1].translation.x
    }

    #[test]
    fn two_playbacks_keep_their_own_times() {
        let set = clips(&[
            (LocomotionRole::Idle, clip("Idle", 2.0, 0.0)),
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
        ]);
        let mut a = HumanMotionPlayback::default();
        let mut b = HumanMotionPlayback::default();
        a.play(LocomotionRole::Walk, &set, 0.25).unwrap();
        b.play(LocomotionRole::Idle, &set, 0.5).unwrap();
        a.play(LocomotionRole::Walk, &set, 0.25).unwrap();
        assert!((a.time(LocomotionRole::Walk) - 0.5).abs() < 1e-5);
        assert!((b.time(LocomotionRole::Idle) - 0.5).abs() < 1e-5);
        assert_eq!(a.time(LocomotionRole::Idle), 0.0);
        assert_eq!(b.time(LocomotionRole::Walk), 0.0);
        assert_eq!(a.current(), Some(LocomotionRole::Walk));
        assert_eq!(b.current(), Some(LocomotionRole::Idle));
    }

    #[test]
    fn a_switch_keeps_the_phase_of_a_loop_and_crossfades() {
        let set = clips(&[
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::Run, clip("Run", 0.5, 200.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        playback.play(LocomotionRole::Walk, &set, 0.5).unwrap();
        assert!(playback.leaving().is_none());
        // Half way through the walk, the run starts half way through its own clip.
        let first = playback.play(LocomotionRole::Run, &set, 0.0).unwrap();
        assert_eq!(playback.leaving(), Some(LocomotionRole::Walk));
        assert!((playback.time(LocomotionRole::Run) - 0.25).abs() < 1e-5);
        // The first pose of the crossfade is the old pose.
        assert!((x(&first) - 100.5).abs() < 1e-4, "{}", x(&first));
        // A part of the way through, the pose is between the two clips; at the end of it
        // only the new clip is left.
        let middle = playback
            .play(LocomotionRole::Run, &set, CROSSFADE_SECONDS * 0.5)
            .unwrap();
        assert!(x(&middle) > 100.0 && x(&middle) < 201.0);
        assert!(playback.leaving().is_some());
        let end = playback
            .play(LocomotionRole::Run, &set, CROSSFADE_SECONDS)
            .unwrap();
        assert!(playback.leaving().is_none());
        assert!((x(&end) - (200.0 + playback.time(LocomotionRole::Run))).abs() < 1e-4);
    }

    #[test]
    fn a_one_shot_starts_at_its_beginning_and_holds_its_last_pose() {
        let set = clips(&[
            (LocomotionRole::Walk, clip("Walk", 1.0, 100.0)),
            (LocomotionRole::Jump, clip("Jump", 0.4, 300.0)),
        ]);
        let mut playback = HumanMotionPlayback::default();
        playback.play(LocomotionRole::Walk, &set, 0.7).unwrap();
        playback.play(LocomotionRole::Jump, &set, 0.0).unwrap();
        assert_eq!(playback.time(LocomotionRole::Jump), 0.0);
        for _ in 0..10 {
            playback.play(LocomotionRole::Jump, &set, 0.1).unwrap();
        }
        // It stays at its end instead of wrapping.
        assert!((playback.time(LocomotionRole::Jump) - 0.4).abs() < 1e-5);
        // A second jump starts again.
        playback.play(LocomotionRole::Walk, &set, 0.1).unwrap();
        playback.play(LocomotionRole::Jump, &set, 0.0).unwrap();
        assert_eq!(playback.time(LocomotionRole::Jump), 0.0);
    }

    #[test]
    fn a_role_without_a_clip_plays_nothing_and_changes_nothing() {
        let set = clips(&[(LocomotionRole::Walk, clip("Walk", 1.0, 100.0))]);
        let mut playback = HumanMotionPlayback::default();
        assert!(playback.play(LocomotionRole::Run, &set, 0.1).is_none());
        assert_eq!(playback.current(), None);
    }

    #[test]
    fn clips_for_a_new_generation_keep_the_time() {
        let walk = clip("Walk", 1.0, 100.0);
        let mut playback = HumanMotionPlayback::default();
        let first = clips(&[(LocomotionRole::Walk, Arc::clone(&walk))]);
        playback.play(LocomotionRole::Walk, &first, 0.3).unwrap();
        // The same clip adapted again for a new body: a new `Arc`, the same id.
        let again = Arc::new(AdaptedClip {
            rig_signature: ContentDigest::of(b"other rig"),
            ..(*walk).clone()
        });
        let second = clips(&[(LocomotionRole::Walk, again)]);
        playback.play(LocomotionRole::Walk, &second, 0.1).unwrap();
        assert!((playback.time(LocomotionRole::Walk) - 0.4).abs() < 1e-5);
        // Another clip in the role starts at its beginning.
        let other = clips(&[(LocomotionRole::Walk, clip("Other", 1.0, 0.0))]);
        playback.play(LocomotionRole::Walk, &other, 0.1).unwrap();
        assert!((playback.time(LocomotionRole::Walk) - 0.1).abs() < 1e-5);
    }

    #[test]
    fn the_prepared_clips_resolve_absent_roles_along_the_chains() {
        let idle = clip("Idle", 1.0, 0.0);
        let walk = clip("Walk", 1.0, 0.0);
        let jump = clip("Jump", 1.0, 0.0);
        let set = clips(&[
            (LocomotionRole::Idle, idle),
            (LocomotionRole::Walk, walk),
            (LocomotionRole::Jump, jump),
        ]);
        use LocomotionRole::*;
        assert_eq!(set.resolve(Run), Some(Walk));
        assert_eq!(set.resolve(Sprint), Some(Walk));
        assert_eq!(set.resolve(StrafeLeft), Some(Walk));
        assert_eq!(set.resolve(Back), Some(Walk));
        assert_eq!(set.resolve(Fall), Some(Jump));
        assert_eq!(set.resolve(Land), Some(Idle));
        assert_eq!(set.resolve(Idle), Some(Idle));
        assert_eq!(set.missing().count(), 7);
        // Without an idle, a standing actor takes the walk; without a walk too, the first
        // ready role in order.
        let no_idle = clips(&[(Walk, clip("Walk", 1.0, 0.0))]);
        assert_eq!(no_idle.resolve(Idle), Some(Walk));
        let only_land = clips(&[(Land, clip("Land", 1.0, 0.0))]);
        assert_eq!(only_land.resolve(Run), Some(Land));
        let none = clips(&[]);
        assert_eq!(none.resolve(Idle), None);
        assert!(!none.any_ready());
    }
}

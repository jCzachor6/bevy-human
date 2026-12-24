//! Rest-relative native poses, UAL clip adaptation, and independent playback.
//!
//! The adapter never copies source translations onto fitted joints. Target rest
//! translations define every fitted bone length. A source translation moves a
//! fitted joint only by its scaled difference from the source rest pose. A static
//! source channel equal to the rest pose, and every static scale channel, is discarded.
//! The legs are solved for the feet: the ball of each foot takes the scaled path of that of the source.
//! Elbows and knees bend as hinges, and the collar bones follow the arms.
mod expression;
mod legs;
mod limbs;

pub use expression::changing_face;
pub(crate) use legs::bend;

use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, Quat, Vec3,
    profile::ual1::PELVIS_INDEX,
    reach::Hold,
    recipe::RootMotion,
    rig::{
        FittedRig, LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS,
        Ual1Profile, canonical_pose_source, source_bone_target,
    },
};
use glam::DVec3;
use std::collections::{BTreeMap, BTreeSet};

/// Bump whenever adapted output changes for the same source clip and fitted rig.
pub const ANIMATION_ADAPTER_VERSION: u32 = 7;
/// Source samples closer than this are treated as one time.
const TIME_TOLERANCE: f32 = 1e-6;
/// A translation or scale channel with a smaller value range is static.
const STATIC_CHANNEL_TOLERANCE: f32 = 1e-5;
/// A static translation channel this close to the source rest pose carries no offset.
const REST_OFFSET_TOLERANCE: f32 = 1e-4;

fn animation_error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanRig, "/pose/animation", message)
}

fn pose_error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanRig, "/pose", message)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipVariant {
    InPlace,
    RootMotion,
}

impl ClipVariant {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InPlace => "in_place",
            Self::RootMotion => "root_motion",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceTrackProperty {
    Translation,
    Rotation,
    Scale,
}

impl SourceTrackProperty {
    pub fn width(self) -> usize {
        if self == Self::Rotation { 4 } else { 3 }
    }
}

/// One imported TRS channel addressed by its canonical joint slot.
#[derive(Clone, Debug)]
pub struct SourceTrack {
    pub joint: usize,
    pub property: SourceTrackProperty,
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}

/// Source clip with source node indices already resolved to canonical joint slots.
#[derive(Clone, Debug)]
pub struct SourceClip {
    pub id: AssetId,
    pub source_name: String,
    pub variant: ClipVariant,
    pub source_digest: ContentDigest,
    pub duration: f32,
    pub tracks: Vec<SourceTrack>,
    /// When the hands hold those of a partner, in a clip for two humans.
    pub holds: Vec<Hold>,
}

impl SourceClip {
    pub fn validate(&self) -> HumanResult<()> {
        if self.tracks.is_empty() || !self.duration.is_finite() || self.duration <= 0.0 {
            return Err(animation_error("clip has no tracks or an invalid duration"));
        }
        let mut channels = BTreeSet::new();
        let mut max_time = 0.0f32;
        for track in &self.tracks {
            if track.joint >= UAL1_JOINT_COUNT
                || !channels.insert((track.joint, track.property))
                || track.times.is_empty()
                || track.times.len() * track.property.width() != track.values.len()
                || track
                    .times
                    .iter()
                    .any(|time| !time.is_finite() || *time < 0.0)
                || track.times.windows(2).any(|pair| pair[0] >= pair[1])
                || track.values.iter().any(|value| !value.is_finite())
            {
                return Err(animation_error("clip track is invalid"));
            }
            max_time = max_time.max(*track.times.last().unwrap());
        }
        if (max_time - self.duration).abs() > 1e-4 {
            return Err(animation_error(
                "clip duration differs from its sample range",
            ));
        }
        if !self.holds.iter().all(|hold| hold.is_valid(self.duration)) {
            return Err(animation_error("a hold lies outside of its clip"));
        }
        Ok(())
    }
}

/// One target-local pose sample for all canonical joints.
#[derive(Clone, Debug)]
pub struct ClipSample {
    pub local: Vec<LocalTransform>,
}

/// Playback-side root motion for `extract`. It is either an offset or a step.
///
/// An offset is the motion from the playback origin. Apply it to a stored origin, not to a
/// transform that moves: `translation = origin.translation + origin.rotation * offset.translation`
/// and `rotation = origin.rotation * offset.rotation`.
///
/// A step is the motion between two consecutive ticks, in the frame of the actor at the
/// earlier tick. Apply each step once to a controller:
/// `translation += rotation * step.translation` and then `rotation = rotation * step.rotation`.
///
/// With offsets `O(k)` and `O(0)` the identity, the step of tick `k` is `O(k-1)^-1 * O(k)`.
/// Its rotation is `R(k-1)^-1 * R(k)` and its translation is `R(k-1)^-1 * (T(k) - T(k-1))`.
/// So the steps compose to the offset: composing the steps `1..=k` with
/// `(T, R) * (T', R') = (T + R * T', R * R')` gives `O(k)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RootMotionDelta {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl RootMotionDelta {
    pub fn is_identity(self) -> bool {
        self.translation.length_squared() <= 1e-12
            && self.rotation.angle_between(Quat::IDENTITY) <= 1e-6
    }
}

/// A fitted clip. Target rest translations define every bone length.
#[derive(Clone, Debug)]
pub struct AdaptedClip {
    pub id: AssetId,
    pub source_name: String,
    pub variant: ClipVariant,
    pub source_digest: ContentDigest,
    pub rig_signature: ContentDigest,
    pub adapter_version: u32,
    pub duration: f32,
    pub times: Vec<f32>,
    pub samples: Vec<Vec<LocalTransform>>,
    pub rest_root: LocalTransform,
    pub holds: Vec<Hold>,
}

impl AdaptedClip {
    /// Move the arms of every sample out of a dressed body. The plugin does it in each frame; a
    /// file needs it in the clip.
    pub fn clear_arms(&mut self, outline: &crate::outline::Outline) {
        for sample in &mut self.samples {
            outline.clear(sample, None);
        }
    }

    fn interval(&self, time: f32) -> Option<(usize, usize, f32)> {
        let time = time.clamp(0., self.duration);
        if self.times.is_empty() {
            return None;
        }
        if time <= self.times[0] {
            return Some((0, 0, 0.));
        }
        if time >= *self.times.last().unwrap() {
            let last = self.samples.len() - 1;
            return Some((last, last, 0.));
        }
        let upper = self
            .times
            .partition_point(|candidate| *candidate <= time)
            .min(self.times.len() - 1);
        let lower = upper.saturating_sub(1);
        let start = self.times[lower];
        let end = self.times[upper];
        Some((
            lower,
            upper,
            if end > start {
                (time - start) / (end - start)
            } else {
                0.
            },
        ))
    }

    pub fn sample(&self, time: f32) -> ClipSample {
        let local = match self.interval(time) {
            None => Vec::new(),
            Some((a, b, _)) if a == b => self.samples[a].clone(),
            Some((a, b, t)) => blend_poses(&self.samples[a], &self.samples[b], t),
        };
        ClipSample { local }
    }

    /// Sample only the root. A motion step need not evaluate the display pose.
    pub fn root_at(&self, time: f32) -> LocalTransform {
        let Some((a, b, t)) = self.interval(time) else {
            return self.rest_root;
        };
        let Some((&left, &right)) = self.samples[a].first().zip(self.samples[b].first()) else {
            return self.rest_root;
        };
        if a == b {
            return left;
        }
        LocalTransform {
            translation: left.translation.lerp(right.translation, t),
            rotation: left.rotation.slerp(right.rotation, t).normalize(),
            scale: left.scale.lerp(right.scale, t),
        }
    }

    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// The distance in metres that the root joint covers over the ground in one cycle: the
    /// planar offset (`x` and `z`) from the pose at the start to the pose at the end. A clip
    /// of the `in_place` family has no such offset, so this is for a `root_motion` clip.
    pub fn cycle_distance(&self) -> f32 {
        let start = self.root_at(0.0).translation;
        let end = self.root_at(self.duration).translation;
        Vec3::new(end.x - start.x, 0.0, end.z - start.z).length()
    }

    /// The gait speed in m/s: the distance of one cycle divided by the duration. It is `None`
    /// for a clip that does not move the root over the ground (below 1 mm per cycle), and for
    /// a clip without a duration. Measure it on the `root_motion` clip of a gait, adapted to the
    /// body that walks, so a long-legged body has a faster gait than a short one.
    pub fn gait_speed(&self) -> Option<f32> {
        let distance = self.cycle_distance();
        (self.duration > 1e-6 && distance.is_finite() && distance > 1e-3)
            .then(|| distance / self.duration)
    }

    /// The phase in `0..1` at which the foot `joint` comes down in a cycle of the clip. `joint`
    /// is a canonical joint index, for example that of `foot_l`.
    ///
    /// The height is that of the joint in the space of the clip root, over one cycle. The foot is
    /// down while it is within a fifth of its rise above its lowest height, and the phase is the
    /// start of the longest such stretch, so a short dip of a swinging foot does not count. The
    /// start of the stance marks the step, not its middle: a walk stands longer on each foot than a
    /// run, so the middle of the stance would put a walk and a run out of step.
    ///
    /// It is `None` for a clip without a duration, for a joint that the clip lacks, and for a foot
    /// that rises by less than 1 cm, as in an idle.
    ///
    /// Sample every moving clip at `phase + contact_phase` of its cycle, and the foot of each comes
    /// down at the same phase.
    pub fn contact_phase(&self, joint: usize) -> Option<f32> {
        const SAMPLES: usize = 128;
        const MIN_RISE: f32 = 0.01;
        const DOWN: f32 = 0.2;
        if !(self.duration.is_finite() && self.duration > 1e-6) || self.samples.is_empty() {
            return None;
        }
        let heights = (0..SAMPLES)
            .map(|index| {
                let time = index as f32 / SAMPLES as f32 * self.duration;
                model_height(&self.sample(time).local, joint)
            })
            .collect::<Option<Vec<f32>>>()?;
        let (lowest, highest) = heights
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), height| {
                (low.min(*height), high.max(*height))
            });
        let rise = highest - lowest;
        if !rise.is_finite() || rise < MIN_RISE {
            return None;
        }
        let limit = lowest + DOWN * rise;
        let down = heights
            .iter()
            .map(|height| *height <= limit)
            .collect::<Vec<_>>();
        let mut longest: Option<(usize, usize)> = None;
        for start in 0..SAMPLES {
            if !down[start] || down[(start + SAMPLES - 1) % SAMPLES] {
                continue;
            }
            let length = (0..SAMPLES)
                .take_while(|step| down[(start + step) % SAMPLES])
                .count();
            if longest.is_none_or(|(_, best)| length > best) {
                longest = Some((start, length));
            }
        }
        longest.map(|(start, _)| start as f32 / SAMPLES as f32)
    }
}

/// The height of a canonical joint in the space of the clip root: the `y` of its position after
/// the transforms of its chain. `None` when the pose lacks the joint or a joint of its chain.
fn model_height(local: &[LocalTransform], joint: usize) -> Option<f32> {
    if joint >= UAL1_JOINT_COUNT {
        return None;
    }
    let mut chain = Vec::new();
    let mut current = Some(joint);
    while let Some(index) = current {
        chain.push(*local.get(index)?);
        current = UAL1_JOINT_PARENTS[index].map(|parent| parent as usize);
    }
    let point = chain
        .iter()
        .rev()
        .fold(crate::Mat4::IDENTITY, |model, transform| {
            model * transform.matrix()
        })
        .transform_point3(Vec3::ZERO);
    point.y.is_finite().then_some(point.y)
}

/// Blend any number of poses of canonical joints by weight. Each translation and each scale is
/// the weighted mean. Each rotation is the weighted sum of the rotations of the joint, each turned
/// to the sign that agrees with the sum so far, and then normalized. A pose whose weight is not a
/// positive number is left out, and the other weights are scaled to sum to 1. The result has the
/// joints that all of the included poses have. It is empty when no pose is included.
///
/// For two poses this is close to [`blend_poses`]; it is not the same at every weight, because the
/// rotations are summed and not interpolated along the arc.
pub fn blend_weighted(poses: &[(&[LocalTransform], f32)]) -> Vec<LocalTransform> {
    let included = poses
        .iter()
        .filter(|(_, weight)| weight.is_finite() && *weight > 0.0)
        .copied()
        .collect::<Vec<_>>();
    let total: f32 = included.iter().map(|(_, weight)| *weight).sum();
    if included.is_empty() || !(total.is_finite() && total > 0.0) {
        return Vec::new();
    }
    let joints = included
        .iter()
        .map(|(pose, _)| pose.len())
        .min()
        .unwrap_or(0);
    (0..joints)
        .map(|joint| {
            let first = included[0].0[joint].rotation;
            let mut translation = Vec3::ZERO;
            let mut scale = Vec3::ZERO;
            let mut sum = glam::Vec4::ZERO;
            for (pose, weight) in &included {
                let share = weight / total;
                let transform = pose[joint];
                translation += transform.translation * share;
                scale += transform.scale * share;
                let reference = if sum.length_squared() > 1e-12 {
                    sum
                } else {
                    glam::Vec4::from(first)
                };
                let rotation = glam::Vec4::from(transform.rotation);
                let rotation = if rotation.dot(reference) < 0.0 {
                    -rotation
                } else {
                    rotation
                };
                sum += rotation * share;
            }
            let rotation = if sum.is_finite() && sum.length_squared() > 1e-12 {
                Quat::from_vec4(sum).normalize()
            } else {
                first
            };
            LocalTransform {
                translation,
                rotation,
                scale,
            }
        })
        .collect()
}

/// Blend two poses of canonical joints: the translation and the scale are interpolated linearly
/// and the rotation by the shortest arc. A `weight` of 0 gives `from` and a weight of 1 gives
/// `to`; the weight is limited to `0..=1`. The result has the joints that both poses have.
pub fn blend_poses(
    from: &[LocalTransform],
    to: &[LocalTransform],
    weight: f32,
) -> Vec<LocalTransform> {
    let weight = if weight.is_finite() {
        weight.clamp(0.0, 1.0)
    } else {
        0.0
    };
    from.iter()
        .zip(to)
        .map(|(a, b)| LocalTransform {
            translation: a.translation.lerp(b.translation, weight),
            rotation: a.rotation.slerp(b.rotation, weight).normalize(),
            scale: a.scale.lerp(b.scale, weight),
        })
        .collect()
}

/// Layers the pose `over` on the pose `base`, joint by joint. A joint has the weight
/// `mask[joint] * weight`, each limited to `0..=1`: with a weight of 0 the joint of `base` stays
/// as it is, bit for bit; with 1 it becomes the joint of `over`; between them the translation and
/// the scale are interpolated linearly and the rotation by the shortest arc. A joint without a
/// mask value or without a joint in `over` stays as it is. A weight that is not a number leaves
/// the joint alone.
pub fn layer_masked(
    base: &mut [LocalTransform],
    over: &[LocalTransform],
    mask: &[f32],
    weight: f32,
) {
    let weight = if weight.is_finite() {
        weight.clamp(0.0, 1.0)
    } else {
        return;
    };
    for ((joint, over), mask) in base.iter_mut().zip(over).zip(mask) {
        let share = if mask.is_finite() {
            mask.clamp(0.0, 1.0) * weight
        } else {
            0.0
        };
        if share <= 0.0 {
            continue;
        }
        *joint = if share >= 1.0 {
            *over
        } else {
            LocalTransform {
                translation: joint.translation.lerp(over.translation, share),
                rotation: joint.rotation.slerp(over.rotation, share).normalize(),
                scale: joint.scale.lerp(over.scale, share),
            }
        };
    }
}

/// Adapt one source clip to the fitted canonical rig.
pub fn adapt_clip(
    profile: &Ual1Profile,
    clip: &SourceClip,
    rig: &FittedRig,
) -> HumanResult<AdaptedClip> {
    clip.validate()?;
    if profile.joint_names.len() != UAL1_JOINT_COUNT
        || profile.joint_parents.len() != UAL1_JOINT_COUNT
        || profile.source_rest_global.len() != UAL1_JOINT_COUNT
        || profile.source_rest_local.len() != UAL1_JOINT_COUNT
        || rig.bones.len() < UAL1_JOINT_COUNT
        || rig.rest_globals.len() < UAL1_JOINT_COUNT
        || rig.canonical_joints != UAL1_JOINT_COUNT
    {
        return Err(animation_error(
            "rig or profile does not contain canonical joints",
        ));
    }
    for index in 0..UAL1_JOINT_COUNT {
        if profile.joint_names[index] != rig.bones[index].name
            || profile.joint_parents[index] != rig.bones[index].parent
        {
            return Err(animation_error(
                "profile and fitted rig canonical slots differ",
            ));
        }
    }
    if clip.source_digest != profile.source_digest
        && clip.source_digest != profile.source_root_motion_digest
    {
        return Err(animation_error(
            "clip was imported from a different UAL source digest",
        ));
    }
    let legs = legs::Legs::new(profile, rig)?;
    let source_root = Quat::from_mat4(&profile.source_rest_global[0]).normalize();
    let mut channels: Vec<[Option<&SourceTrack>; 3]> = vec![[None, None, None]; UAL1_JOINT_COUNT];
    let mut times = Vec::new();
    for track in &clip.tracks {
        let slot = match track.property {
            SourceTrackProperty::Translation => 0,
            SourceTrackProperty::Rotation => 1,
            SourceTrackProperty::Scale => 2,
        };
        channels[track.joint][slot] = Some(track);
        times.extend(&track.times);
    }
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() <= TIME_TOLERANCE);
    if times.is_empty() {
        return Err(animation_error("clip has no sample times"));
    }
    let times = limbs::finer(&times, |joint, time| {
        channels[joint][1].map(|track| sample_rotation(track, time))
    });
    // A source offset must never replace a fitted rest length. A track moves its
    // joint only by the difference from the source rest pose. That difference can
    // change with time, or stay constant as for the pelvis of a seated clip.
    let dynamic_translation = channels
        .iter()
        .enumerate()
        .map(|(index, track)| {
            track[0].is_some_and(|track| {
                is_dynamic(track) || is_offset(track, profile.source_rest_local[index].translation)
            })
        })
        .collect::<Vec<_>>();
    let dynamic_scale = channels
        .iter()
        .map(|track| track[2].is_some_and(is_dynamic))
        .collect::<Vec<_>>();
    let source_place = |index: usize, time: f32| match channels[index][0] {
        Some(track) if dynamic_translation[index] => sample_vector(track, time).into(),
        _ => profile.source_rest_local[index].translation,
    };
    let mut source_locals = Vec::with_capacity(times.len());
    let mut source_globals = Vec::with_capacity(times.len());
    let mut source_steps = Vec::with_capacity(times.len());
    for time in &times {
        let source_local = (0..UAL1_JOINT_COUNT)
            .map(|index| {
                channels[index][1]
                    .map(|track| sample_rotation(track, *time))
                    .unwrap_or(profile.source_rest_local[index].rotation)
            })
            .collect::<Vec<_>>();
        let mut source_global = vec![Quat::IDENTITY; UAL1_JOINT_COUNT];
        let mut source_position = vec![Vec3::ZERO; UAL1_JOINT_COUNT];
        for index in 0..UAL1_JOINT_COUNT {
            let (parent, origin) = UAL1_JOINT_PARENTS[index]
                .map(|parent| {
                    (
                        source_global[parent as usize],
                        source_position[parent as usize],
                    )
                })
                .unwrap_or((profile.source_armature_rotation, Vec3::ZERO));
            source_global[index] = (parent * source_local[index]).normalize();
            source_position[index] = origin + parent * source_place(index, *time);
        }
        source_steps.push(legs::Steps::new(
            source_root,
            &source_global,
            &source_position,
        ));
        source_locals.push(source_local);
        source_globals.push(source_global);
    }
    limbs::hinge(&times, &mut source_globals);
    let shoulders = limbs::Shoulders::new(rig);
    let mut samples = Vec::with_capacity(times.len());
    for (key, time) in times.iter().enumerate() {
        let (source_local, source_global) = (&source_locals[key], &source_globals[key]);
        let mut target_global = vec![Quat::IDENTITY; UAL1_JOINT_COUNT];
        let mut target_local: Vec<LocalTransform> = Vec::with_capacity(UAL1_JOINT_COUNT);
        for index in 0..UAL1_JOINT_COUNT {
            // The fitted canonical frames retain the UAL anatomical axes.
            // Their bind rotations follow the mesh's A-pose, whereas UAL uses
            // a T-pose reference. Replay canonical orientations directly;
            // adding the bind-pose difference would lower the arms twice.
            let parent = UAL1_JOINT_PARENTS[index]
                .map(|parent| target_global[parent as usize])
                .unwrap_or(Quat::IDENTITY);
            let mut local = rig.bones[index].rest_local;
            let collar = limbs::Shoulders::JOINTS
                .iter()
                .position(|name| *name == UAL1_JOINT_NAMES[index]);
            local.rotation = if let Some(side) = collar {
                // Preserve the fitted shoulder anchor relative to the chest.
                // The source clavicles point backwards in their T-pose; that
                // neutral angle must not replace the target collarbone fit.
                let delta =
                    profile.source_rest_local[index].rotation.inverse() * source_local[index];
                let bone = parent * local.rotation * delta;
                let arm = source_global[index + 1] * Vec3::Y;
                (parent.inverse() * shoulders.follow(side, parent, arm) * bone).normalize()
            } else {
                // Recover the source global limb orientation after clavicle
                // calibration, so an arm does not inherit the collar offset.
                (parent.inverse() * source_global[index]).normalize()
            };
            target_global[index] = (parent * local.rotation).normalize();
            // The pelvis follows from the hips, with the legs.
            if dynamic_translation[index] && index != PELVIS_INDEX {
                local.translation += (source_place(index, *time)
                    - profile.source_rest_local[index].translation)
                    * legs.scale;
            }
            if dynamic_scale[index] {
                let source = Vec3::from(sample_vector(channels[index][2].unwrap(), *time));
                if source.abs().min_element() > 1e-6 {
                    local.scale = rig.bones[index].rest_local.scale
                        * (source / profile.source_rest_local[index].scale);
                }
            }
            if !local.is_valid() {
                return Err(animation_error(format!(
                    "adapted joint {} is not a finite rigid transform",
                    rig.bones[index].name
                )));
            }
            target_local.push(local);
        }
        legs.plant(&source_steps[key], &mut target_local);
        samples.push(target_local);
    }
    Ok(AdaptedClip {
        id: clip.id.clone(),
        source_name: clip.source_name.clone(),
        variant: clip.variant,
        source_digest: clip.source_digest,
        rig_signature: rig.signature,
        adapter_version: ANIMATION_ADAPTER_VERSION,
        duration: clip.duration,
        times,
        samples,
        rest_root: rig.bones[0].rest_local,
        holds: clip.holds.clone(),
    })
}

/// True when a translation key differs from the source rest translation.
fn is_offset(track: &SourceTrack, rest: Vec3) -> bool {
    let (keys, _) = track.values.as_chunks::<3>();
    keys.iter()
        .any(|key| (Vec3::from_array(*key) - rest).abs().max_element() > REST_OFFSET_TOLERANCE)
}

fn is_dynamic(track: &SourceTrack) -> bool {
    let width = track.property.width();
    if track.times.len() < 2 {
        return false;
    }
    (0..width).any(|channel| {
        let values = track.values.iter().skip(channel).step_by(width);
        let mut minimum = f32::INFINITY;
        let mut maximum = f32::NEG_INFINITY;
        for value in values {
            minimum = minimum.min(*value);
            maximum = maximum.max(*value);
        }
        maximum - minimum > STATIC_CHANNEL_TOLERANCE
    })
}

fn sample_vector(track: &SourceTrack, time: f32) -> [f32; 3] {
    let index = sample_index(&track.times, time);
    let factor = sample_factor(&track.times, time, index);
    let values = |i: usize| {
        let base = i * 3;
        [
            track.values[base],
            track.values[base + 1],
            track.values[base + 2],
        ]
    };
    let a = values(index);
    let b = values((index + 1).min(track.times.len() - 1));
    [
        a[0] + (b[0] - a[0]) * factor,
        a[1] + (b[1] - a[1]) * factor,
        a[2] + (b[2] - a[2]) * factor,
    ]
}

fn sample_rotation(track: &SourceTrack, time: f32) -> Quat {
    let index = sample_index(&track.times, time);
    let factor = sample_factor(&track.times, time, index);
    let values = |i: usize| {
        let base = i * 4;
        Quat::from_array([
            track.values[base],
            track.values[base + 1],
            track.values[base + 2],
            track.values[base + 3],
        ])
        .normalize()
    };
    let a = values(index);
    let b = values((index + 1).min(track.times.len() - 1));
    a.slerp(b, factor).normalize()
}

fn sample_index(times: &[f32], time: f32) -> usize {
    if time <= times[0] {
        return 0;
    }
    if time >= *times.last().unwrap() {
        return times.len() - 1;
    }
    times
        .partition_point(|candidate| *candidate <= time)
        .saturating_sub(1)
}

fn sample_factor(times: &[f32], time: f32, index: usize) -> f32 {
    let Some(next) = times.get(index + 1) else {
        return 0.0;
    };
    let span = *next - times[index];
    if span <= 0.0 {
        0.0
    } else {
        ((time - times[index]) / span).clamp(0.0, 1.0)
    }
}

/// One native pose control channel at its full positive value.
///
/// In a [`PoseLibrary`] the rotation and the translation are in model space, relative to the
/// fitted parent bone. See [`fitted_pose_channels`]. A [`FaceLayer`] holds the same channel in
/// the frames of its own rig.
#[derive(Clone, Debug)]
pub struct PoseChannel {
    pub bone: String,
    pub rotation: Quat,
    /// The way of the bone in meters on a face of the usual size. Only a face unit moves a bone:
    /// the joints of the body keep their lengths.
    pub translation: Vec3,
    /// How much longer the flesh of the bone gets along each axis. Lips get thin when they stretch.
    pub scale: Vec3,
}

/// Native body or face pose unit. Values are normalized to the declared range.
#[derive(Clone, Debug)]
pub struct PoseUnit {
    pub id: String,
    pub group: String,
    pub min: f32,
    pub max: f32,
    pub positive: Vec<PoseChannel>,
    pub reverse: Vec<PoseChannel>,
    /// Translation in meters at a positive value of one, applied to the root.
    pub translation: Option<Vec3>,
}

impl PoseUnit {
    pub fn validate(&self) -> HumanResult<()> {
        if self.id.is_empty()
            || !self.min.is_finite()
            || !self.max.is_finite()
            || self.min >= self.max
            || self.min > 0.0
            || self.max < 0.0
        {
            return Err(pose_error(format!(
                "pose unit {} has invalid bounds",
                self.id
            )));
        }
        for channel in self.positive.iter().chain(&self.reverse) {
            if channel.bone.is_empty()
                || !channel.rotation.is_finite()
                || (channel.rotation.length_squared() - 1.0).abs() > 1e-5
                || !channel.translation.is_finite()
                || !channel.scale.is_finite()
                || channel.scale.min_element() < 0.1
            {
                return Err(pose_error(format!(
                    "pose unit {} has an invalid channel",
                    self.id
                )));
            }
        }
        if self
            .translation
            .is_some_and(|translation| !translation.is_finite())
        {
            return Err(pose_error(format!(
                "pose unit {} has invalid translation",
                self.id
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct PoseLibrary {
    pub body: Vec<PoseUnit>,
    pub face: Vec<PoseUnit>,
}

impl PoseLibrary {
    pub fn validate(&self, rig: &FittedRig) -> HumanResult<()> {
        let names = rig
            .bones
            .iter()
            .map(|bone| bone.name.as_str())
            .collect::<BTreeSet<_>>();
        for unit in self.body.iter().chain(&self.face) {
            unit.validate()?;
            for channel in unit.positive.iter().chain(&unit.reverse) {
                if !names.contains(channel.bone.as_str()) {
                    return Err(pose_error(format!(
                        "pose unit {} targets absent bone {}",
                        unit.id, channel.bone
                    )));
                }
            }
        }
        Ok(())
    }
}

/// A named native expression expressed as weighted face units.
#[derive(Clone, Debug)]
pub struct PoseExpression {
    pub id: AssetId,
    pub name: String,
    pub description: String,
    /// The values of the units at the full weight.
    pub units: BTreeMap<String, f32>,
    /// The values at half of the weight, when they are not half of `units`: a small smile keeps the
    /// lips closed, and a wide one shows the teeth.
    pub half: BTreeMap<String, f32>,
}

impl PoseExpression {
    pub fn validate(&self, library: &PoseLibrary) -> HumanResult<()> {
        let names = library
            .face
            .iter()
            .map(|unit| unit.id.as_str())
            .collect::<BTreeSet<_>>();
        for (id, value) in self.units.iter().chain(&self.half) {
            if !names.contains(id.as_str()) || !value.is_finite() {
                return Err(pose_error(format!(
                    "expression {} references an absent or invalid face unit",
                    self.id
                )));
            }
        }
        Ok(())
    }

    /// The values of the units at a weight from 0 to 1.
    pub fn at(&self, weight: f32) -> BTreeMap<String, f32> {
        let (half, full) = if self.half.is_empty() {
            (0., weight)
        } else {
            let full = (2. * weight - 1.).max(0.);
            ((2. * weight).min(1.) - full, full)
        };
        let mut values = BTreeMap::new();
        for (units, share) in [(&self.half, half), (&self.units, full)] {
            for (id, value) in units {
                *values.entry(id.clone()).or_default() += value * share;
            }
        }
        values
    }
}

/// Runtime face layer. It starts from the current body/rest base and only
/// rewrites the supplementary bones named by face controls.
#[derive(Clone, Debug, Default)]
pub struct FaceLayer {
    /// Face units with channels in the rest frame of each fitted bone.
    pub units: Vec<PoseUnit>,
    pub values: BTreeMap<String, f32>,
    pub base_local: Vec<LocalTransform>,
    pub mask: Vec<u32>,
    indices: BTreeMap<String, u32>,
}

impl FaceLayer {
    pub fn new(
        rig: &FittedRig,
        units: Vec<PoseUnit>,
        values: BTreeMap<String, f32>,
    ) -> HumanResult<Self> {
        let indices = bone_indices(rig);
        let mask = mask_for_units(&indices, &units)?;
        let units = bone_local_units(rig, &indices, &units)?;
        Ok(Self {
            units,
            values,
            base_local: rig.bones.iter().map(|bone| bone.rest_local).collect(),
            mask,
            indices,
        })
    }

    /// Adapt the closing angle to the fitted lids. The rig, rest positions
    /// and topology must describe the same actor. Other models keep the
    /// original channels. Call once when binding a layer, before sampling it.
    pub fn fit_eyelids(
        &mut self,
        rig: &FittedRig,
        model: &crate::geometry::BaseModel,
        positions: &[Vec3],
    ) {
        if positions.len() == model.logical_positions.len()
            && let Some(face) = crate::skin::rest_face(model)
        {
            face.fit_closure(rig, positions, &mut self.units);
        }
    }

    pub fn evaluate(&self) -> HumanResult<Vec<LocalTransform>> {
        self.evaluate_with_values(&self.values)
    }

    /// Sample temporary controls on the same fitted rest pose. The authored
    /// values and the local transforms of the previous sample stay unchanged.
    pub fn evaluate_with_values(
        &self,
        values: &BTreeMap<String, f32>,
    ) -> HumanResult<Vec<LocalTransform>> {
        let mut local = self.base_local.clone();
        let allowed = self.mask.iter().copied().collect::<BTreeSet<_>>();
        apply_units(
            &mut local,
            &self.indices,
            &self.units,
            values,
            Some(&allowed),
        )?;
        Ok(local)
    }

    pub fn set_values(&mut self, values: BTreeMap<String, f32>) {
        self.values = values;
    }
}

fn bone_indices(rig: &FittedRig) -> BTreeMap<String, u32> {
    rig.bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.clone(), index as u32))
        .collect()
}

fn mask_for_units(indices: &BTreeMap<String, u32>, units: &[PoseUnit]) -> HumanResult<Vec<u32>> {
    let mut mask = BTreeSet::new();
    for unit in units {
        for channel in unit.positive.iter().chain(&unit.reverse) {
            let index = indices.get(channel.bone.as_str()).ok_or_else(|| {
                pose_error(format!(
                    "face unit {} targets absent bone {}",
                    unit.id, channel.bone
                ))
            })?;
            if (*index as usize) < UAL1_JOINT_COUNT {
                return Err(pose_error(format!(
                    "face unit {} targets canonical joint {}",
                    unit.id, channel.bone
                )));
            }
            mask.insert(*index);
        }
    }
    Ok(mask.into_iter().collect())
}

/// Initial pose generated for one fitted human.
#[derive(Clone, Debug)]
pub struct PoseState {
    /// Bone-local transforms after the body pose and before the face layer.
    pub base_local: Vec<LocalTransform>,
    /// Bone-local transforms after body and face controls.
    pub local: Vec<LocalTransform>,
    pub face: FaceLayer,
}

pub fn evaluate_pose(
    rig: &FittedRig,
    library: &PoseLibrary,
    body_values: &BTreeMap<String, f32>,
    face_values: &BTreeMap<String, f32>,
) -> HumanResult<PoseState> {
    evaluate_model_pose(rig, library, body_values, face_values, None)
}

pub(crate) fn evaluate_model_pose(
    rig: &FittedRig,
    library: &PoseLibrary,
    body_values: &BTreeMap<String, f32>,
    face_values: &BTreeMap<String, f32>,
    body: Option<(&crate::geometry::BaseModel, &[Vec3])>,
) -> HumanResult<PoseState> {
    let mut base_local = rig
        .bones
        .iter()
        .map(|bone| bone.rest_local)
        .collect::<Vec<_>>();
    let indices = bone_indices(rig);
    let body_units = bone_local_units(rig, &indices, &library.body)?;
    apply_units(&mut base_local, &indices, &body_units, body_values, None)?;
    rig.follow(&mut base_local);
    let mut face = FaceLayer::new(rig, library.face.clone(), face_values.clone())?;
    if let Some((model, positions)) = body {
        face.fit_eyelids(rig, model, positions);
    }
    face.base_local = base_local.clone();
    let local = face.evaluate()?;
    Ok(PoseState {
        base_local,
        local,
        face,
    })
}

/// Compose expression values over explicit face-unit values with a 0..1 weight.
pub fn layered_face_values(
    face_values: &BTreeMap<String, f32>,
    expression: Option<(&PoseExpression, f32)>,
) -> BTreeMap<String, f32> {
    let mut values = face_values.clone();
    if let Some((expression, weight)) = expression {
        for (id, value) in expression.at(weight) {
            *values.entry(id).or_default() += value;
        }
    }
    values
}

/// Convert model-space channels to the rest frame of each fitted bone.
///
/// A model-space rotation `D` of a bone with the rest rotation `F` is the
/// bone-local rotation `inverse(F) * D * F`. A translation goes to the frame of
/// the parent, and grows with the face. The fitted frames follow the body
/// shape, so the same pose data is correct for each human.
fn bone_local_units(
    rig: &FittedRig,
    indices: &BTreeMap<String, u32>,
    units: &[PoseUnit],
) -> HumanResult<Vec<PoseUnit>> {
    let size = crate::profile::hm08::mimic::face_size(rig);
    let turn = |index: usize| {
        let global = rig.rest_globals.get(index)?;
        Some(Quat::from_mat4(global).normalize()).filter(|rest| rest.is_finite())
    };
    let convert = |unit: &PoseUnit, channels: &[PoseChannel]| {
        channels
            .iter()
            .map(|channel| {
                let absent = || {
                    pose_error(format!(
                        "pose unit {} targets absent bone {}",
                        unit.id, channel.bone
                    ))
                };
                let index = *indices.get(channel.bone.as_str()).ok_or_else(absent)? as usize;
                let rest = turn(index).ok_or_else(absent)?;
                let parent = match rig.bones[index].parent {
                    Some(parent) => turn(parent as usize).ok_or_else(absent)?,
                    None => Quat::IDENTITY,
                };
                Ok(PoseChannel {
                    bone: channel.bone.clone(),
                    rotation: (rest.inverse() * channel.rotation * rest).normalize(),
                    translation: parent.inverse() * channel.translation * size,
                    scale: channel.scale,
                })
            })
            .collect::<HumanResult<Vec<_>>>()
    };
    units
        .iter()
        .map(|unit| {
            Ok(PoseUnit {
                positive: convert(unit, &unit.positive)?,
                reverse: convert(unit, &unit.reverse)?,
                ..unit.clone()
            })
        })
        .collect()
}

/// One bone of the source skeleton that the pose data refers to.
#[derive(Clone, Debug)]
pub struct SourcePoseBone {
    pub name: String,
    pub parent: Option<u32>,
}

/// Convert one source pose to channels for the bones of a fitted rig.
///
/// `rotations` holds the model-space rotation of each posed source bone. A
/// source bone turns with its parent, so its full rotation is the product of
/// the rotations along its chain. Each canonical joint takes the full rotation
/// of the source bone that starts at the joint ([`canonical_pose_source`]). Each
/// other source bone becomes a supplementary bone and keeps its own full
/// rotation. A channel holds the rotation of a bone relative to its fitted
/// parent, in model space. Thus a rotation of a source bone that has no fitted
/// bone of its own (a metacarpal, a shoulder or twist segment) goes to the next
/// fitted bone in the chain and is not lost.
pub fn fitted_pose_channels(
    bones: &[SourcePoseBone],
    rotations: &BTreeMap<String, Quat>,
) -> HumanResult<Vec<PoseChannel>> {
    let by_name = bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect::<BTreeMap<_, _>>();
    for (name, rotation) in rotations {
        if !by_name.contains_key(name.as_str()) {
            return Err(pose_error(format!(
                "pose targets absent source bone {name}"
            )));
        }
        if !rotation.is_finite() || (rotation.length_squared() - 1.0).abs() > 1e-4 {
            return Err(pose_error(format!(
                "pose rotation of source bone {name} is invalid"
            )));
        }
    }
    // Full model-space rotation of each source bone: parent first.
    let mut full: Vec<Option<Quat>> = vec![None; bones.len()];
    for start in 0..bones.len() {
        let mut chain = Vec::new();
        let mut current = Some(start);
        while let Some(index) = current {
            if full[index].is_some() {
                break;
            }
            if chain.len() > bones.len() {
                return Err(pose_error("source pose skeleton has a parent cycle"));
            }
            chain.push(index);
            current = match bones[index].parent {
                Some(parent) if (parent as usize) < bones.len() => Some(parent as usize),
                Some(_) => return Err(pose_error("source pose bone has an invalid parent")),
                None => None,
            };
        }
        for index in chain.into_iter().rev() {
            let parent = bones[index]
                .parent
                .and_then(|parent| full[parent as usize])
                .unwrap_or(Quat::IDENTITY);
            let own = rotations
                .get(&bones[index].name)
                .copied()
                .unwrap_or(Quat::IDENTITY);
            full[index] = Some((parent * own).normalize());
        }
    }
    let full_of = |index: usize| full[index].unwrap_or(Quat::IDENTITY);

    // Full rotation of each canonical joint. A joint that has no source bone
    // turns with its parent.
    let mut canonical = [Quat::IDENTITY; UAL1_JOINT_COUNT];
    let mut channels = BTreeMap::new();
    for index in 0..UAL1_JOINT_COUNT {
        let parent = UAL1_JOINT_PARENTS[index]
            .map(|parent| canonical[parent as usize])
            .unwrap_or(Quat::IDENTITY);
        canonical[index] = canonical_pose_source(UAL1_JOINT_NAMES[index])
            .and_then(|source| by_name.get(source.as_str()).copied())
            .map(full_of)
            .unwrap_or(parent);
        channels.insert(
            UAL1_JOINT_NAMES[index].to_string(),
            (parent.inverse() * canonical[index]).normalize(),
        );
    }
    let canonical_of = |name: &str| {
        source_bone_target(name)
            .and_then(|target| UAL1_JOINT_NAMES.iter().position(|joint| *joint == target))
    };
    for (index, bone) in bones.iter().enumerate() {
        if source_bone_target(&bone.name).is_some() {
            continue;
        }
        // The fitted parent of a supplementary bone is the fitted bone of its
        // source parent. A source bone without a parent hangs from the pelvis.
        let parent = match bone.parent {
            None => canonical[1],
            Some(parent) => match canonical_of(&bones[parent as usize].name) {
                Some(joint) => canonical[joint],
                None => full_of(parent as usize),
            },
        };
        channels.insert(
            bone.name.clone(),
            (parent.inverse() * full_of(index)).normalize(),
        );
    }
    Ok(channels
        .into_iter()
        // The vector part is exact near the identity; an angle from `acos` is not.
        .filter(|(_, rotation)| rotation.xyz().length() > 1e-5)
        .map(|(bone, rotation)| PoseChannel {
            bone,
            rotation,
            translation: Vec3::ZERO,
            scale: Vec3::ONE,
        })
        .collect())
}

fn apply_units(
    local: &mut [LocalTransform],
    indices: &BTreeMap<String, u32>,
    units: &[PoseUnit],
    values: &BTreeMap<String, f32>,
    allowed: Option<&BTreeSet<u32>>,
) -> HumanResult<()> {
    for unit in units {
        let value = values
            .get(&unit.id)
            .copied()
            .unwrap_or(0.0)
            .clamp(unit.min, unit.max);
        if value == 0.0 {
            continue;
        }
        let (channels, share) = if value > 0.0 {
            (&unit.positive, value / unit.max.max(1e-8))
        } else {
            (&unit.reverse, value / unit.min.min(-1e-8))
        };
        let share = share.clamp(0.0, 1.0);
        for channel in channels {
            let index = *indices.get(channel.bone.as_str()).ok_or_else(|| {
                pose_error(format!(
                    "pose unit {} targets absent bone {}",
                    unit.id, channel.bone
                ))
            })?;
            if allowed.is_some_and(|allowed| !allowed.contains(&index)) {
                continue;
            }
            let share = if allowed.is_some() {
                crate::profile::ual1::lid_channel_share(&unit.id, &channel.bone, values, share)
            } else {
                share
            };
            let delta = Quat::IDENTITY.slerp(channel.rotation, share).normalize();
            let transform = local
                .get_mut(index as usize)
                .ok_or_else(|| pose_error("pose target index is outside the rig"))?;
            transform.rotation = (transform.rotation * delta).normalize();
            transform.translation += channel.translation * share;
            transform.scale *= Vec3::ONE.lerp(channel.scale, share);
        }
        if allowed.is_none()
            && let Some(translation) = unit.translation
        {
            let extent = unit.max.max(-unit.min).max(1e-8);
            let share = (value / extent).clamp(-1.0, 1.0);
            local[0].translation += translation * share;
        }
    }
    Ok(())
}

/// Independent per-instance playback with explicit root-motion policy.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipPlayback {
    pub time: f32,
    pub speed: f32,
    pub looping: bool,
    pub paused: bool,
    pub root_motion: RootMotion,
    baseline_time: f32,
    /// The time of the clip root that `extract` keeps the rig root at. It follows the baseline,
    /// except for [`Self::reset_root_motion`]: a host move does not move the pose.
    pin_time: f32,
    discontinuity: u64,
    cycle_translation: Vec3,
    cycle_rotation: Quat,
    /// The offset that the last tick reported. The next step starts from it.
    reported: ReportedOffset,
}

/// An `extract` offset with its translation in double precision. A walk that loops for hours
/// adds large cycle sums, and the difference of two such sums in single precision is coarse.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct ReportedOffset {
    translation: DVec3,
    rotation: Quat,
}

impl Default for ReportedOffset {
    fn default() -> Self {
        Self {
            translation: DVec3::ZERO,
            rotation: Quat::IDENTITY,
        }
    }
}

impl ReportedOffset {
    /// The step from `self` to `next`, in the frame of `self`. It is the identity when nothing
    /// moved or when the result is not finite.
    fn step_to(&self, next: &Self) -> RootMotionDelta {
        if self == next {
            return RootMotionDelta::default();
        }
        let inverse = self.rotation.inverse();
        let translation = inverse * (next.translation - self.translation).as_vec3();
        let rotation = (inverse * next.rotation).normalize();
        if !translation.is_finite() || !rotation.is_finite() {
            return RootMotionDelta::default();
        }
        // The same turn has two signs. Report the one near the identity.
        let rotation = if rotation.w < 0.0 {
            -rotation
        } else {
            rotation
        };
        RootMotionDelta {
            translation,
            rotation,
        }
    }
}

impl Default for ClipPlayback {
    fn default() -> Self {
        Self {
            time: 0.0,
            speed: 1.0,
            looping: true,
            paused: false,
            root_motion: RootMotion::InPlace,
            baseline_time: 0.0,
            pin_time: 0.0,
            discontinuity: 0,
            cycle_translation: Vec3::ZERO,
            cycle_rotation: Quat::IDENTITY,
            reported: ReportedOffset::default(),
        }
    }
}

impl ClipPlayback {
    pub fn new(
        time: f32,
        speed: f32,
        looping: bool,
        paused: bool,
        root_motion: RootMotion,
    ) -> Self {
        let mut playback = Self::default();
        playback.seek(time);
        playback.speed = speed.max(0.0);
        playback.looping = looping;
        playback.paused = paused;
        playback.root_motion = root_motion;
        playback
    }

    /// Reset the motion baseline. Seeking never emits a synthetic teleport: the next step is
    /// measured from the new baseline.
    ///
    /// This time is not limited to a clip. Use [`Self::seek_in`] when the clip is known.
    pub fn seek(&mut self, time: f32) {
        self.time = if time.is_finite() { time.max(0.0) } else { 0.0 };
        self.reset_baseline();
    }

    /// Seek inside `clip` and reset the motion baseline.
    ///
    /// A looping playback wraps a time after the clip end. Other playback stops at the end.
    pub fn seek_in(&mut self, clip: &AdaptedClip, time: f32) {
        self.time = clip_time(f64::from(time), clip.duration, self.looping);
        self.reset_baseline();
    }

    pub fn set_root_motion(&mut self, policy: RootMotion) {
        if self.root_motion != policy {
            self.root_motion = policy;
            self.reset_baseline();
        }
    }

    /// Start a different clip at the current time, limited to that clip.
    pub fn set_clip(&mut self, clip: &AdaptedClip) {
        self.seek_in(clip, self.time);
    }

    /// Start the `extract` offset again from the current time. Call it when the host moves the
    /// character by itself, for example after a teleport. The offset is then the motion since
    /// this time, and the next step is measured from it: the host move is no part of a step.
    ///
    /// The clip time and the pose stay. A seek moves the rig root to the clip root of the new
    /// time, and this call does not. The other policies have no offset: they keep their baseline.
    /// With any policy the call changes [`Self::discontinuity`], like a seek does.
    pub fn reset_root_motion(&mut self) {
        self.discontinuity = self.discontinuity.wrapping_add(1);
        if self.root_motion == RootMotion::Extract {
            self.restart_offset();
        }
    }

    /// Changes on explicit seek, clip replacement, root-motion policy changes and
    /// [`Self::reset_root_motion`].
    pub fn discontinuity(&self) -> u64 {
        self.discontinuity
    }

    fn reset_baseline(&mut self) {
        self.discontinuity = self.discontinuity.wrapping_add(1);
        self.pin_time = self.time;
        self.restart_offset();
    }

    fn restart_offset(&mut self) {
        self.baseline_time = self.time;
        self.cycle_translation = Vec3::ZERO;
        self.cycle_rotation = Quat::IDENTITY;
        self.reported = ReportedOffset::default();
    }

    /// Move the playback time by `delta_seconds` and sample it.
    ///
    /// With `extract`, [`PlaybackSample::root_motion`] is the offset from the playback origin
    /// and [`PlaybackSample::step`] is the motion since the offset of the previous call. Apply the
    /// step once per call. A paused call gives an identity step and leaves the offset where it is.
    /// A loop wrap is no jump: the offset adds the whole cycles. Writing `time` or `root_motion`
    /// directly is no reset, and the step then holds that jump. Use [`Self::seek`] and
    /// [`Self::set_root_motion`] instead.
    pub fn advance(&mut self, clip: &AdaptedClip, delta_seconds: f32) -> PlaybackSample {
        self.advance_display(clip, delta_seconds, true)
    }

    /// Advance the playhead and root offset once. A skipped display sample
    /// leaves the local pose empty and still reports the complete motion step.
    pub fn advance_display(
        &mut self,
        clip: &AdaptedClip,
        delta_seconds: f32,
        display: bool,
    ) -> PlaybackSample {
        // The recipe permits very large times and speeds. Use arithmetic with a
        // constant cost: a subtraction loop does not end when the step is smaller
        // than the precision of the time.
        let step = f64::from(delta_seconds) * f64::from(self.speed.max(0.0));
        if !self.paused && step.is_finite() && step > 0.0 {
            let duration = f64::from(clip.duration.max(1e-6));
            let start = if self.time.is_finite() {
                f64::from(self.time.max(0.0))
            } else {
                0.0
            };
            let time = start + step;
            if self.looping {
                let wrapped = time % duration;
                let cycles = ((time - wrapped) / duration).round();
                if cycles >= 1.0 {
                    self.accumulate_cycles(clip, cycles);
                }
                let wrapped = wrapped as f32;
                self.time = if (0.0..clip.duration.max(1e-6)).contains(&wrapped) {
                    wrapped
                } else {
                    0.0
                };
            } else {
                self.time = time.min(duration) as f32;
            }
        }
        let (mut sample, offset) = self.evaluate_display(clip, display);
        if let Some(offset) = offset {
            // A pause moves nothing, so a time written by the host is no step either.
            sample.step = Some(if self.paused {
                RootMotionDelta::default()
            } else {
                self.reported.step_to(&offset)
            });
            self.reported = offset;
        }
        sample
    }

    /// The pose and the root motion at the current time. The step is the motion since the last
    /// [`Self::advance`], so it is the identity when nothing moved. This does not change the
    /// playback: the next `advance` still reports the motion it covers.
    pub fn sample(&self, clip: &AdaptedClip) -> PlaybackSample {
        let (mut sample, offset) = self.evaluate(clip);
        sample.step = offset.map(|offset| self.reported.step_to(&offset));
        sample
    }

    /// The sample without a step, and the exact offset for `extract`.
    fn evaluate(&self, clip: &AdaptedClip) -> (PlaybackSample, Option<ReportedOffset>) {
        self.evaluate_display(clip, true)
    }

    fn evaluate_display(
        &self,
        clip: &AdaptedClip,
        display: bool,
    ) -> (PlaybackSample, Option<ReportedOffset>) {
        let mut sample = if display {
            clip.sample(self.time)
        } else {
            ClipSample { local: Vec::new() }
        };
        if display && sample.local.is_empty() {
            sample.local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
        }
        let start = clip.root_at(self.baseline_time);
        let current = clip.root_at(self.time);
        let mut delta = RootMotionDelta::default();
        let mut offset = None;
        match self.root_motion {
            RootMotion::InPlace => {
                let translation = current.translation - start.translation;
                if let Some(root) = sample.local.first_mut() {
                    root.translation = start.translation + Vec3::new(0.0, translation.y, 0.0);
                    root.rotation = current.rotation;
                }
            }
            RootMotion::Preserve => {
                if let Some(root) = sample.local.first_mut() {
                    root.translation = current.translation + self.cycle_translation;
                    root.rotation = (self.cycle_rotation * current.rotation).normalize();
                }
            }
            RootMotion::Extract => {
                delta.translation =
                    current.translation - start.translation + self.cycle_translation;
                delta.rotation = (self.cycle_rotation
                    * (current.rotation * start.rotation.inverse()))
                .normalize();
                offset = Some(ReportedOffset {
                    translation: (current.translation - start.translation).as_dvec3()
                        + self.cycle_translation.as_dvec3(),
                    rotation: delta.rotation,
                });
                if let Some(root) = sample.local.first_mut() {
                    *root = clip.root_at(self.pin_time);
                }
            }
        }
        let sample = PlaybackSample {
            local: sample.local,
            root_motion: offset.map(|_| delta),
            step: None,
        };
        (sample, offset)
    }

    /// Add the root displacement of `cycles` full loops in one step.
    /// A result that is not finite is discarded, so the transforms stay valid.
    fn accumulate_cycles(&mut self, clip: &AdaptedClip, cycles: f64) {
        let start = clip.root_at(0.0);
        let end = clip.root_at(clip.duration);
        let translation = self.cycle_translation
            + ((end.translation - start.translation).as_dvec3() * cycles).as_vec3();
        if translation.is_finite() {
            self.cycle_translation = translation;
        }
        let turn = (end.rotation * start.rotation.inverse()).normalize();
        let turn = if cycles == 1.0 {
            turn
        } else {
            let (axis, angle) = turn.to_axis_angle();
            let angle = (f64::from(angle) * cycles) % std::f64::consts::TAU;
            Quat::from_axis_angle(axis, angle as f32)
        };
        let rotation = (self.cycle_rotation * turn).normalize();
        if rotation.is_finite() {
            self.cycle_rotation = rotation;
        }
    }
}

/// Limit a playback time to a clip: a looping clip wraps, another clip stops at its end.
/// A negative or non-finite time starts at zero.
pub fn clip_time(time: f64, duration: f32, looping: bool) -> f32 {
    let end = duration.max(0.0);
    if !time.is_finite() || time <= 0.0 || end <= 0.0 {
        return 0.0;
    }
    if !looping {
        return time.min(f64::from(end)) as f32;
    }
    let wrapped = (time % f64::from(end)) as f32;
    if wrapped < end { wrapped } else { 0.0 }
}

/// A pose with the root motion of the `extract` policy. The two root-motion fields are `Some`
/// together, and only for `extract`.
#[derive(Clone, Debug)]
pub struct PlaybackSample {
    pub local: Vec<LocalTransform>,
    /// The offset from the playback origin: the baseline time plus the loops since it.
    /// Apply it to a stored origin, never add the offsets of several ticks.
    pub root_motion: Option<RootMotionDelta>,
    /// The motion since the previous tick, for a controller. Apply it once per tick.
    /// It is the identity on pause. After a seek, a clip change, a policy change or
    /// [`ClipPlayback::reset_root_motion`] it is measured from the new baseline.
    /// See [`RootMotionDelta`] for how to apply it.
    pub step: Option<RootMotionDelta>,
}

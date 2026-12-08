//! Rest-relative native poses, UAL clip adaptation, and independent playback.
//!
//! The adapter never copies source translations onto fitted joints. Static source
//! translation and scale channels are discarded; target rest translations define
//! every fitted bone length. Only genuinely dynamic channels are transferred.

use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, Quat, Vec3,
    recipe::RootMotion,
    rig::{FittedRig, LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_PARENTS, Ual1Profile},
};
use std::collections::{BTreeMap, BTreeSet};

/// Bump whenever adapted output changes for the same source clip and fitted rig.
pub const ANIMATION_ADAPTER_VERSION: u32 = 3;
/// Source samples closer than this are treated as one time.
const TIME_TOLERANCE: f32 = 1e-6;
/// Static translation or scale channels may differ from the source rest by this much.
const STATIC_CHANNEL_TOLERANCE: f32 = 1e-5;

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
        Ok(())
    }
}

/// One target-local pose sample for all canonical joints.
#[derive(Clone, Debug)]
pub struct ClipSample {
    pub local: Vec<LocalTransform>,
}

/// Playback-side root displacement for `extract`.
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
}

impl AdaptedClip {
    pub fn sample(&self, time: f32) -> ClipSample {
        let time = time.clamp(0.0, self.duration);
        let local = if self.times.is_empty() {
            Vec::new()
        } else if time <= self.times[0] {
            self.samples[0].clone()
        } else if time >= *self.times.last().unwrap() {
            self.samples[self.samples.len() - 1].clone()
        } else {
            let upper = self
                .times
                .partition_point(|candidate| *candidate <= time)
                .min(self.times.len() - 1);
            let lower = upper.saturating_sub(1);
            let start = self.times[lower];
            let end = self.times[upper];
            let factor = if end > start {
                (time - start) / (end - start)
            } else {
                0.0
            };
            self.samples[lower]
                .iter()
                .zip(&self.samples[upper])
                .map(|(a, b)| LocalTransform {
                    translation: a.translation.lerp(b.translation, factor),
                    rotation: a.rotation.slerp(b.rotation, factor).normalize(),
                    scale: a.scale.lerp(b.scale, factor),
                })
                .collect()
        };
        ClipSample { local }
    }

    pub fn root_at(&self, time: f32) -> LocalTransform {
        self.sample(time)
            .local
            .first()
            .copied()
            .unwrap_or(self.rest_root)
    }

    pub fn duration(&self) -> f32 {
        self.duration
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
    let motion_scale = motion_scale(profile, rig);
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
    // A static source offset must never replace a fitted rest length.
    let dynamic_translation = channels
        .iter()
        .map(|track| track[0].is_some_and(is_dynamic))
        .collect::<Vec<_>>();
    let dynamic_scale = channels
        .iter()
        .map(|track| track[2].is_some_and(is_dynamic))
        .collect::<Vec<_>>();
    let mut samples = Vec::with_capacity(times.len());
    for time in &times {
        let source_local = (0..UAL1_JOINT_COUNT)
            .map(|index| {
                channels[index][1]
                    .map(|track| sample_rotation(track, *time))
                    .unwrap_or(profile.source_rest_local[index].rotation)
            })
            .collect::<Vec<_>>();
        let mut source_global = vec![Quat::IDENTITY; UAL1_JOINT_COUNT];
        for index in 0..UAL1_JOINT_COUNT {
            let parent = UAL1_JOINT_PARENTS[index]
                .map(|parent| source_global[parent as usize])
                .unwrap_or(profile.source_armature_rotation);
            source_global[index] = (parent * source_local[index]).normalize();
        }
        let mut target_global = vec![Quat::IDENTITY; UAL1_JOINT_COUNT];
        let mut target_local = Vec::with_capacity(UAL1_JOINT_COUNT);
        for index in 0..UAL1_JOINT_COUNT {
            // The fitted canonical frames retain the UAL anatomical axes.
            // Their bind rotations follow the mesh's A-pose, whereas UAL uses
            // a T-pose reference. Replay canonical orientations directly;
            // adding the bind-pose difference would lower the arms twice.
            let parent = UAL1_JOINT_PARENTS[index]
                .map(|parent| target_global[parent as usize])
                .unwrap_or(Quat::IDENTITY);
            let mut local = rig.bones[index].rest_local;
            local.rotation = if matches!(index, 7 | 31) {
                // Preserve the fitted shoulder anchor relative to the chest.
                // The source clavicles point backwards in their T-pose; that
                // neutral angle must not replace the target collarbone fit.
                let delta =
                    profile.source_rest_local[index].rotation.inverse() * source_local[index];
                (local.rotation * delta).normalize()
            } else {
                // Recover the source global limb orientation after clavicle
                // calibration, so an arm does not inherit the collar offset.
                (parent.inverse() * source_global[index]).normalize()
            };
            target_global[index] = (parent * local.rotation).normalize();
            if dynamic_translation[index] {
                let source = sample_vector(channels[index][0].unwrap(), *time);
                local.translation += (Vec3::from(source)
                    - profile.source_rest_local[index].translation)
                    * motion_scale;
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
    })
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

fn motion_scale(profile: &Ual1Profile, rig: &FittedRig) -> f32 {
    let source = profile.source_rest_global[56].transform_point3(Vec3::ZERO)
        - profile.source_rest_global[57].transform_point3(Vec3::ZERO);
    let target = rig.rest_globals[56].transform_point3(Vec3::ZERO)
        - rig.rest_globals[57].transform_point3(Vec3::ZERO);
    let source = source.length();
    let target = target.length();
    if source.is_finite() && target.is_finite() && source > 1e-6 {
        (target / source).clamp(0.25, 4.0)
    } else {
        1.0
    }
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
#[derive(Clone, Debug)]
pub struct PoseChannel {
    pub bone: String,
    pub rotation: Quat,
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
    pub units: BTreeMap<String, f32>,
}

impl PoseExpression {
    pub fn validate(&self, library: &PoseLibrary) -> HumanResult<()> {
        let names = library
            .face
            .iter()
            .map(|unit| unit.id.as_str())
            .collect::<BTreeSet<_>>();
        for (id, value) in &self.units {
            if !names.contains(id.as_str()) || !value.is_finite() {
                return Err(pose_error(format!(
                    "expression {} references an absent or invalid face unit",
                    self.id
                )));
            }
        }
        Ok(())
    }
}

/// Runtime face layer. It starts from the current body/rest base and only
/// rewrites the supplementary bones named by face controls.
#[derive(Clone, Debug)]
pub struct FaceLayer {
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
        Ok(Self {
            units,
            values,
            base_local: rig.bones.iter().map(|bone| bone.rest_local).collect(),
            mask,
            indices,
        })
    }

    pub fn evaluate(&self) -> HumanResult<Vec<LocalTransform>> {
        let mut local = self.base_local.clone();
        let allowed = self.mask.iter().copied().collect::<BTreeSet<_>>();
        apply_units(
            &mut local,
            &self.indices,
            &self.units,
            &self.values,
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
    let mut base_local = rig
        .bones
        .iter()
        .map(|bone| bone.rest_local)
        .collect::<Vec<_>>();
    let indices = bone_indices(rig);
    apply_units(&mut base_local, &indices, &library.body, body_values, None)?;
    let mut face = FaceLayer::new(rig, library.face.clone(), face_values.clone())?;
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
        for (id, value) in &expression.units {
            *values.entry(id.clone()).or_default() += value * weight;
        }
    }
    values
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
            let delta = Quat::IDENTITY.slerp(channel.rotation, share).normalize();
            let transform = local
                .get_mut(index as usize)
                .ok_or_else(|| pose_error("pose target index is outside the rig"))?;
            transform.rotation = (transform.rotation * delta).normalize();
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
#[derive(Clone, Debug)]
pub struct ClipPlayback {
    pub time: f32,
    pub speed: f32,
    pub looping: bool,
    pub paused: bool,
    pub root_motion: RootMotion,
    baseline_time: f32,
    cycle_translation: Vec3,
    cycle_rotation: Quat,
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
            cycle_translation: Vec3::ZERO,
            cycle_rotation: Quat::IDENTITY,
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

    /// Reset the motion baseline. Seeking never emits a synthetic teleport.
    pub fn seek(&mut self, time: f32) {
        self.time = time.max(0.0);
        self.baseline_time = self.time;
        self.cycle_translation = Vec3::ZERO;
        self.cycle_rotation = Quat::IDENTITY;
    }

    pub fn set_root_motion(&mut self, policy: RootMotion) {
        if self.root_motion != policy {
            self.root_motion = policy;
            self.baseline_time = self.time;
            self.cycle_translation = Vec3::ZERO;
            self.cycle_rotation = Quat::IDENTITY;
        }
    }

    pub fn set_clip(&mut self, clip: &AdaptedClip) {
        self.time = self.time.clamp(0.0, clip.duration);
        self.baseline_time = self.time;
        self.cycle_translation = Vec3::ZERO;
        self.cycle_rotation = Quat::IDENTITY;
    }

    pub fn advance(&mut self, clip: &AdaptedClip, delta_seconds: f32) -> PlaybackSample {
        if !self.paused && delta_seconds.is_finite() && delta_seconds > 0.0 {
            let duration = clip.duration.max(1e-6);
            let mut time = self.time + delta_seconds * self.speed.max(0.0);
            if self.looping {
                while time >= duration {
                    time -= duration;
                    self.accumulate_cycle(clip);
                }
            } else {
                time = time.clamp(0.0, duration);
            }
            self.time = time;
        }
        self.sample(clip)
    }

    pub fn sample(&self, clip: &AdaptedClip) -> PlaybackSample {
        let mut sample = clip.sample(self.time);
        if sample.local.is_empty() {
            sample.local = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
        }
        let start = clip.root_at(self.baseline_time);
        let current = clip.root_at(self.time);
        let mut delta = RootMotionDelta::default();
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
                if let Some(root) = sample.local.first_mut() {
                    *root = start;
                }
            }
        }
        PlaybackSample {
            local: sample.local,
            root_motion: (self.root_motion == RootMotion::Extract).then_some(delta),
        }
    }

    fn accumulate_cycle(&mut self, clip: &AdaptedClip) {
        let start = clip.root_at(0.0);
        let end = clip.root_at(clip.duration);
        self.cycle_translation += end.translation - start.translation;
        let turn = (end.rotation * start.rotation.inverse()).normalize();
        self.cycle_rotation = (self.cycle_rotation * turn).normalize();
    }
}

#[derive(Clone, Debug)]
pub struct PlaybackSample {
    pub local: Vec<LocalTransform>,
    pub root_motion: Option<RootMotionDelta>,
}

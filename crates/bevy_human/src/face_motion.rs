//! Optional, transient controls on the fitted face. The authored layer is never edited.
use crate::{
    HumanAnimation, HumanClock, HumanFacialPose, HumanGameDriven, HumanHostPose, HumanInspection,
    HumanJointRoles, HumanLodLevel, HumanLodState, HumanSkeleton, JointRole,
};
use bevy::{prelude::*, transform::helper::TransformHelper};
use human_core::{
    HumanResult,
    animation::FaceLayer,
    face::{FittedEye, fitted_eyes},
    profile::ual1::EYE_UNITS as UNITS,
    rig::LocalTransform,
};

/// Add to a rigged human root for automatic blinks and optional eye contact.
/// Set `target` to a point in world space. Clear it to release the gaze smoothly.
/// Remove this component to restore the authored face immediately.
///
/// A native clip pause and [`HumanHostPose`] suspend automatic motion. A seek
/// samples the blink at the new playhead. Game actors use [`HumanClock`].
/// A rig without a clock or clip uses Bevy time. The recipe stays unchanged.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Motion)]
pub struct HumanFaceMotion {
    /// One point for both eyes, in world coordinates. Points behind the head release the gaze.
    pub target: Option<Vec3>,
    /// Blink on the lids that have no explicit pose control.
    pub blink: bool,
    /// Set a stable seed for replay. Otherwise the entity selects the intervals.
    pub seed: Option<u32>,
    /// Freeze the current sample independently of the body.
    pub paused: bool,
}

impl Default for HumanFaceMotion {
    fn default() -> Self {
        Self {
            target: None,
            blink: true,
            seed: None,
            paused: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Fit {
    head: Entity,
    inverse_bind: Mat4,
    eyes: [FittedEye; 2],
}

impl Fit {
    fn new(
        human: &HumanInspection,
        skeleton: &HumanSkeleton,
        roles: &HumanJointRoles,
        layer: &FaceLayer,
    ) -> Option<Self> {
        if !UNITS
            .iter()
            .flatten()
            .all(|id| layer.units.iter().any(|u| u.id == *id))
        {
            return None;
        }
        let head = roles.get(JointRole::Head)?;
        let index = skeleton.joints.iter().position(|joint| *joint == head)?;
        Some(Self {
            head,
            inverse_bind: *skeleton.inverse_binds.get(index)?,
            eyes: fitted_eyes(&human.generated.attachments)?,
        })
    }

    fn direction(&self, transforms: &TransformHelper, world: Vec3) -> Option<[Vec2; 2]> {
        // Read this frame's joint chain before propagation. The inverse bind
        // removes the fitted orientation of the head bone.
        let head = transforms
            .compute_global_transform(self.head)
            .ok()?
            .to_matrix();
        let target = (head * self.inverse_bind).inverse().transform_point3(world);
        aim(self.eyes.map(|e| e.center), target)
    }
}

/// Limit one shared point, then converge both eyes on it. Clamping the two
/// angles independently would lose convergence near the end of a turn.
fn aim(centers: [Vec3; 2], target: Vec3) -> Option<[Vec2; 2]> {
    let center = 0.5 * (centers[0] + centers[1]);
    let mut offset = target - center;
    if !offset.is_finite() || offset.z <= 0. {
        return None;
    }
    offset.z = offset.z.max(centers[0].distance(centers[1]) * 8.);
    offset.x = offset.x.clamp(-0.25 * offset.z, 0.25 * offset.z);
    offset.y = offset.y.clamp(-0.19 * offset.z, 0.19 * offset.z);
    let point = center + offset;
    Some(centers.map(|eye| {
        let v = point - eye;
        // The hm08 model-space units turn about Y and X respectively.
        let yaw = v.x.atan2(v.z);
        let pitch = (-v.y).atan2(v.x.hypot(v.z));
        Vec2::new(yaw / 0.33, pitch / if pitch < 0. { 0.346 } else { 0.371 })
    }))
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// One event in each time window, jittered independently by seed and window.
// A seek needs no random state and no replay of earlier frames.
fn blink(time: f64, seed: u32) -> f32 {
    const WINDOW: f64 = 4.2;
    let index = (time / WINDOW).floor() as i64;
    let mut random = (index as u32).wrapping_mul(0x9e37_79b9).wrapping_add(seed);
    random ^= random >> 16;
    random = random.wrapping_mul(0x7feb_352d);
    random ^= random >> 15;
    let since =
        (time - index as f64 * WINDOW) as f32 - 1.1 - 2.4 * (random as f32 / u32::MAX as f32);
    ease(since / 0.078) * (1. - ease((since - 0.108) / 0.158))
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
struct Sample {
    gaze: [Vec2; 2],
    blend: f32,
    blink: f32,
}

impl Sample {
    fn gaze(&mut self, goal: Option<[Vec2; 2]>, dt: f32) {
        let step = 1. - (-16. * dt).exp();
        let weight = if goal.is_some() { 1. } else { 0. };
        self.blend += (weight - self.blend) * step;
        for (eye, to) in self.gaze.iter_mut().zip(goal.unwrap_or_default()) {
            *eye = eye.lerp(to, step);
            if eye.distance_squared(to) < 1e-9 {
                *eye = to;
            }
        }
        if (self.blend - weight).abs() < 1e-5 {
            self.blend = weight;
        }
    }
}

#[derive(Component, Default, Debug)]
pub(crate) struct Motion {
    binding: Option<(u64, Option<Fit>)>,
    elapsed: f64,
    discontinuity: Option<u64>,
    current: Sample,
    hosted: bool,
    sampled: bool,
}

impl Motion {
    pub(crate) fn evaluate(&self, layer: &FaceLayer) -> HumanResult<Vec<LocalTransform>> {
        let Some((_, Some(fit))) = self.binding else {
            return layer.evaluate();
        };
        let s = self.current;
        if s == Sample::default() {
            return layer.evaluate();
        }
        let mut values = layer.values.clone();
        for (side, [yaw, pitch, upper, lower]) in UNITS.iter().copied().enumerate() {
            if s.blend > 0. {
                for (id, value) in [(yaw, s.gaze[side].x), (pitch, s.gaze[side].y)] {
                    let control = values.entry(id.to_owned()).or_default();
                    *control = *control * (1. - s.blend) + value;
                }
            }
            if s.blink > 0. {
                // The fitted weights set the travel of each upper lid. The
                // lower lid assists more on a wide opening. An explicit
                // wink or expression still takes priority on that eye.
                let opening = fit.eyes[side].opening.unwrap_or(0.54);
                let wide = ease((opening - 0.53) / 0.11);
                if !values.contains_key(upper) && !values.contains_key(lower) {
                    values.insert(upper.into(), 0.94 * s.blink);
                    values.insert(lower.into(), (0.10 + 0.065 * wide) * s.blink);
                }
            }
        }
        layer.evaluate_with_values(&values)
    }
}

type NeutralActor = (
    Entity,
    &'static mut Motion,
    &'static crate::lifecycle::HumanRuntime,
    &'static HumanInspection,
    &'static HumanSkeleton,
    &'static HumanJointRoles,
    Option<&'static HumanLodState>,
);

#[cfg(feature = "render")]
type VisibilityQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static InheritedVisibility,
        Option<&'static crate::lod::pose::Display>,
    ),
>;

#[cfg(feature = "render")]
fn hidden(visibility: &VisibilityQuery, entity: Entity) -> bool {
    visibility
        .get(entity)
        .is_ok_and(|(v, display)| !v.get() || display.is_some_and(|d| d.hidden()))
}

/// Neither the game nor the recipe poses these faces.
type OwnFace = (
    With<HumanFaceMotion>,
    Without<HumanFacialPose>,
    Without<HumanHostPose>,
);

/// A rigged recipe can have an empty pose, including when it plays a clip.
/// Resolve the same pinned units on demand, once per installed generation.
pub(crate) fn bind(
    registry: Option<Res<crate::HumanPackageRegistry>>,
    #[cfg(feature = "render")] visibility: VisibilityQuery,
    mut actors: Query<NeutralActor, OwnFace>,
    mut commands: Commands,
) {
    let Some(registry) = registry else {
        return;
    };
    for (entity, mut motion, runtime, human, skeleton, roles, lod) in &mut actors {
        if motion
            .binding
            .is_some_and(|(generation, _)| generation == skeleton.generation)
            || lod.is_some_and(|state| state.active >= HumanLodLevel::L2)
        {
            continue;
        }
        #[cfg(feature = "render")]
        if hidden(&visibility, entity) {
            continue;
        }
        motion.binding = Some((skeleton.generation, None));
        let Some(recipe) = runtime.installed_recipe() else {
            continue;
        };
        let Some(rig) = &human.generated.rig else {
            continue;
        };
        if !recipe.face.eyes.enabled || rig.roles().eyes.is_none() {
            continue;
        }
        if let Ok(Some(layer)) =
            registry.neutral_face(recipe, rig, &human.generated.logical_positions)
            && let Some(fit) = Fit::new(human, skeleton, roles, &layer)
        {
            motion.binding = Some((skeleton.generation, Some(fit)));
            commands.entity(entity).insert(HumanFacialPose::new(
                entity,
                skeleton.joints.clone(),
                layer,
            ));
        }
    }
}

type Actor = (
    Entity,
    &'static mut Motion,
    Option<&'static HumanFaceMotion>,
    &'static mut HumanFacialPose,
    &'static HumanInspection,
    &'static HumanSkeleton,
    &'static HumanJointRoles,
    Option<&'static HumanLodState>,
    Option<&'static HumanAnimation>,
    Option<&'static HumanClock>,
    Has<HumanGameDriven>,
    Has<HumanHostPose>,
);

pub(crate) fn sample(
    time: Res<Time>,
    transforms: TransformHelper,
    #[cfg(feature = "render")] visibility: VisibilityQuery,
    mut actors: Query<Actor>,
    mut commands: Commands,
) {
    for (
        entity,
        mut motion,
        config,
        mut face,
        human,
        skeleton,
        roles,
        lod,
        clip,
        clock,
        game,
        hosted,
    ) in &mut actors
    {
        let state = motion.bypass_change_detection();
        if hosted {
            state.hosted = true;
            continue;
        }
        let Some(config) = config else {
            // #[require] installs Motion only on opt-in actors. Restore once.
            face.set_changed();
            commands.entity(entity).remove::<Motion>();
            continue;
        };
        let resumed = std::mem::take(&mut state.hosted);
        let distant = lod.is_some_and(|l| l.active >= HumanLodLevel::L2);
        #[cfg(feature = "render")]
        let distant = distant || hidden(&visibility, entity);
        if distant {
            state.discontinuity = None;
            state.sampled = false;
            if state.current != Sample::default() || resumed {
                state.current = Sample::default();
                motion.set_changed();
            }
            continue;
        }
        if state
            .binding
            .is_none_or(|(generation, _)| generation != skeleton.generation)
        {
            state.binding = Some((
                skeleton.generation,
                Fit::new(human, skeleton, roles, &face.layer),
            ));
        }
        let Some((_, Some(fit))) = state.binding else {
            continue;
        };
        let previous = state.current;
        if !config.blink {
            state.current.blink = 0.;
        }
        let mut dt = clock.map_or_else(|| time.delta_secs(), HumanClock::delta_secs);
        let mut seek = false;
        let first = !state.sampled;
        if let Some(clip) = clip.filter(|_| !game) {
            let play = &clip.playback;
            if state.discontinuity != Some(play.discontinuity()) {
                state.elapsed = play.time as f64;
                state.discontinuity = Some(play.discontinuity());
                seek = true;
            }
            dt *= if play.paused { 0. } else { play.speed.abs() };
        }
        if first && config.paused && clip.is_none() && clock.is_none() {
            // A paused portrait can have a gaze target without an animation.
            let goal = config
                .target
                .and_then(|target| fit.direction(&transforms, target));
            state.current.gaze(goal, 1.);
            state.sampled = true;
        } else if !config.paused && (dt > 0. || seek) {
            state.sampled = true;
            if !seek {
                state.elapsed += f64::from(dt);
            }
            state.current.blink = if config.blink {
                blink(
                    state.elapsed,
                    config.seed.unwrap_or_else(|| entity.index().index()),
                )
            } else {
                0.
            };
            if dt > 0. || first && seek {
                let goal = config
                    .target
                    .and_then(|target| fit.direction(&transforms, target));
                // A capture that starts paused has no integration frames.
                // Settle at the initial point and freeze until playback resumes.
                state.current.gaze(goal, if dt > 0. { dt } else { 1. });
            }
        }
        if resumed || previous != state.current {
            motion.set_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_eyes_reach_the_same_point_and_release_it() {
        let eyes = [Vec3::X * 0.03, Vec3::NEG_X * 0.03];
        let target = Vec3::new(0.13, 0.12, 1.);
        let result = aim(eyes, target).unwrap();
        for (center, turn) in eyes.into_iter().zip(result) {
            let ray = Quat::from_rotation_y(0.33 * turn.x)
                * Quat::from_rotation_x(0.346 * turn.y)
                * Vec3::Z;
            assert!(ray.abs_diff_eq((target - center).normalize(), 1e-5));
        }
        let close = aim(eyes, Vec3::new(-1., 1., 0.01)).unwrap();
        assert!(close[0].x < close[1].x && close.iter().all(|v| v.abs().max_element() < 1.));
        assert_eq!(aim(eyes, Vec3::NEG_Z), None);
        let mut sample = Sample::default();
        sample.gaze(Some(result), 0.016);
        assert!(sample.gaze[0].x > 0. && sample.gaze[0].x < result[0].x);
        for _ in 0..60 {
            sample.gaze(None, 0.016);
        }
        assert_eq!(sample, Sample::default());
    }

    #[test]
    fn blinks_have_independent_repeatable_pauses_and_a_longer_release() {
        let samples = |seed| {
            (0..840)
                .map(|i| blink(i as f64 / 100., seed))
                .collect::<Vec<_>>()
        };
        let first = samples(7);
        assert_eq!(first, samples(7));
        assert_ne!(first, samples(71));
        let rising = first.windows(2).filter(|p| p[0] < p[1]).count();
        let falling = first.windows(2).filter(|p| p[0] > p[1]).count();
        assert!(first.contains(&1.) && falling > rising && rising > 0);
    }
}

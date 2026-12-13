//! Optional secondary motion on fitted MakeHuman hair attachments.
use super::*;
use human_core::recipe::{AttachmentSlot, HumanRecipe};

mod fit;
pub(super) use fit::Fit;

/// Simulate the supported hair attachment on this root. Both multipliers
/// must be finite and in 0.5..=2. Remove the component to restore CPU skinning.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
#[require(HumanHairStatus, ClothEpoch)]
pub struct HumanHair {
    pub stiffness: f32,
    pub damping: f32,
}

impl Default for HumanHair {
    fn default() -> Self {
        Self {
            stiffness: 1.,
            damping: 1.,
        }
    }
}

/// World-space air velocity in metres per second. It affects hair only.
#[derive(Resource, Clone, Copy, Default, Debug)]
pub struct HumanHairWind(pub Vec3);

/// The independent hair solver can fall back without disabling cloth or Jelly.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum HumanHairStatus {
    #[default]
    Waiting,
    Simulating {
        steps: u64,
        resets: u64,
    },
    Skinned(String),
}

/// Install after HumanPlugin. All three tinyNeDO plugins share one render system.
#[derive(Default)]
pub struct HumanHairPlugin;

impl Plugin for HumanHairPlugin {
    fn build(&self, app: &mut App) {
        install_runtime(app);
    }
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Long,
    Short,
    Ponytail,
    Braid,
    Afro,
}

impl Kind {
    pub(crate) fn asset(self) -> &'static str {
        match self {
            Self::Long => "human.hair/hair/long",
            Self::Short => "human.wardrobe/hair/short",
            Self::Ponytail => "human.hair/hair/ponytail",
            Self::Braid => "human.hair/hair/braid",
            Self::Afro => "human.wardrobe/hair/afro",
        }
    }

    pub(crate) fn resolve(recipe: &HumanRecipe) -> Option<Self> {
        let pinned = |id: &str, rev: &str| {
            recipe
                .packages
                .iter()
                .any(|p| p.id.as_str() == id && p.revision == rev)
        };
        if recipe.model.as_str() != "mh2.core/models/hm08"
            || recipe.geometry.proxy.is_some()
            || !pinned("mh2.core", "4f00e666-hm08-v2")
        {
            return None;
        }
        let attachment = recipe
            .attachments
            .iter()
            .find(|a| a.enabled && a.slot == AttachmentSlot::Hair)?;
        [
            Self::Long,
            Self::Short,
            Self::Ponytail,
            Self::Braid,
            Self::Afro,
        ]
        .into_iter()
        .find(|k| {
            k.asset() == attachment.asset.as_str()
                && if k.flowing() {
                    pinned("human.hair", "system-20240414-hm08-v1")
                } else {
                    pinned("human.wardrobe", WARDROBE_REVISION)
                }
        })
    }

    pub(super) fn flowing(self) -> bool {
        matches!(self, Self::Long | Self::Ponytail | Self::Braid)
    }
}

type Key = (Entity, u64, [u32; 2], Option<super::Key>);

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub head: Mat4,
    pub torso: Mat4,
    pub capsules: [Vec4; 16],
}

#[derive(Clone)]
pub(super) struct Input {
    key: Key,
    pub mesh: Handle<Mesh>,
    pub fit: Arc<Fit>,
    pub pose: Pose,
    pub samples: Arc<Vec<[f32; 4]>>,
    pub inverse: Mat4,
    pub wind: Vec3,
    pub elapsed: f64,
    discontinuity: (u64, u64),
    clip: Option<Arc<human_core::animation::AdaptedClip>>,
    policy: Option<RootMotion>,
}

impl Input {
    pub(super) fn tracks(&self, key: super::Key) -> bool {
        self.key.3 == Some(key)
    }
}

#[derive(Resource, Default, Clone)]
pub(super) struct Feedback(Arc<Mutex<HashMap<Key, (u64, HumanHairStatus)>>>);

type Roots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static HumanActive,
        &'static HumanInspection,
        &'static ClothEpoch,
        Option<&'static HumanAnimation>,
        Option<&'static HumanSkeleton>,
        &'static HumanHair,
        &'static mut HumanHairStatus,
    ),
>;

type Attachments<'w, 's> = Query<
    'w,
    's,
    (
        &'static HumanOwned,
        &'static Mesh3d,
        &'static GlobalTransform,
        Option<&'static HumanCpuSkin>,
        &'static Kind,
    ),
>;

#[allow(clippy::too_many_arguments)]
pub(super) fn collect(
    mut frames: ResMut<Frames>,
    available: Res<RenderAvailable>,
    feedback: Res<Feedback>,
    time: Res<Time>,
    wind: Res<HumanHairWind>,
    mut roots: Roots,
    surfaces: Surfaces,
    hair: Attachments,
    joints: Query<&GlobalTransform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut cache: Local<HashMap<Key, Result<Arc<Fit>, String>>>,
) {
    let previous = std::mem::take(&mut frames.hair);
    let mut live = HashSet::new();
    let mut reports = feedback.0.lock().unwrap();
    for (entity, active, human, epoch, anim, skeleton, settings, mut status) in &mut roots {
        let owned = |o: &HumanOwned| o.root == entity && o.generation == active.generation;
        let attachment = hair.iter().find(|(o, ..)| owned(o));
        let coupled = frames.inputs.iter().find(|f| {
            f.key.0 == entity
                && f.key.1 == active.generation
                && attachment.is_some_and(|(.., k)| k.flowing())
        });
        let key = (
            entity,
            active.generation,
            [settings.stiffness.to_bits(), settings.damping.to_bits()],
            coupled.map(|f| f.key),
        );
        live.insert(key);
        let last = reports
            .get(&key)
            .filter(|(e, _)| *e == epoch.0)
            .map(|(_, status)| status);
        let mut prepare = || -> Result<Input, String> {
            if !available.0 {
                return Err("Bevy render device is unavailable".into());
            }
            if let Some(HumanHairStatus::Skinned(reason)) = last {
                return Err(reason.clone());
            }
            let (_, mesh, transform, skin, &kind) =
                attachment.ok_or("requires hm08 and a supported hair attachment revision")?;
            let geometry = &skin.ok_or("requires cpu_full hair skinning")?.rest_geometry;
            let skeleton = skeleton.ok_or("requires a fitted UAL1 skeleton")?;
            let rig = human
                .generated
                .rig
                .as_ref()
                .filter(|r| r.id.as_str() == "ual.core/rigs/ual1")
                .ok_or("requires ual.core/rigs/ual1")?;
            let world = transform.to_matrix();
            let linear = Mat3::from_mat4(world);
            if !world.is_finite()
                || !(linear.transpose() * linear).abs_diff_eq(Mat3::IDENTITY, 1e-4)
                || linear.determinant() < 0.
            {
                return Err("requires a world scale of 1".into());
            }
            if !wind.0.is_finite() {
                return Err("non-finite hair wind".into());
            }
            let (_, body, ..) = surfaces
                .iter()
                .find(|(o, _, _, _, part, _)| owned(o) && matches!(part, crate::HumanPart::Body))
                .ok_or("missing body")?;
            let garment = surfaces
                .iter()
                .find(|(o, _, _, _, _, suit)| owned(o) && *suit);
            let fit = cache
                .entry(key)
                .or_insert_with(|| {
                    Fit::new(
                        kind,
                        *settings,
                        geometry,
                        &human.generated,
                        rig,
                        garment.and_then(|(_, _, _, s, ..)| s.map(|s| s.rest_geometry.as_ref())),
                        coupled.map(|f| f.topology.as_ref()),
                    )
                    .map(Arc::new)
                })
                .clone()?;
            let mut transforms = [Mat4::IDENTITY; 9];
            for (mat, &j) in transforms.iter_mut().zip(&fit.joints) {
                let id = skeleton.joints.get(j).ok_or("missing hair anchor")?;
                *mat = joints
                    .get(*id)
                    .map_err(|_| "missing hair anchor transform")?
                    .to_matrix();
                if !mat.is_finite() {
                    return Err("non-finite hair anchor".into());
                }
            }
            let head = transforms[0] * rig.inverse_binds[fit.joints[0]];
            let torso = transforms[2]
                * rig.inverse_binds[fit.joints[2]]
                * Mat4::from_translation(rig.rest_globals[fit.joints[2]].w_axis.truncate());
            let [h, n, _, l, le, lw, r, re, rw] = transforms.map(|m| m.w_axis.truncate());
            let s = fit.scale;
            let offset = |y, z| h + head.transform_vector3(Vec3::new(0., y, z) * s);
            let mut capsules = [Vec4::ZERO; 16];
            for (i, (a, b, radius)) in [
                (offset(-0.006, 0.008), offset(0.062, -0.009), 0.068),
                (n, h, 0.049),
                (n - Vec3::Y * 0.040 * s, l, 0.053),
                (n - Vec3::Y * 0.040 * s, r, 0.053),
                (l, le, 0.047),
                (le, lw, 0.035),
                (r, re, 0.047),
                (re, rw, 0.035),
            ]
            .into_iter()
            .enumerate()
            {
                capsules[2 * i] = a.extend(radius * s);
                capsules[2 * i + 1] = b.extend(0.);
            }
            let positions = |m: &Mesh3d| match meshes
                .get(&m.0)
                .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
            {
                Some(VertexAttributeValues::Float32x3(p)) => Ok(p),
                _ => Err("missing skinned collider positions"),
            };
            let skin = positions(body)?;
            let jacket = garment.map(|(_, m, ..)| positions(m)).transpose()?;
            let mut samples = Vec::with_capacity(fit.surface.samples.len());
            for &(shirt, i) in &fit.surface.samples {
                let ps = if shirt {
                    jacket.ok_or("missing shirt")?
                } else {
                    skin
                };
                let p = world.transform_point3(Vec3::from_array(
                    *ps.get(i).ok_or("collider topology changed")?,
                ));
                if !p.is_finite() {
                    return Err("non-finite hair collider".into());
                }
                samples.push(p.extend(0.).to_array());
            }
            Ok(Input {
                key,
                mesh: mesh.0.clone(),
                fit,
                pose: Pose {
                    head,
                    torso,
                    capsules,
                },
                samples: Arc::new(samples),
                inverse: world.inverse(),
                wind: wind.0.clamp_length_max(30.),
                elapsed: if anim.is_some_and(|a| a.playback.paused) {
                    0.
                } else {
                    time.delta_secs_f64()
                },
                discontinuity: (epoch.0, anim.map_or(0, |a| a.playback.discontinuity())),
                clip: anim.map(|a| a.clip.clone()),
                policy: anim.map(|a| a.playback.root_motion),
            })
        };
        let next = match prepare() {
            Ok(f) => {
                frames.hair.push(f);
                last.cloned().unwrap_or_default()
            }
            Err(reason) => HumanHairStatus::Skinned(reason),
        };
        if *status != next {
            match &next {
                HumanHairStatus::Skinned(reason) => {
                    warn!("tinyNeDO hair {entity:?} generation {}: {reason}", key.1)
                }
                HumanHairStatus::Simulating { .. }
                    if !matches!(*status, HumanHairStatus::Simulating { .. }) =>
                {
                    info!("tinyNeDO hair {entity:?} generation {} active", key.1)
                }
                _ => {}
            }
            *status = next;
        }
    }
    cache.retain(|key, _| live.contains(key));
    reports.retain(|key, _| live.contains(key));
    for old in previous {
        if !frames.hair.iter().any(|f| f.key == old.key)
            && let Some(m) = meshes.get_mut(&old.mesh)
        {
            m.into_inner();
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    programs: Option<Result<gpu::Programs, String>>,
    instances: HashMap<Key, Instance>,
}
struct Instance {
    solver: gpu::HairSolver,
    rejected: Option<gpu::Kind>,
    reported: usize,
    number: u64,
    discontinuity: (u64, u64),
    clip: Option<Arc<human_core::animation::AdaptedClip>>,
    policy: Option<RootMotion>,
}

impl State {
    #[cfg(test)]
    pub(super) fn solver_mut(&mut self, entity: Entity) -> Option<&mut gpu::HairSolver> {
        self.instances
            .iter_mut()
            .find(|(k, _)| k.0 == entity)
            .map(|(_, i)| &mut i.solver)
    }

    #[cfg(test)]
    pub(super) fn solver(&self, entity: Entity) -> Option<&gpu::HairSolver> {
        self.instances
            .iter()
            .find(|(k, _)| k.0 == entity)
            .map(|(_, i)| &i.solver)
    }

    /// Active network kernels and the kernel set each solver could not bind.
    #[cfg(test)]
    pub(super) fn networks(&self) -> Vec<(gpu::Active, Option<gpu::Kind>)> {
        self.instances
            .values()
            .map(|i| (i.solver.network(), i.rejected))
            .collect()
    }

    pub(super) fn retain(&mut self, inputs: &[Input]) {
        self.instances
            .retain(|key, _| inputs.iter().any(|i| i.key == *key));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &mut self,
        frames: &Frames,
        base: &Result<gpu::Programs, String>,
        kernels: Option<&gpu::Compiled>,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        bodies: &HashMap<super::Key, super::Instance>,
        errors: &HashMap<super::Key, String>,
        slice_for: impl Fn(&Handle<Mesh>, usize) -> Result<Option<gpu::MeshSlice>, String>,
        feedback: &Feedback,
    ) {
        for f in &frames.hair {
            let status = (|| -> Result<HumanHairStatus, String> {
                let base = base.as_ref().map_err(Clone::clone)?;
                let p = self
                    .programs
                    .get_or_insert_with(|| gpu::HairSolver::programs(d, base))
                    .as_ref()
                    .map_err(Clone::clone)?;
                let Some(slice) = slice_for(&f.mesh, f.fit.vertices.len())? else {
                    return Ok(HumanHairStatus::Waiting);
                };
                let trace = if let Some(key) = f.key.3 {
                    if let Some(reason) = errors.get(&key) {
                        return Err(reason.clone());
                    }
                    let Some(trace) = bodies
                        .get(&key)
                        .filter(|b| b.number == frames.number)
                        .and_then(|b| b.solver.trace.as_ref())
                    else {
                        return Ok(HumanHairStatus::Waiting);
                    };
                    Some(trace)
                } else {
                    None
                };
                if self
                    .instances
                    .get(&f.key)
                    .is_some_and(|i| !i.solver.same_surface(trace))
                {
                    self.instances.remove(&f.key);
                }
                let instance = match self.instances.entry(f.key) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(Instance {
                        solver: gpu::HairSolver::new(d, p, &f.fit, trace, slice.layout[0] * 4)?,
                        rejected: None,
                        reported: 0,
                        number: 0,
                        discontinuity: f.discontinuity,
                        clip: f.clip.clone(),
                        policy: f.policy,
                    }),
                };
                if let Some(reason) = super::backend::apply(
                    kernels,
                    instance.solver.network(),
                    &mut instance.rejected,
                    |k| instance.solver.select_network(d, k),
                ) {
                    info!(
                        "tinyNeDO hair {:?} keeps the existing network kernels: {reason}",
                        f.key.0
                    );
                }
                if gpu::profile::enabled()
                    && let Some(samples) = instance.solver.profile(d, q, frames.number)
                {
                    let what = format!("hair {:?} {:?}", f.key.0, instance.solver.network());
                    gpu::profile::report(&samples, &mut instance.reported, &what);
                }
                let same_clip = match (&instance.clip, &f.clip) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                };
                let reset = instance.number.wrapping_add(1) != frames.number
                    || instance.discontinuity != f.discontinuity
                    || instance.policy != f.policy
                    || !same_clip;
                instance
                    .solver
                    .advance(q, encoder, f, trace, reset, slice)?;
                instance.number = frames.number;
                instance.discontinuity = f.discontinuity;
                instance.clip = f.clip.clone();
                instance.policy = f.policy;
                Ok(HumanHairStatus::Simulating {
                    steps: instance.solver.steps,
                    resets: instance.solver.resets,
                })
            })()
            .unwrap_or_else(HumanHairStatus::Skinned);
            if matches!(status, HumanHairStatus::Skinned(_)) {
                self.instances.remove(&f.key);
            }
            feedback
                .0
                .lock()
                .unwrap()
                .insert(f.key, (f.discontinuity.0, status));
        }
    }
}

//! Engine-neutral build output. Writers for baked data and GLB read this model.
use crate::{
    AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, PackageId,
    animation::{ANIMATION_ADAPTER_VERSION, AdaptedClip, ClipVariant, RootMotionDelta},
    build::{GeneratedHuman, ResolvedHuman},
    geometry::{Bounds, RenderGeometry},
    recipe::RootMotion,
    rig::{FittedRig, Helper, Influence, LocalTransform, skin_render_geometry_with_matrices},
};
use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanGeometry, "/export", message)
}

/// One pinned input package: the revision selects it and the digest proves its content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLock {
    pub package: PackageId,
    pub revision: String,
    pub digest: ContentDigest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigIdentity {
    pub asset: AssetId,
    pub signature: ContentDigest,
    pub joints: usize,
    pub canonical_joints: usize,
}

/// A license or attribution text that a selected input package supplies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportNotice {
    pub package: PackageId,
    pub path: String,
    pub text: String,
}

/// Provenance of a built human. It is separate from the recipe schema and from package formats.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportIdentity {
    /// Recipe display label.
    pub label: String,
    /// Canonical JSON of the complete input recipe.
    pub recipe: String,
    pub build_key: ContentDigest,
    /// Version of the generator that made the data.
    pub generator: String,
    pub model: AssetId,
    pub model_digest: ContentDigest,
    pub packages: Vec<SourceLock>,
    pub rig: Option<RigIdentity>,
    pub animation_adapter_version: u32,
    pub notices: Vec<ExportNotice>,
}

/// A drawable surface without unused vertices.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportMesh {
    pub name: String,
    /// Attachment asset. `None` identifies the body or its proxy.
    pub asset: Option<AssetId>,
    pub material: AssetId,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    /// Complete normalized influences for each vertex. Empty when there is no rig.
    pub weights: Vec<Vec<Influence>>,
}

/// The fitted skeleton that the meshes are bound to.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportRig {
    pub asset: AssetId,
    pub signature: ContentDigest,
    pub names: Vec<String>,
    pub parents: Vec<Option<u32>>,
    pub rest_local: Vec<LocalTransform>,
    pub inverse_binds: Vec<Mat4>,
    pub canonical_joints: usize,
    /// Initial local transforms: the rest pose with the recipe body and face pose applied.
    pub pose_local: Vec<LocalTransform>,
}

impl ExportRig {
    pub fn globals(&self, locals: &[LocalTransform]) -> HumanResult<Vec<Mat4>> {
        if locals.len() != self.parents.len() {
            return Err(error("pose and rig joint counts differ"));
        }
        let mut globals: Vec<Mat4> = Vec::with_capacity(locals.len());
        for (index, local) in locals.iter().enumerate() {
            let matrix = match self.parents[index] {
                Some(parent) => {
                    *globals
                        .get(parent as usize)
                        .ok_or_else(|| error("rig parents are not ordered before children"))?
                        * local.matrix()
                }
                None => local.matrix(),
            };
            globals.push(matrix);
        }
        Ok(globals)
    }

    /// The joints that only shape the skin. A clip has no samples of them.
    pub fn helpers(&self) -> Vec<Helper> {
        let names = self.names.iter().map(String::as_str);
        crate::rig::helpers(names.zip(self.rest_local.iter().copied()))
    }

    /// The transform of each joint at a time of a clip: the initial pose, the joints of the
    /// clip, and the helpers that follow them.
    pub fn posed(&self, clip: &BakedClip, time: f32) -> Vec<LocalTransform> {
        let mut locals = self.pose_local.clone();
        for (local, sample) in locals.iter_mut().zip(clip.sample(time)) {
            *local = sample;
        }
        for helper in self.helpers() {
            locals[helper.joint] = helper.follow(&locals[helper.driver]);
        }
        locals
    }

    /// Skinning matrices for a set of local transforms.
    pub fn joint_matrices(&self, locals: &[LocalTransform]) -> HumanResult<Vec<Mat4>> {
        crate::rig::joint_matrices(&self.globals(locals)?, &self.inverse_binds)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportHuman {
    pub identity: ExportIdentity,
    /// The body first, then the attachments in draw order.
    pub meshes: Vec<ExportMesh>,
    pub rig: Option<ExportRig>,
    pub bounds: Bounds,
}

/// Remove vertices that no triangle uses. Helper and masked vertices stay out of the output.
fn compact(
    name: String,
    asset: Option<AssetId>,
    material: AssetId,
    geometry: &RenderGeometry,
    weights: &[Vec<Influence>],
) -> HumanResult<ExportMesh> {
    let count = geometry.positions.len();
    if geometry.normals.len() != count
        || geometry.uvs.len() != count
        || !geometry.indices.len().is_multiple_of(3)
        || (!weights.is_empty() && weights.len() != count)
    {
        return Err(error(format!("{name} has inconsistent vertex buffers")));
    }
    let mut remap = vec![u32::MAX; count];
    let mut mesh = ExportMesh {
        name,
        asset,
        material,
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::with_capacity(geometry.indices.len()),
        weights: Vec::new(),
    };
    for index in &geometry.indices {
        let source = *index as usize;
        let slot = remap
            .get_mut(source)
            .ok_or_else(|| error(format!("{} has an index outside its vertices", mesh.name)))?;
        if *slot == u32::MAX {
            *slot = mesh.positions.len() as u32;
            mesh.positions.push(geometry.positions[source]);
            mesh.normals.push(geometry.normals[source]);
            mesh.uvs.push(geometry.uvs[source]);
            if !weights.is_empty() {
                mesh.weights.push(weights[source].clone());
            }
        }
        mesh.indices.push(*slot);
    }
    Ok(mesh)
}

/// Collect the build result and its identity. `body_material` is the resolved skin material.
pub fn export_human(
    resolved: &ResolvedHuman,
    generated: &GeneratedHuman,
    body_material: AssetId,
    notices: Vec<ExportNotice>,
) -> HumanResult<ExportHuman> {
    let recipe = resolved.recipe.recipe();
    let mut packages = recipe
        .packages
        .iter()
        .map(|pin| {
            let entry = resolved.catalog.packages.get(&pin.id).ok_or_else(|| {
                HumanError::new(
                    ErrorCode::HumanMissingAsset,
                    "/packages",
                    "a pinned package is absent from the catalog",
                )
            })?;
            Ok(SourceLock {
                package: pin.id.clone(),
                revision: pin.revision.clone(),
                digest: entry.digest,
            })
        })
        .collect::<HumanResult<Vec<_>>>()?;
    packages.sort_by(|a, b| a.package.cmp(&b.package));
    let rig = generated.rig.as_ref().map(|rig| export_rig(rig, generated));
    let mut meshes = vec![compact(
        "body".into(),
        None,
        body_material,
        &generated.body,
        &generated.body_weights,
    )?];
    for (index, part) in generated.attachments.iter().enumerate() {
        let label = part.asset.as_str().rsplit('/').next().unwrap_or("part");
        meshes.push(compact(
            format!("part{index}.{label}"),
            Some(part.asset.clone()),
            part.material.clone(),
            &part.geometry,
            &part.skin_weights,
        )?);
    }
    if rig.is_some()
        && meshes
            .iter()
            .any(|mesh| mesh.weights.len() != mesh.positions.len())
    {
        return Err(error("a rigged surface has no complete skin weights"));
    }
    let mut points = meshes.iter().flat_map(|mesh| &mesh.positions);
    let first = *points
        .next()
        .ok_or_else(|| error("the build has no visible vertex"))?;
    let mut bounds = Bounds {
        min: first,
        max: first,
    };
    for point in points {
        bounds.min = bounds.min.min(*point);
        bounds.max = bounds.max.max(*point);
    }
    Ok(ExportHuman {
        identity: ExportIdentity {
            label: recipe.id.clone(),
            recipe: resolved.recipe.canonical_json()?,
            build_key: generated.build_key,
            generator: env!("CARGO_PKG_VERSION").into(),
            model: recipe.model.clone(),
            model_digest: resolved.model.digest,
            packages,
            rig: generated.rig.as_ref().map(|rig| RigIdentity {
                asset: rig.id.clone(),
                signature: rig.signature,
                joints: rig.bones.len(),
                canonical_joints: rig.canonical_joints,
            }),
            animation_adapter_version: ANIMATION_ADAPTER_VERSION,
            notices,
        },
        meshes,
        rig,
        bounds,
    })
}

fn export_rig(rig: &FittedRig, generated: &GeneratedHuman) -> ExportRig {
    let rest_local: Vec<_> = rig.bones.iter().map(|bone| bone.rest_local).collect();
    ExportRig {
        asset: rig.id.clone(),
        signature: rig.signature,
        names: rig.bones.iter().map(|bone| bone.name.clone()).collect(),
        parents: rig.bones.iter().map(|bone| bone.parent).collect(),
        pose_local: generated
            .pose
            .as_ref()
            .map_or_else(|| rest_local.clone(), |pose| pose.local.clone()),
        rest_local,
        inverse_binds: rig.inverse_binds.clone(),
        canonical_joints: rig.canonical_joints,
    }
}

impl ExportHuman {
    /// Remove helper vertices from a prebuilt render stream. Use the same
    /// first-index order as the portable export.
    pub fn compact_meshes(&mut self) -> HumanResult<()> {
        for mesh in &mut self.meshes {
            let geometry = RenderGeometry {
                positions: std::mem::take(&mut mesh.positions),
                normals: std::mem::take(&mut mesh.normals),
                uvs: std::mem::take(&mut mesh.uvs),
                indices: std::mem::take(&mut mesh.indices),
                ..Default::default()
            };
            *mesh = compact(
                mesh.name.clone(),
                mesh.asset.clone(),
                mesh.material.clone(),
                &geometry,
                &mesh.weights,
            )?;
        }
        Ok(())
    }

    /// Apply the initial pose to the vertices and remove the rig.
    /// The complete weights are used, not a reduced set.
    pub fn into_static(mut self) -> HumanResult<Self> {
        let Some(rig) = self.rig.take() else {
            return Ok(self);
        };
        let matrices = rig.joint_matrices(&rig.pose_local)?;
        for mesh in &mut self.meshes {
            let geometry = RenderGeometry {
                positions: std::mem::take(&mut mesh.positions),
                normals: std::mem::take(&mut mesh.normals),
                ..Default::default()
            };
            let posed = skin_render_geometry_with_matrices(&geometry, &mesh.weights, &matrices)?;
            mesh.positions = posed.positions;
            mesh.normals = posed.normals;
            mesh.weights.clear();
        }
        self.bounds = Bounds::from_positions(
            &self
                .meshes
                .iter()
                .flat_map(|mesh| mesh.positions.iter().copied())
                .collect::<Vec<_>>(),
        )?;
        Ok(self)
    }
}

/// An adapted clip with its root-motion policy applied to the root track.
#[derive(Clone, Debug)]
pub struct BakedClip {
    pub id: AssetId,
    /// Source clip name. Root-motion source clips get the suffix `_RM`.
    pub name: String,
    pub variant: ClipVariant,
    pub source_digest: ContentDigest,
    pub rig_signature: ContentDigest,
    pub adapter_version: u32,
    pub duration: f32,
    pub times: Vec<f32>,
    /// One local transform for each canonical joint at each time. The helpers of the rig follow
    /// from them, see [`ExportRig::helpers`].
    pub samples: Vec<Vec<LocalTransform>>,
    pub root_motion: RootMotion,
    /// Root displacement of one complete clip. The root track contains it only for `preserve`.
    pub cycle: RootMotionDelta,
}

impl BakedClip {
    /// Local transforms of the canonical joints at `time`, with linear interpolation.
    /// This is the motion that a file with this clip must give.
    pub fn sample(&self, time: f32) -> Vec<LocalTransform> {
        let Some(last) = self.times.len().checked_sub(1) else {
            return Vec::new();
        };
        // The first and last keys are returned without arithmetic.
        if time <= self.times[0] {
            return self.samples[0].clone();
        }
        if time >= self.times[last] {
            return self.samples[last].clone();
        }
        let upper = self.times.partition_point(|key| *key <= time).min(last);
        let lower = upper.saturating_sub(1);
        let (start, end) = (self.times[lower], self.times[upper]);
        let factor = if end > start {
            ((time - start) / (end - start)).clamp(0.0, 1.0)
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
    }
}

/// Write the root-motion policy into the root track once. Later playback must not apply it again.
pub fn bake_clip(clip: &AdaptedClip, policy: RootMotion) -> BakedClip {
    let start = clip
        .samples
        .first()
        .and_then(|sample| sample.first().copied());
    let end = clip
        .samples
        .last()
        .and_then(|sample| sample.first().copied());
    let mut samples = clip.samples.clone();
    if let Some(start) = start {
        for sample in &mut samples {
            let Some(root) = sample.first_mut() else {
                continue;
            };
            match policy {
                RootMotion::InPlace => {
                    let rise = root.translation.y - start.translation.y;
                    root.translation = start.translation + Vec3::new(0.0, rise, 0.0);
                }
                RootMotion::Preserve => {}
                RootMotion::Extract => *root = start,
            }
        }
    }
    let cycle = match (start, end) {
        (Some(start), Some(end)) => RootMotionDelta {
            translation: end.translation - start.translation,
            rotation: (end.rotation * start.rotation.inverse()).normalize(),
        },
        _ => RootMotionDelta::default(),
    };
    BakedClip {
        id: clip.id.clone(),
        name: match clip.variant {
            ClipVariant::InPlace => clip.source_name.clone(),
            ClipVariant::RootMotion => format!("{}_RM", clip.source_name),
        },
        variant: clip.variant,
        source_digest: clip.source_digest,
        rig_signature: clip.rig_signature,
        adapter_version: clip.adapter_version,
        duration: clip.duration,
        times: clip.times.clone(),
        samples,
        root_motion: policy,
        cycle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    fn clip() -> AdaptedClip {
        let root = |x: f32, y: f32, turn: f32| LocalTransform {
            translation: Vec3::new(x, y, 2.0 * x),
            rotation: Quat::from_rotation_y(turn),
            scale: Vec3::ONE,
        };
        let child = LocalTransform {
            translation: Vec3::new(0.0, 1.0, 0.0),
            ..Default::default()
        };
        AdaptedClip {
            id: "test.core/animations/root_motion/Walk".parse().unwrap(),
            source_name: "Walk".into(),
            variant: ClipVariant::RootMotion,
            source_digest: ContentDigest::of(b"clip"),
            rig_signature: ContentDigest::of(b"rig"),
            adapter_version: ANIMATION_ADAPTER_VERSION,
            duration: 1.0,
            times: vec![0.0, 0.5, 1.0],
            samples: vec![
                vec![root(0.1, 0.0, 0.0), child],
                vec![root(0.6, 0.2, 0.3), child],
                vec![root(1.1, 0.0, 0.6), child],
            ],
            rest_root: LocalTransform::default(),
            holds: Vec::new(),
        }
    }

    #[test]
    fn each_policy_writes_the_root_track_once() {
        let source = clip();
        let preserve = bake_clip(&source, RootMotion::Preserve);
        assert_eq!(preserve.samples, source.samples);
        assert_eq!(preserve.name, "Walk_RM");
        assert!((preserve.cycle.translation - Vec3::new(1.0, 0.0, 2.0)).length() < 1e-6);
        assert!((preserve.cycle.rotation.to_axis_angle().1 - 0.6).abs() < 1e-5);

        let in_place = bake_clip(&source, RootMotion::InPlace);
        let middle = in_place.samples[1][0];
        // The horizontal position stays at the first key. Height and turn stay in the track.
        assert!((middle.translation - Vec3::new(0.1, 0.2, 0.2)).length() < 1e-6);
        assert_eq!(middle.rotation, source.samples[1][0].rotation);

        // Sampling interpolates between keys and stops at the ends.
        assert!((preserve.sample(0.25)[0].translation.x - 0.35).abs() < 1e-6);
        assert_eq!(preserve.sample(9.0), source.samples[2]);
        assert_eq!(preserve.sample(-1.0), source.samples[0]);

        let extract = bake_clip(&source, RootMotion::Extract);
        assert!(extract.samples.iter().all(|s| s[0] == source.samples[0][0]));
        assert_eq!(extract.cycle, preserve.cycle);
        // No policy changes another joint.
        for baked in [&preserve, &in_place, &extract] {
            assert!(baked.samples.iter().all(|s| s[1] == source.samples[0][1]));
        }
    }

    #[test]
    fn compaction_keeps_only_drawn_vertices_and_their_weights() {
        let geometry = RenderGeometry {
            positions: (0..5).map(|i| Vec3::splat(i as f32)).collect(),
            normals: vec![Vec3::Y; 5],
            uvs: (0..5).map(|i| Vec2::splat(i as f32)).collect(),
            indices: vec![4, 2, 1],
            coarse: Vec::new(),
            render_to_logical: (0..5).collect(),
        };
        let weights: Vec<_> = (0..5)
            .map(|bone| vec![Influence { bone, weight: 1.0 }])
            .collect();
        let mesh = compact(
            "body".into(),
            None,
            "test.core/materials/skin".parse().unwrap(),
            &geometry,
            &weights,
        )
        .unwrap();
        assert_eq!(mesh.indices, [0, 1, 2]);
        assert_eq!(
            mesh.positions,
            [Vec3::splat(4.0), Vec3::splat(2.0), Vec3::splat(1.0)]
        );
        assert_eq!(mesh.uvs[1], Vec2::splat(2.0));
        assert_eq!(
            mesh.weights.iter().map(|w| w[0].bone).collect::<Vec<_>>(),
            [4, 2, 1]
        );
        let mut broken = geometry.clone();
        broken.indices = vec![0, 1, 9];
        assert!(compact("x".into(), None, mesh.material.clone(), &broken, &[]).is_err());
    }
}

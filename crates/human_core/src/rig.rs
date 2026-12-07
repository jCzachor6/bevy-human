use crate::{AssetId, ContentDigest, ErrorCode, HumanError, HumanResult};
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTransform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for LocalTransform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl LocalTransform {
    pub fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
    pub fn is_valid(self) -> bool {
        self.translation.is_finite()
            && self.scale.is_finite()
            && self.scale.abs().min_element() > 1e-8
            && self.rotation.is_finite()
            && (self.rotation.length_squared() - 1.0).abs() <= 1e-5
    }
}

#[derive(Clone, Debug)]
pub struct BoneDefinition {
    pub name: String,
    pub parent: Option<u32>,
    pub rest_local: LocalTransform,
    pub landmark_vertices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct Influence {
    pub bone: u32,
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub struct RigDefinition {
    pub id: AssetId,
    pub base_digest: ContentDigest,
    pub bones: Vec<BoneDefinition>,
    pub weights: Vec<Vec<Influence>>,
}

impl RigDefinition {
    pub fn validate(&self, vertex_count: usize) -> HumanResult<()> {
        let fail = |message| HumanError::new(ErrorCode::HumanRig, "", message);
        if self.bones.is_empty() || self.bones.iter().filter(|b| b.parent.is_none()).count() != 1 {
            return Err(fail("rig must have one root"));
        }
        let mut names = BTreeSet::new();
        for bone in &self.bones {
            if bone.name.is_empty()
                || !names.insert(&bone.name)
                || !bone.rest_local.is_valid()
                || bone
                    .landmark_vertices
                    .iter()
                    .any(|v| *v as usize >= vertex_count)
            {
                return Err(fail("invalid bone name, transform, or landmark"));
            }
            // Iterative ancestry walk also supports parents stored after their children.
            let mut parent = bone.parent;
            let mut steps = 0;
            while let Some(index) = parent {
                steps += 1;
                if steps > self.bones.len() {
                    return Err(fail("rig has a parent cycle"));
                }
                parent = self
                    .bones
                    .get(index as usize)
                    .ok_or_else(|| fail("rig parent is absent"))?
                    .parent;
            }
        }
        if self.weights.len() != vertex_count {
            return Err(fail("skin weight list must match logical vertex count"));
        }
        for influences in &self.weights {
            let mut ids = BTreeSet::new();
            let mut sum = 0.0;
            for influence in influences {
                if influence.bone as usize >= self.bones.len()
                    || !influence.weight.is_finite()
                    || influence.weight < 0.0
                    || !ids.insert(influence.bone)
                {
                    return Err(fail("invalid or duplicate skin influence"));
                }
                sum += influence.weight;
            }
            if (sum - 1.0_f32).abs() > 1e-6 {
                return Err(fail(
                    "skin weights must sum to 1, including an explicit fallback for unweighted vertices",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct FittedRig {
    pub id: AssetId,
    pub signature: ContentDigest,
    pub bones: Vec<BoneDefinition>,
    pub inverse_binds: Vec<Mat4>,
    pub weights: Vec<Vec<Influence>>,
}

/// Imported UAL variants remain separate. The canonical joint list is never renamed.
#[derive(Clone, Debug)]
pub struct Ual1Profile {
    pub in_place_digest: ContentDigest,
    pub root_motion_digest: ContentDigest,
    pub canonical_joint_names: Vec<String>,
    pub source_rest: Vec<LocalTransform>,
    pub source_parents: Vec<Option<u32>>,
}

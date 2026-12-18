use crate::{AssetId, ContentDigest, ErrorCode, HumanError, HumanResult, geometry::RenderGeometry};
use glam::{Mat4, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// The canonical UAL1 skin order. Do not sort or rename these joints.
pub const UAL1_JOINT_COUNT: usize = 65;
/// Bevy's PBR skin storage supports 256 joints.
pub const MAX_GPU_JOINTS: usize = 256;
/// Accepted roundoff for normalized skin weights.
pub const SKIN_WEIGHT_TOLERANCE: f32 = 1e-6;
/// Negative transferred weights at or above this magnitude are roundoff.
pub const TRANSFER_NEGATIVE_TOLERANCE: f32 = 1e-6;

pub const UAL1_JOINT_NAMES: [&str; UAL1_JOINT_COUNT] = [
    "root",
    "pelvis",
    "spine_01",
    "spine_02",
    "spine_03",
    "neck_01",
    "Head",
    "clavicle_l",
    "upperarm_l",
    "lowerarm_l",
    "hand_l",
    "index_01_l",
    "index_02_l",
    "index_03_l",
    "index_04_leaf_l",
    "middle_01_l",
    "middle_02_l",
    "middle_03_l",
    "middle_04_leaf_l",
    "pinky_01_l",
    "pinky_02_l",
    "pinky_03_l",
    "pinky_04_leaf_l",
    "ring_01_l",
    "ring_02_l",
    "ring_03_l",
    "ring_04_leaf_l",
    "thumb_01_l",
    "thumb_02_l",
    "thumb_03_l",
    "thumb_04_leaf_l",
    "clavicle_r",
    "upperarm_r",
    "lowerarm_r",
    "hand_r",
    "index_01_r",
    "index_02_r",
    "index_03_r",
    "index_04_leaf_r",
    "middle_01_r",
    "middle_02_r",
    "middle_03_r",
    "middle_04_leaf_r",
    "pinky_01_r",
    "pinky_02_r",
    "pinky_03_r",
    "pinky_04_leaf_r",
    "ring_01_r",
    "ring_02_r",
    "ring_03_r",
    "ring_04_leaf_r",
    "thumb_01_r",
    "thumb_02_r",
    "thumb_03_r",
    "thumb_04_leaf_r",
    "thigh_l",
    "calf_l",
    "foot_l",
    "ball_l",
    "ball_leaf_l",
    "thigh_r",
    "calf_r",
    "foot_r",
    "ball_r",
    "ball_leaf_r",
];

pub const UAL1_JOINT_PARENTS: [Option<u32>; UAL1_JOINT_COUNT] = [
    None,
    Some(0),
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    Some(5),
    Some(4),
    Some(7),
    Some(8),
    Some(9),
    Some(10),
    Some(11),
    Some(12),
    Some(13),
    Some(10),
    Some(15),
    Some(16),
    Some(17),
    Some(10),
    Some(19),
    Some(20),
    Some(21),
    Some(10),
    Some(23),
    Some(24),
    Some(25),
    Some(10),
    Some(27),
    Some(28),
    Some(29),
    Some(4),
    Some(31),
    Some(32),
    Some(33),
    Some(34),
    Some(35),
    Some(36),
    Some(37),
    Some(34),
    Some(39),
    Some(40),
    Some(41),
    Some(34),
    Some(43),
    Some(44),
    Some(45),
    Some(34),
    Some(47),
    Some(48),
    Some(49),
    Some(34),
    Some(51),
    Some(52),
    Some(53),
    Some(1),
    Some(55),
    Some(56),
    Some(57),
    Some(58),
    Some(1),
    Some(60),
    Some(61),
    Some(62),
    Some(63),
];

/// A place on a body that a game binds items and measurements to. A role does not depend on
/// the joint names of a rig: a [`JointRoleMap`] names the joint of each role for one rig.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JointRole {
    Head,
    /// The upper torso, where a pack, a quiver or a harness sits.
    Chest,
    Pelvis,
    /// The joint of the left shoulder.
    LeftShoulder,
    RightShoulder,
    LeftHand,
    RightHand,
    LeftFoot,
    RightFoot,
}

impl JointRole {
    /// Every role, in the order of [`Self::index`].
    pub const ALL: [JointRole; 9] = [
        JointRole::Head,
        JointRole::Chest,
        JointRole::Pelvis,
        JointRole::LeftShoulder,
        JointRole::RightShoulder,
        JointRole::LeftHand,
        JointRole::RightHand,
        JointRole::LeftFoot,
        JointRole::RightFoot,
    ];
    /// The place of the role in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The joint of each role for one rig, as data. A rig that has no joint for a role leaves the
/// role out. Another rig supplies its own map; the code that binds items reads only this type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointRoleMap {
    /// A name for diagnostics, for example `ual1`.
    pub id: &'static str,
    /// The joint name of each role that the rig has.
    pub roles: &'static [(JointRole, &'static str)],
    /// The names of the left and the right eye joint, when the rig has them. These are
    /// not canonical joints: a rig without a face has none.
    pub eyes: Option<[&'static str; 2]>,
}

impl JointRoleMap {
    /// The joint name of a role, or `None` when the rig has no joint for it.
    pub fn joint_name(&self, role: JointRole) -> Option<&'static str> {
        self.roles
            .iter()
            .find(|(candidate, _)| *candidate == role)
            .map(|(_, name)| *name)
    }
    /// The index of the joint of a role in a list of joint names.
    pub fn joint_index<S: AsRef<str>>(&self, role: JointRole, names: &[S]) -> Option<usize> {
        let wanted = self.joint_name(role)?;
        names.iter().position(|name| name.as_ref() == wanted)
    }

    /// The weight of each joint in an upper-body layer: 1 for the spine from its first joint up
    /// and everything that hangs on it (arms, hands, fingers, neck and head), 0 for the rest.
    ///
    /// It follows the hierarchy and the roles, not joint names or indices. The first joint of the
    /// spine is the child of the [`JointRole::Pelvis`] joint on the way to the
    /// [`JointRole::Chest`] joint. The thighs are children of the pelvis too, but they are not on
    /// that way, so the legs stay in the lower body. `parents` holds the parent of each joint in
    /// the order of `names`. The result is `None` when the rig has no pelvis or no chest, or when
    /// the chest does not hang below the pelvis.
    pub fn upper_body_mask<S: AsRef<str>>(
        &self,
        names: &[S],
        parents: &[Option<u32>],
    ) -> Option<Vec<f32>> {
        let count = names.len().min(parents.len());
        let pelvis = self.joint_index(JointRole::Pelvis, &names[..count])?;
        let chest = self.joint_index(JointRole::Chest, &names[..count])?;
        if pelvis == chest {
            return None;
        }
        let parent = |joint: usize| parents[joint].map(|parent| parent as usize);
        let mut spine = chest;
        for _ in 0..count {
            match parent(spine) {
                Some(above) if above == pelvis => break,
                Some(above) if above < count => spine = above,
                _ => return None,
            }
        }
        if parent(spine) != Some(pelvis) {
            return None;
        }
        Some(
            (0..count)
                .map(|joint| {
                    let mut at = Some(joint);
                    for _ in 0..count {
                        match at {
                            Some(found) if found == spine => return 1.0,
                            Some(found) => at = parent(found).filter(|above| *above < count),
                            None => break,
                        }
                    }
                    0.0
                })
                .collect(),
        )
    }
}

/// The roles of the canonical UAL1 skeleton. `Chest` is the last spine joint, `spine_03`.
pub const UAL1_ROLES: JointRoleMap = JointRoleMap {
    id: "ual1",
    roles: &[
        (JointRole::Head, "Head"),
        (JointRole::Chest, "spine_03"),
        (JointRole::Pelvis, "pelvis"),
        (JointRole::LeftShoulder, "upperarm_l"),
        (JointRole::RightShoulder, "upperarm_r"),
        (JointRole::LeftHand, "hand_l"),
        (JointRole::RightHand, "hand_r"),
        (JointRole::LeftFoot, "foot_l"),
        (JointRole::RightFoot, "foot_r"),
    ],
    eyes: Some(["eye.L", "eye.R"]),
};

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

#[derive(Clone, Copy, Debug, PartialEq)]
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
            if (sum - 1.0_f32).abs() > SKIN_WEIGHT_TOLERANCE {
                return Err(fail(
                    "skin weights must sum to 1, including an explicit fallback for unweighted vertices",
                ));
            }
        }
        Ok(())
    }
}

/// One source MakeHuman bone definition. The indices address the imported skeleton order.
#[derive(Clone, Debug)]
pub struct SourceBoneDefinition {
    pub name: String,
    pub parent: Option<u32>,
    pub head: String,
    pub tail: String,
    pub plane: String,
}

/// Source landmarks and raw influences resolved against the actual body vertex order.
#[derive(Clone, Debug)]
pub struct RigAssets {
    pub id: AssetId,
    pub base_digest: ContentDigest,
    pub profile: Ual1Profile,
    pub joints: BTreeMap<String, Vec<u32>>,
    pub planes: BTreeMap<String, Vec<String>>,
    pub source_bones: Vec<SourceBoneDefinition>,
    pub source_weights: Vec<Vec<Influence>>,
}

/// Source UAL rest data used to fit target orientations without copying source lengths.
#[derive(Clone, Debug)]
pub struct Ual1Profile {
    pub source_digest: ContentDigest,
    /// The `_RM` GLB has its own source identity but the same canonical rest skeleton.
    pub source_root_motion_digest: ContentDigest,
    pub joint_names: Vec<String>,
    pub joint_parents: Vec<Option<u32>>,
    pub source_rest_global: Vec<Mat4>,
    pub source_rest_local: Vec<LocalTransform>,
    pub source_inverse_binds: Vec<Mat4>,
    /// The parent of `root` in the source scene (normally `Armature`).
    pub source_armature_rotation: Quat,
}

#[derive(Clone, Debug)]
pub struct FittedRig {
    pub id: AssetId,
    pub signature: ContentDigest,
    pub bones: Vec<BoneDefinition>,
    /// Parent-ordered fitted global rest transforms in human-local mesh space.
    pub rest_globals: Vec<Mat4>,
    /// Inverse of each fitted global rest transform in the same space.
    pub inverse_binds: Vec<Mat4>,
    /// Complete normalized influences for every logical body vertex.
    pub weights: Vec<Vec<Influence>>,
    pub canonical_joints: usize,
    /// Each imported source bone resolves to one target bone. No source influence is dropped.
    pub source_to_target: Vec<u32>,
}

impl FittedRig {
    /// The roles of this rig. Every fitted rig is a UAL1 rig today. A second rig profile
    /// returns its own map here.
    pub fn roles(&self) -> &'static JointRoleMap {
        &UAL1_ROLES
    }
    /// The weight of each canonical joint in an upper-body layer, see
    /// [`JointRoleMap::upper_body_mask`]. It is `None` when the roles of the rig do not give a
    /// spine.
    pub fn upper_body_mask(&self) -> Option<Vec<f32>> {
        let bones = &self.bones[..self.canonical_joints.min(self.bones.len())];
        let names = bones
            .iter()
            .map(|bone| bone.name.as_str())
            .collect::<Vec<_>>();
        let parents = bones.iter().map(|bone| bone.parent).collect::<Vec<_>>();
        self.roles().upper_body_mask(&names, &parents)
    }
    /// The fitted rest position of the joint with this name, in human-local mesh space.
    pub fn rest_point(&self, name: &str) -> Option<Vec3> {
        let index = self.bones.iter().position(|bone| bone.name == name)?;
        let point = self.rest_globals.get(index)?.transform_point3(Vec3::ZERO);
        point.is_finite().then_some(point)
    }
    /// The fitted rest position of the joint of a role.
    pub fn role_point(&self, role: JointRole) -> Option<Vec3> {
        self.rest_point(self.roles().joint_name(role)?)
    }
    /// The body landmarks that the joints of this rig give, for the fitted dimensions.
    pub fn landmarks(&self) -> crate::deform::BodyLandmarks {
        let eyes = self
            .roles()
            .eyes
            .and_then(|[left, right]| Some([self.rest_point(left)?, self.rest_point(right)?]));
        crate::deform::BodyLandmarks {
            left_foot: self.role_point(JointRole::LeftFoot),
            right_foot: self.role_point(JointRole::RightFoot),
            left_shoulder: self.role_point(JointRole::LeftShoulder),
            right_shoulder: self.role_point(JointRole::RightShoulder),
            eye_joints: eyes,
            eye_anchors: None,
        }
    }
    pub fn validate(&self, vertex_count: usize) -> HumanResult<()> {
        if self.bones.len() < self.canonical_joints
            || self.canonical_joints != UAL1_JOINT_COUNT
            || self.rest_globals.len() != self.bones.len()
            || self.inverse_binds.len() != self.bones.len()
            || self.source_to_target.is_empty()
        {
            return Err(rig_error("fitted rig array sizes differ"));
        }
        let definition = RigDefinition {
            id: self.id.clone(),
            base_digest: self.signature,
            bones: self.bones.clone(),
            weights: self.weights.clone(),
        };
        definition.validate(vertex_count)?;
        for (index, name) in UAL1_JOINT_NAMES.iter().enumerate() {
            if self.bones[index].name != *name
                || self.bones[index].parent != UAL1_JOINT_PARENTS[index]
            {
                return Err(rig_error("canonical UAL1 joint names or parents changed"));
            }
        }
        let mut computed = Vec::with_capacity(self.bones.len());
        for (index, bone) in self.bones.iter().enumerate() {
            let matrix = match bone.parent {
                Some(parent) => {
                    let parent = *computed.get(parent as usize).ok_or_else(|| {
                        rig_error("fitted parent is absent or stored after its child")
                    })?;
                    parent * bone.rest_local.matrix()
                }
                None => bone.rest_local.matrix(),
            };
            if !matrix.is_finite() {
                return Err(rig_error("fitted global rest transform is not finite"));
            }
            let rest = self.rest_globals[index];
            if (rest - matrix)
                .to_cols_array()
                .iter()
                .any(|v| v.abs() > 1e-5)
            {
                return Err(rig_error(
                    "fitted local and global rest transforms disagree",
                ));
            }
            let inverse = self.inverse_binds[index];
            if !inverse.is_finite() || inverse.determinant().abs() < 1e-10 {
                return Err(rig_error("fitted inverse bind is non-finite or singular"));
            }
            let identity = matrix * inverse;
            if (identity - Mat4::IDENTITY)
                .to_cols_array()
                .iter()
                .any(|v| v.abs() > 1e-5)
            {
                return Err(rig_error(
                    "fitted inverse bind does not invert its rest transform",
                ));
            }
            computed.push(matrix);
        }
        for (source, target) in self.source_to_target.iter().enumerate() {
            if *target as usize >= self.bones.len() {
                return Err(rig_error(format!(
                    "source bone {source} maps outside the fitted rig"
                )));
            }
        }
        Ok(())
    }

    pub fn joint_matrices(&self, pose_globals: &[Mat4]) -> HumanResult<Vec<Mat4>> {
        joint_matrices(pose_globals, &self.inverse_binds)
    }

    /// Expand logical body weights to a render surface through its logical map.
    pub fn render_weights(&self, geometry: &RenderGeometry) -> HumanResult<Vec<Vec<Influence>>> {
        if geometry.render_to_logical.len() != geometry.positions.len() {
            return Err(rig_error("render surface has no complete logical map"));
        }
        geometry
            .render_to_logical
            .iter()
            .map(|index| {
                self.weights
                    .get(*index as usize)
                    .cloned()
                    .ok_or_else(|| rig_error("render vertex points outside the fitted weights"))
            })
            .collect()
    }
}

/// One source bone resolves to a canonical UAL target when its name belongs to the reviewed map.
/// Unmapped facial and deformation bones become supplementary target bones after the 65 UAL slots.
pub fn source_bone_target(name: &str) -> Option<String> {
    match name {
        "root" | "pelvis.L" | "pelvis.R" => return Some("pelvis".into()),
        "spine05" | "spine04" => return Some("spine_01".into()),
        "spine03" => return Some("spine_02".into()),
        "spine02" | "spine01" => return Some("spine_03".into()),
        "neck01" | "neck02" | "neck03" => return Some("neck_01".into()),
        "head" => return Some("Head".into()),
        _ => {}
    }
    let (base, side) = if let Some(base) = name.strip_suffix(".L") {
        (base, "l")
    } else {
        (name.strip_suffix(".R")?, "r")
    };
    match base {
        "clavicle" => return Some(format!("clavicle_{side}")),
        "shoulder01" | "upperarm01" | "upperarm02" => {
            return Some(format!("upperarm_{side}"));
        }
        "lowerarm01" | "lowerarm02" => return Some(format!("lowerarm_{side}")),
        "wrist" | "metacarpal1" | "metacarpal2" | "metacarpal3" | "metacarpal4" => {
            return Some(format!("hand_{side}"));
        }
        "upperleg01" | "upperleg02" => return Some(format!("thigh_{side}")),
        "lowerleg01" | "lowerleg02" => return Some(format!("calf_{side}")),
        "foot" => return Some(format!("foot_{side}")),
        _ => {}
    }
    if let Some((finger, segment)) = base.rsplit_once('-')
        && let Ok(segment) = segment.parse::<u32>()
        && (1..=3).contains(&segment)
        && let Some(chain) = match finger {
            "finger1" => Some("thumb"),
            "finger2" => Some("index"),
            "finger3" => Some("middle"),
            "finger4" => Some("ring"),
            "finger5" => Some("pinky"),
            _ => None,
        }
    {
        return Some(format!("{chain}_{segment:02}_{side}"));
    }
    if base.starts_with("toe") {
        return Some(format!("ball_{side}"));
    }
    None
}

/// The source bone whose posed orientation a canonical joint takes.
///
/// It is the source bone that starts at the fitted position of the joint. The
/// rotations of the other source bones in a collapsed group go to the next
/// joint in the chain. `root` and the leaf joints have no source bone.
pub fn canonical_pose_source(name: &str) -> Option<String> {
    match name {
        "pelvis" => return Some("root".into()),
        "spine_01" => return Some("spine05".into()),
        "spine_02" => return Some("spine03".into()),
        "spine_03" => return Some("spine02".into()),
        _ => {}
    }
    let landmark = canonical_landmark_names(name)?.into_iter().next()?;
    landmark.strip_suffix("____head").map(str::to_string)
}

fn rig_error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanRig, "/rig", message)
}

fn canonical_landmark_names(name: &str) -> Option<Vec<String>> {
    match name {
        "root" => return None,
        "pelvis" => {
            return Some(vec!["pelvis.L____head".into(), "pelvis.R____head".into()]);
        }
        "spine_01" | "spine_02" | "spine_03" => return None,
        "neck_01" => return Some(vec!["neck01____head".into()]),
        "Head" => return Some(vec!["head____head".into()]),
        _ => {}
    }
    let (base, side) = if let Some(base) = name.strip_suffix("_l") {
        (base, "L")
    } else {
        (name.strip_suffix("_r")?, "R")
    };
    let landmark = match base {
        "clavicle" => format!("clavicle.{side}____head"),
        "upperarm" => format!("upperarm01.{side}____head"),
        "lowerarm" => format!("lowerarm01.{side}____head"),
        "hand" => format!("wrist.{side}____head"),
        "thigh" => format!("upperleg01.{side}____head"),
        "calf" => format!("lowerleg01.{side}____head"),
        "foot" => format!("foot.{side}____head"),
        "ball" => format!("toe1-1.{side}____head"),
        "ball_leaf" => format!("toe1-2.{side}____tail"),
        _ => {
            let (chain, segment) = if let Some(rest) = base.strip_prefix("index_") {
                ("finger2", rest)
            } else if let Some(rest) = base.strip_prefix("middle_") {
                ("finger3", rest)
            } else if let Some(rest) = base.strip_prefix("ring_") {
                ("finger4", rest)
            } else if let Some(rest) = base.strip_prefix("pinky_") {
                ("finger5", rest)
            } else {
                ("finger1", base.strip_prefix("thumb_")?)
            };
            match segment {
                "01" => format!("{chain}-1.{side}____head"),
                "02" => format!("{chain}-2.{side}____head"),
                "03" => format!("{chain}-3.{side}____head"),
                "04_leaf" => format!("{chain}-3.{side}____tail"),
                _ => return None,
            }
        }
    };
    Some(vec![landmark])
}

fn average_landmark(names: &[String], landmarks: &BTreeMap<String, Vec3>) -> HumanResult<Vec3> {
    if names.is_empty() {
        return Err(rig_error("landmark blend is empty"));
    }
    let mut sum = Vec3::ZERO;
    for name in names {
        let position = landmarks
            .get(name)
            .ok_or_else(|| rig_error(format!("required landmark {name} is absent")))?;
        sum += *position;
    }
    let result = sum / names.len() as f32;
    if !result.is_finite() {
        return Err(rig_error("landmark blend is not finite"));
    }
    Ok(result)
}

fn evaluate_landmarks(
    assets: &RigAssets,
    positions: &[Vec3],
) -> HumanResult<BTreeMap<String, Vec3>> {
    let mut landmarks = BTreeMap::new();
    for (name, vertices) in &assets.joints {
        if vertices.is_empty() {
            return Err(rig_error(format!("landmark {name} has no vertices")));
        }
        let mut sum = Vec3::ZERO;
        for vertex in vertices {
            let position = positions
                .get(*vertex as usize)
                .filter(|position| position.is_finite())
                .ok_or_else(|| rig_error(format!("landmark {name} points outside the body")))?;
            sum += *position;
        }
        landmarks.insert(name.clone(), sum / vertices.len() as f32);
    }
    Ok(landmarks)
}

fn first_canonical_child(index: usize, parents: &[Option<u32>]) -> Option<usize> {
    parents
        .iter()
        .position(|parent| *parent == Some(index as u32))
}

fn direction(from: Vec3, to: Vec3, what: &str) -> HumanResult<Vec3> {
    let value = to - from;
    if !value.is_finite() || value.length_squared() <= 1e-12 {
        return Err(rig_error(format!(
            "zero-length fitted bone direction: {what}"
        )));
    }
    Ok(value.normalize())
}

fn aligned_rotation(source: Quat, source_direction: Vec3, target_direction: Vec3) -> Quat {
    let align = Quat::from_rotation_arc(source_direction, target_direction);
    (align * source).normalize()
}

fn orient_supplementary(
    head: Vec3,
    tail: Vec3,
    plane: Option<&Vec<String>>,
    landmarks: &BTreeMap<String, Vec3>,
) -> HumanResult<Quat> {
    let y = direction(head, tail, "supplementary bone")?;
    // The source plane is counter-clockwise. Its normal seeds the local Z axis.
    let normal = plane
        .filter(|joints| joints.len() >= 3)
        .and_then(|joints| {
            let first = landmarks.get(&joints[0]).copied()?;
            let second = landmarks.get(&joints[1]).copied()?;
            let third = landmarks.get(&joints[2]).copied()?;
            let normal = (third - second).cross(second - first);
            (normal.is_finite() && normal.length_squared() > 1e-12).then(|| normal.normalize())
        })
        .unwrap_or_else(|| {
            if y.dot(Vec3::Y).abs() < 0.95 {
                Vec3::Y
            } else {
                Vec3::Z
            }
        });
    let z = normal.cross(y);
    let z = if z.length_squared() > 1e-12 {
        z.normalize()
    } else if y.dot(Vec3::X).abs() < 0.95 {
        y.cross(Vec3::X).normalize()
    } else {
        y.cross(Vec3::Z).normalize()
    };
    let x = y.cross(z).normalize();
    let rotation = Quat::from_mat3(&glam::Mat3::from_cols(x, y, z));
    if !rotation.is_finite() || (rotation.length_squared() - 1.0).abs() > 1e-5 {
        return Err(rig_error("supplementary bone orientation is invalid"));
    }
    Ok(rotation)
}

fn source_depth(bones: &[SourceBoneDefinition], index: usize) -> usize {
    let mut depth = 0;
    let mut current = bones[index].parent;
    while let Some(parent) = current {
        depth += 1;
        if depth > bones.len() {
            break;
        }
        current = bones[parent as usize].parent;
    }
    depth
}

fn normalize_weights(
    influences: Vec<Influence>,
    vertex: usize,
    bone_count: usize,
) -> HumanResult<Vec<Influence>> {
    if influences.iter().any(|i| i.bone as usize >= bone_count) {
        return Err(rig_error(format!(
            "vertex {vertex} has an invalid skin influence"
        )));
    }
    merge_weights(influences, vertex)
}

/// Merge contributions from vertices whose bone indices were checked at rig fit.
pub(crate) fn merge_weights(
    mut influences: Vec<Influence>,
    vertex: usize,
) -> HumanResult<Vec<Influence>> {
    if influences.is_empty() {
        return Ok(vec![Influence {
            bone: 0,
            weight: 1.0,
        }]);
    }
    influences.sort_by_key(|influence| influence.bone);
    let mut merged: Vec<Influence> = Vec::with_capacity(influences.len());
    for influence in influences {
        if !influence.weight.is_finite() || influence.weight < 0.0 {
            return Err(rig_error(format!(
                "vertex {vertex} has an invalid skin influence"
            )));
        }
        if let Some(last) = merged.last_mut()
            && last.bone == influence.bone
        {
            last.weight += influence.weight;
            continue;
        }
        merged.push(influence);
    }
    merged.retain(|influence| influence.weight > 0.0);
    let sum: f32 = merged.iter().map(|influence| influence.weight).sum();
    if !sum.is_finite() || sum <= 1e-12 {
        return Ok(vec![Influence {
            bone: 0,
            weight: 1.0,
        }]);
    }
    for influence in &mut merged {
        influence.weight /= sum;
    }
    let check: f32 = merged.iter().map(|influence| influence.weight).sum();
    if (check - 1.0).abs() > SKIN_WEIGHT_TOLERANCE {
        return Err(rig_error(format!(
            "vertex {vertex} weights do not normalize"
        )));
    }
    Ok(merged)
}

fn fit_signature(
    assets: &RigAssets,
    body_digest: ContentDigest,
    bones: &[BoneDefinition],
    inverse_binds: &[Mat4],
    weights: &[Vec<Influence>],
) -> ContentDigest {
    let mut bytes = Vec::new();
    bytes.extend(assets.profile.source_digest.0);
    bytes.extend(body_digest.0);
    for bone in bones {
        bytes.extend(bone.name.as_bytes());
        bytes.push(bone.parent.is_some() as u8);
        if let Some(parent) = bone.parent {
            bytes.extend(parent.to_le_bytes());
        }
        for value in bone.rest_local.translation.to_array() {
            bytes.extend(value.to_le_bytes());
        }
        for value in bone.rest_local.rotation.to_array() {
            bytes.extend(value.to_le_bytes());
        }
    }
    for matrix in inverse_binds {
        for value in matrix.to_cols_array() {
            bytes.extend(value.to_le_bytes());
        }
    }
    for influences in weights {
        for influence in influences {
            bytes.extend(influence.bone.to_le_bytes());
            bytes.extend(influence.weight.to_le_bytes());
        }
    }
    ContentDigest::of(&bytes)
}

/// Fit the canonical UAL1 hierarchy to this deformed rest body.
pub fn fit_ual1_rig(
    assets: &RigAssets,
    positions: &[Vec3],
    body_digest: ContentDigest,
) -> HumanResult<FittedRig> {
    if assets.base_digest != body_digest {
        return Err(rig_error("rig landmarks belong to a different body digest"));
    }
    if assets.source_weights.len() != positions.len() {
        return Err(rig_error("source weights do not match the logical body"));
    }
    if assets.profile.joint_names.len() != UAL1_JOINT_COUNT
        || assets.profile.joint_parents.len() != UAL1_JOINT_COUNT
        || assets.profile.source_rest_global.len() != UAL1_JOINT_COUNT
        || assets.profile.source_inverse_binds.len() != UAL1_JOINT_COUNT
    {
        return Err(rig_error("UAL1 profile does not contain 65 joints"));
    }
    for index in 0..UAL1_JOINT_COUNT {
        if assets.profile.joint_names[index] != UAL1_JOINT_NAMES[index]
            || assets.profile.joint_parents[index] != UAL1_JOINT_PARENTS[index]
        {
            return Err(rig_error("UAL1 profile is not the canonical hierarchy"));
        }
    }
    let landmarks = evaluate_landmarks(assets, positions)?;
    let source_positions: Vec<Vec3> = assets
        .profile
        .source_rest_global
        .iter()
        .map(|matrix| matrix.transform_point3(Vec3::ZERO))
        .collect();
    let source_rotations: Vec<Quat> = assets
        .profile
        .source_rest_global
        .iter()
        .map(|matrix| Quat::from_mat4(matrix).normalize())
        .collect();

    let mut target_positions = vec![Vec3::ZERO; UAL1_JOINT_COUNT];
    for index in 0..UAL1_JOINT_COUNT {
        let name = assets.profile.joint_names[index].as_str();
        if let Some(names) = canonical_landmark_names(name) {
            target_positions[index] = average_landmark(&names, &landmarks)?;
        }
    }
    target_positions[0] = Vec3::ZERO;
    let source_axis = source_positions[5] - source_positions[1];
    if source_axis.length_squared() <= 1e-12 {
        return Err(rig_error("source spine has no usable axis"));
    }
    for index in 2..=4 {
        let share = (source_positions[index] - source_positions[1]).dot(source_axis)
            / source_axis.length_squared();
        let share = share.clamp(0.0, 1.0);
        target_positions[index] = target_positions[1].lerp(target_positions[5], share);
    }
    if target_positions
        .iter()
        .any(|position| !position.is_finite())
    {
        return Err(rig_error("fitted joint positions must be finite"));
    }

    let mut target_globals = vec![Mat4::IDENTITY; UAL1_JOINT_COUNT];
    for index in 0..UAL1_JOINT_COUNT {
        let name = assets.profile.joint_names[index].as_str();
        let target_direction =
            if let Some(child) = first_canonical_child(index, &UAL1_JOINT_PARENTS) {
                direction(target_positions[index], target_positions[child], name)?
            } else {
                let parent = UAL1_JOINT_PARENTS[index]
                    .ok_or_else(|| rig_error("root has no canonical child"))?;
                direction(
                    target_positions[parent as usize],
                    target_positions[index],
                    name,
                )?
            };
        let source_direction =
            if let Some(child) = first_canonical_child(index, &UAL1_JOINT_PARENTS) {
                direction(source_positions[index], source_positions[child], name)?
            } else {
                let parent = UAL1_JOINT_PARENTS[index]
                    .ok_or_else(|| rig_error("root has no canonical child"))?;
                direction(
                    source_positions[parent as usize],
                    source_positions[index],
                    name,
                )?
            };
        let rotation =
            aligned_rotation(source_rotations[index], source_direction, target_direction);
        target_globals[index] = Mat4::from_rotation_translation(rotation, target_positions[index]);
    }

    let mut bones = Vec::with_capacity(assets.source_bones.len() + UAL1_JOINT_COUNT);
    for index in 0..UAL1_JOINT_COUNT {
        let name = assets.profile.joint_names[index].clone();
        let parent = assets.profile.joint_parents[index];
        let local = match parent {
            Some(parent) => target_globals[parent as usize].inverse() * target_globals[index],
            None => target_globals[index],
        };
        let (scale, rotation, translation) = local.to_scale_rotation_translation();
        if (scale - Vec3::ONE).abs().max_element() > 1e-5 {
            return Err(rig_error(format!(
                "fitted canonical bone {name} has a non-unit scale"
            )));
        }
        let landmark_vertices = canonical_landmark_names(&name)
            .and_then(|names| names.first().cloned())
            .and_then(|name| assets.joints.get(&name).cloned())
            .unwrap_or_default();
        bones.push(BoneDefinition {
            name,
            parent,
            rest_local: LocalTransform {
                translation,
                rotation,
                scale: Vec3::ONE,
            },
            landmark_vertices,
        });
    }

    let mut source_to_target = vec![u32::MAX; assets.source_bones.len()];
    let mut supplementary = Vec::new();
    for (index, source) in assets.source_bones.iter().enumerate() {
        if let Some(target) = source_bone_target(&source.name) {
            let target = assets
                .profile
                .joint_names
                .iter()
                .position(|name| name == &target)
                .ok_or_else(|| {
                    rig_error(format!(
                        "source bone {} maps to an absent UAL joint",
                        source.name
                    ))
                })?;
            source_to_target[index] = target as u32;
        } else {
            supplementary.push(index);
        }
    }
    supplementary.sort_by_key(|index| (source_depth(&assets.source_bones, *index), *index));
    for index in supplementary {
        let source = &assets.source_bones[index];
        if source_to_target[index] != u32::MAX {
            continue;
        }
        let parent = match source.parent {
            Some(parent) => {
                let target = *source_to_target.get(parent as usize).ok_or_else(|| {
                    rig_error(format!(
                        "source bone {} has an invalid parent index",
                        source.name
                    ))
                })?;
                if target == u32::MAX {
                    return Err(rig_error(format!(
                        "source bone {} parent was not fitted first",
                        source.name
                    )));
                }
                target
            }
            None => 1,
        };
        if parent as usize >= bones.len() {
            return Err(rig_error(format!(
                "source bone {} has an unresolved target parent",
                source.name
            )));
        }
        let head = landmarks
            .get(&source.head)
            .copied()
            .ok_or_else(|| rig_error(format!("source bone {} head is absent", source.name)))?;
        let tail = landmarks
            .get(&source.tail)
            .copied()
            .ok_or_else(|| rig_error(format!("source bone {} tail is absent", source.name)))?;
        let rotation =
            orient_supplementary(head, tail, assets.planes.get(&source.plane), &landmarks)?;
        let global = Mat4::from_rotation_translation(rotation, head);
        let parent_global = parent_global_for(&bones, parent)?;
        let local = parent_global.inverse() * global;
        let (scale, rotation, translation) = local.to_scale_rotation_translation();
        if (scale - Vec3::ONE).abs().max_element() > 1e-5 {
            return Err(rig_error(format!(
                "supplementary bone {} has a non-unit scale",
                source.name
            )));
        }
        let target = bones.len() as u32;
        source_to_target[index] = target;
        bones.push(BoneDefinition {
            name: source.name.clone(),
            parent: Some(parent),
            rest_local: LocalTransform {
                translation,
                rotation,
                scale: Vec3::ONE,
            },
            landmark_vertices: assets.joints.get(&source.head).cloned().unwrap_or_default(),
        });
    }
    if source_to_target.contains(&u32::MAX) {
        return Err(rig_error("a source bone did not resolve to a target bone"));
    }

    let mut rest_globals = Vec::with_capacity(bones.len());
    for bone in &bones {
        let global = match bone.parent {
            Some(parent) => {
                let parent = *rest_globals
                    .get(parent as usize)
                    .ok_or_else(|| rig_error("fitted parent is absent"))?;
                parent * bone.rest_local.matrix()
            }
            None => bone.rest_local.matrix(),
        };
        if !global.is_finite() {
            return Err(rig_error("fitted global rest transform is not finite"));
        }
        rest_globals.push(global);
    }
    let inverse_binds = rest_globals
        .iter()
        .map(|matrix| {
            if matrix.determinant().abs() < 1e-10 {
                return Err(rig_error("fitted bind transform cannot be inverted"));
            }
            Ok(matrix.inverse())
        })
        .collect::<HumanResult<Vec<_>>>()?;

    let mut weights = Vec::with_capacity(positions.len());
    for (vertex, source) in assets.source_weights.iter().enumerate() {
        let mut mapped = Vec::with_capacity(source.len());
        for influence in source {
            let target = source_to_target
                .get(influence.bone as usize)
                .copied()
                .ok_or_else(|| rig_error("source influence points outside the skeleton"))?;
            mapped.push(Influence {
                bone: target,
                weight: influence.weight,
            });
        }
        weights.push(normalize_weights(mapped, vertex, bones.len())?);
    }
    let signature = fit_signature(assets, body_digest, &bones, &inverse_binds, &weights);
    let rig = FittedRig {
        id: assets.id.clone(),
        signature,
        bones,
        rest_globals,
        inverse_binds,
        weights,
        canonical_joints: UAL1_JOINT_COUNT,
        source_to_target,
    };
    rig.validate(positions.len())?;
    Ok(rig)
}

fn parent_global_for(bones: &[BoneDefinition], index: u32) -> HumanResult<Mat4> {
    let mut chain = Vec::new();
    let mut current = Some(index);
    while let Some(index) = current {
        chain.push(index as usize);
        current = bones
            .get(index as usize)
            .ok_or_else(|| rig_error("supplementary parent is absent"))?
            .parent;
    }
    let mut matrix = Mat4::IDENTITY;
    for index in chain.into_iter().rev() {
        matrix *= bones[index].rest_local.matrix();
    }
    Ok(matrix)
}

/// Transfer fitted body weights through each attachment's affine references.
/// Significant negative transfers are removed and reported. Small negative roundoff is clamped.
pub fn transfer_weights(
    body: &[Vec<Influence>],
    bindings: &[crate::attachment::AffineBinding],
    bone_count: usize,
    asset: &AssetId,
) -> HumanResult<(Vec<Vec<Influence>>, Vec<HumanError>)> {
    if bindings.len() > body.len() {
        return Err(rig_error("attachment has more bindings than body vertices"));
    }
    let mut result = Vec::with_capacity(bindings.len());
    let mut diagnostics = Vec::new();
    for (vertex, binding) in bindings.iter().enumerate() {
        let affine = binding.effective_weights()?;
        let mut mapped: BTreeMap<u32, f32> = BTreeMap::new();
        let mut negative = 0.0f32;
        for (reference, weight) in binding.vertices.iter().zip(affine) {
            if weight == 0.0 {
                continue;
            }
            let influences = body.get(*reference as usize).ok_or_else(|| {
                rig_error(format!(
                    "attachment {asset} reference {reference} is outside the body"
                ))
            })?;
            for influence in influences {
                *mapped.entry(influence.bone).or_insert(0.0) += influence.weight * weight;
            }
        }
        for value in mapped.values_mut() {
            if *value < 0.0 {
                if *value >= -TRANSFER_NEGATIVE_TOLERANCE {
                    *value = 0.0;
                } else {
                    negative += -*value;
                    *value = 0.0;
                }
            }
        }
        mapped.retain(|_, weight| *weight > 0.0);
        let mut influences: Vec<Influence> = mapped
            .into_iter()
            .map(|(bone, weight)| Influence { bone, weight })
            .collect();
        influences = normalize_weights(influences, vertex, bone_count)?;
        if negative > TRANSFER_NEGATIVE_TOLERANCE {
            diagnostics.push(
                HumanError::new(
                    ErrorCode::HumanRig,
                    "/rig/skinning",
                    format!(
                        "attachment {asset} vertex {vertex} had negative transferred weight {:.6}; the reviewed policy removed it",
                        -negative
                    ),
                )
                .with_asset(asset),
            );
        }
        result.push(influences);
    }
    Ok((result, diagnostics))
}

pub fn joint_matrices(pose_globals: &[Mat4], inverse_binds: &[Mat4]) -> HumanResult<Vec<Mat4>> {
    if pose_globals.len() != inverse_binds.len() || pose_globals.is_empty() {
        return Err(rig_error("pose and inverse-bind lengths differ"));
    }
    pose_globals
        .iter()
        .zip(inverse_binds)
        .map(|(pose, inverse)| {
            let matrix = *pose * *inverse;
            if !matrix.is_finite() {
                return Err(rig_error("joint skinning matrix is not finite"));
            }
            Ok(matrix)
        })
        .collect()
}

pub fn skin_position(
    rest: Vec3,
    influences: &[Influence],
    joint_matrices: &[Mat4],
) -> HumanResult<Vec3> {
    if !rest.is_finite() {
        return Err(rig_error("rest vertex is not finite"));
    }
    let mut result = Vec3::ZERO;
    let mut sum = 0.0;
    for influence in influences {
        let matrix = joint_matrices
            .get(influence.bone as usize)
            .ok_or_else(|| rig_error("skin influence is outside the joint matrices"))?;
        if !influence.weight.is_finite() || influence.weight < 0.0 {
            return Err(rig_error("skin influence weight is invalid"));
        }
        result += matrix.transform_point3(rest) * influence.weight;
        sum += influence.weight;
    }
    if !result.is_finite() || (sum - 1.0).abs() > SKIN_WEIGHT_TOLERANCE {
        return Err(rig_error("skin weights are invalid or do not sum to 1"));
    }
    Ok(result)
}

fn skin_normal(
    rest: Vec3,
    influences: &[Influence],
    normal_matrices: &[Mat4],
) -> HumanResult<Vec3> {
    let mut result = Vec3::ZERO;
    for influence in influences {
        let matrix = normal_matrices
            .get(influence.bone as usize)
            .ok_or_else(|| rig_error("skin influence is outside the joint matrices"))?;
        result += matrix.transform_vector3(rest) * influence.weight;
    }
    let normal = result.normalize_or_zero();
    if normal == Vec3::ZERO || !normal.is_finite() {
        return Err(rig_error("skinned normal is degenerate"));
    }
    Ok(normal)
}

/// CPU full skinning writes posed positions and normals into a copied render geometry.
pub fn skin_render_geometry(
    geometry: &RenderGeometry,
    weights: &[Vec<Influence>],
    rig: &FittedRig,
    pose_globals: &[Mat4],
) -> HumanResult<RenderGeometry> {
    let matrices = rig.joint_matrices(pose_globals)?;
    skin_render_geometry_with_matrices(geometry, weights, &matrices)
}

/// CPU full skinning with caller-prepared `pose_global * inverse_bind` matrices.
pub fn skin_render_geometry_with_matrices(
    geometry: &RenderGeometry,
    weights: &[Vec<Influence>],
    matrices: &[Mat4],
) -> HumanResult<RenderGeometry> {
    let normals: Vec<_> = matrices.iter().map(|m| m.inverse().transpose()).collect();
    let (positions, normals) = skin_vertices(geometry, weights, matrices, &normals)?;
    Ok(RenderGeometry {
        positions,
        normals,
        uvs: geometry.uvs.clone(),
        indices: geometry.indices.clone(),
        render_to_logical: geometry.render_to_logical.clone(),
    })
}

/// Skin only the mutable streams. Surfaces in the same space can use the same
/// matrices and their inverse transposes without copying UVs, topology or seam maps.
pub fn skin_vertices(
    geometry: &RenderGeometry,
    weights: &[Vec<Influence>],
    matrices: &[Mat4],
    normal_matrices: &[Mat4],
) -> HumanResult<(Vec<Vec3>, Vec<Vec3>)> {
    if weights.len() != geometry.positions.len()
        || weights.len() != geometry.normals.len()
        || matrices.len() != normal_matrices.len()
    {
        return Err(rig_error(
            "render geometry and skin weights differ in length",
        ));
    }
    let mut positions = Vec::with_capacity(weights.len());
    let mut normals = Vec::with_capacity(weights.len());
    for (index, influence) in weights.iter().enumerate() {
        positions.push(skin_position(
            geometry.positions[index],
            influence,
            matrices,
        )?);
        normals.push(skin_normal(
            geometry.normals[index],
            influence,
            normal_matrices,
        )?);
    }
    Ok((positions, normals))
}

/// Check rest-pose identity against the actual rest positions.
pub fn bind_pose_max_error_for(rig: &FittedRig, rest_positions: &[Vec3]) -> HumanResult<f32> {
    if rest_positions.len() != rig.weights.len() {
        return Err(rig_error(
            "rest positions and fitted weights differ in length",
        ));
    }
    let matrices = rig.joint_matrices(&rig.rest_globals)?;
    let mut maximum = 0.0f32;
    for (rest, influences) in rest_positions.iter().zip(&rig.weights) {
        let skinned = skin_position(*rest, influences, &matrices)?;
        maximum = maximum.max((skinned - *rest).length());
    }
    Ok(maximum)
}

#[derive(Clone, Debug)]
pub struct Gpu4Skin {
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub discarded: Vec<f32>,
}

impl Gpu4Skin {
    pub fn max_discarded(&self) -> f32 {
        self.discarded.iter().copied().fold(0.0, f32::max)
    }
    pub fn total_discarded(&self) -> f32 {
        self.discarded.iter().sum()
    }
}

/// Keep the four largest positive influences with a stable bone-index tie break.
pub fn gpu4_weights(weights: &[Vec<Influence>]) -> HumanResult<Gpu4Skin> {
    let mut skin = Gpu4Skin {
        joints: Vec::with_capacity(weights.len()),
        weights: Vec::with_capacity(weights.len()),
        discarded: Vec::with_capacity(weights.len()),
    };
    for (vertex, influences) in weights.iter().enumerate() {
        let total: f32 = influences.iter().map(|influence| influence.weight).sum();
        if !total.is_finite() || total <= 0.0 {
            return Err(rig_error(format!(
                "vertex {vertex} has no positive skin weight"
            )));
        }
        let mut sorted: Vec<Influence> = influences
            .iter()
            .copied()
            .filter(|influence| influence.weight > 0.0)
            .collect();
        sorted.sort_by(|a, b| {
            b.weight
                .partial_cmp(&a.weight)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.bone.cmp(&b.bone))
        });
        let mut joints = [0u16; 4];
        let mut selected = [0f32; 4];
        let mut sum = 0.0f32;
        for (index, influence) in sorted.iter().take(4).enumerate() {
            if influence.bone > u16::MAX as u32 {
                return Err(rig_error("gpu4 bone index does not fit u16"));
            }
            joints[index] = influence.bone as u16;
            selected[index] = influence.weight;
            sum += influence.weight;
        }
        if sum <= 0.0 {
            return Err(rig_error("gpu4 selected weight sum is zero"));
        }
        for weight in &mut selected {
            *weight /= sum;
        }
        skin.joints.push(joints);
        skin.weights.push(selected);
        skin.discarded.push((total - sum).max(0.0));
    }
    Ok(skin)
}

/// Bevy's GPU skin storage accepts at most 256 joints, including supplementary bones.
pub fn validate_gpu_capacity(joint_count: usize) -> HumanResult<()> {
    if joint_count == 0 || joint_count > MAX_GPU_JOINTS {
        return Err(HumanError::new(
            ErrorCode::HumanUnsupportedFeature,
            "/rig/skinning",
            format!("gpu4 requires 1 to {MAX_GPU_JOINTS} joints; the fitted rig has {joint_count}"),
        ));
    }
    Ok(())
}

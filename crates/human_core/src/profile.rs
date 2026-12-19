//! Reviewed model and rig data. Resolve names in the fitted order. A solver or
//! animation adapter must explicitly support the selected profile.
pub mod hm08;
pub mod ual1;

use crate::{
    AssetId,
    rig::{JointRole, JointRoleMap},
};

/// Small parent-ordered rig for hosts without facial or shoulder bones.
/// Both hands precede the head. The right side precedes the left.
pub const COMPACT: RigProfile = RigProfile {
    names: &[
        "base", "hips", "foot.R", "foot.L", "torso", "grip.R", "grip.L", "skull",
    ],
    parents: &[
        None,
        Some(0),
        Some(1),
        Some(1),
        Some(1),
        Some(4),
        Some(4),
        Some(4),
    ],
    roles: &JointRoleMap {
        id: "compact",
        roles: &[
            (JointRole::Head, "skull"),
            (JointRole::Chest, "torso"),
            (JointRole::Pelvis, "hips"),
            (JointRole::RightHand, "grip.R"),
            (JointRole::LeftHand, "grip.L"),
            (JointRole::RightFoot, "foot.R"),
            (JointRole::LeftFoot, "foot.L"),
        ],
        eyes: None,
    },
    ual_clips: false,
    supplementary: false,
    projection: Some(&COMPACT_SOURCE),
};

pub const UAL1: RigProfile = RigProfile {
    names: &ual1::UAL1_JOINT_NAMES,
    parents: &ual1::UAL1_JOINT_PARENTS,
    roles: &ual1::UAL1_ROLES,
    ual_clips: true,
    supplementary: true,
    projection: None,
};

#[derive(Debug)]
pub struct RigProfile {
    pub names: &'static [&'static str],
    pub parents: &'static [Option<u32>],
    pub roles: &'static JointRoleMap,
    pub ual_clips: bool,
    pub supplementary: bool,
    /// Optional subset of source joints, in the order of this target.
    pub(crate) projection: Option<&'static [&'static str]>,
}

impl RigProfile {
    /// The native source format uses the UAL rest skeleton. A compact target
    /// keeps only the mapped joints after fitting that skeleton.
    pub fn for_asset(id: &AssetId) -> &'static Self {
        if id.as_str().ends_with("/rigs/compact") {
            &COMPACT
        } else {
            &UAL1
        }
    }

    /// Recognize a host skeleton by its names, independent of the entity order.
    pub fn for_names<S: AsRef<str>>(names: &[S]) -> Option<&'static Self> {
        [&COMPACT, &UAL1].into_iter().find(|p| {
            (p.supplementary || names.len() == p.names.len())
                && p.names
                    .iter()
                    .all(|wanted| names.iter().any(|name| name.as_ref() == *wanted))
        })
    }
}

/// Corresponding UAL joints in the compact order. Omitted influences go to
/// the first retained ancestor. No supplementary face joints survive.
const COMPACT_SOURCE: [&str; 8] = [
    "root", "pelvis", "foot_r", "foot_l", "spine_03", "hand_r", "hand_l", "Head",
];

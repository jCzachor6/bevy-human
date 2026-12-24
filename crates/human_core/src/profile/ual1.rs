//! UAL1 hierarchy and its mapping from MakeHuman landmarks.
use crate::rig::{JointRole, JointRoleMap};
pub const RIG: &str = "ual.core/rigs/ual1";
pub(crate) const PELVIS_INDEX: usize = 1;
pub(crate) const NECK_INDEX: usize = 5;
/// Upper and lower lid joints in the right and left hm08 helper order.
pub(crate) const LID_JOINTS: [[&str; 2]; 2] = [
    ["orbicularis03.R", "orbicularis04.R"],
    ["orbicularis03.L", "orbicularis04.L"],
];
/// Left, right order. These units also move the skin around the eye.
pub const EYE_UNITS: [[&str; 4]; 2] = [
    [
        "LeftEyeturn",
        "LeftEyeVertical",
        "LeftUpperLidClosed",
        "LeftLowerLidUp",
    ],
    [
        "RightEyeturn",
        "RightEyeVertical",
        "RightUpperLidClosed",
        "RightLowerLidUp",
    ],
];

/// Pair the public gaze controls with the right and left hm08 lid joints.
pub(crate) const LID_UNITS: [[&str; 4]; 2] = [EYE_UNITS[1], EYE_UNITS[0]];

/// The gaze controls rotate both the eyeball and the lids. Once the lids
/// meet they no longer follow the rotating globe. Limit the combined travel
/// of the two lid controls so an authored squint can still raise the cheek.
pub(crate) fn lid_channel_share(
    unit: &str,
    bone: &str,
    values: &std::collections::BTreeMap<String, f32>,
    share: f32,
) -> f32 {
    for ([top, bottom], [yaw, pitch, close, raise]) in LID_JOINTS.into_iter().zip(LID_UNITS) {
        if bone != top && bone != bottom {
            continue;
        }
        let amount = |name| values.get(name).copied().unwrap_or(0.).clamp(0., 1.);
        let upper = amount(close);
        let lower = amount(raise);
        if unit == yaw || unit == pitch {
            let t = ((upper + 0.5 * lower - 0.14) / 0.82).clamp(0., 1.);
            return share * (1. - t * t * (3. - 2. * t));
        }
        if unit == close && upper > 0. {
            return share.min(1.055 - 0.5 * lower);
        }
    }
    share
}

/// The bone of the lower jaw. The lower teeth and the lower lip go with it.
pub const JAW: &str = "jaw";

/// The bones of the source skeleton that turn the lips, the cheeks and the brows. The
/// [joints of the expressions](super::hm08::mimic) take their place, so their skin goes to the bone
/// that carries them: the head or the jaw.
pub(crate) fn is_replaced(source: &str) -> bool {
    [
        "levator",
        "oculi",
        "oris",
        "risorius",
        "special",
        "temporalis",
    ]
    .iter()
    .any(|name| source.starts_with(name))
}

pub const CHEST: &str = "spine_03";
pub const BREASTS: [&str; 2] = ["breast.L", "breast.R"];
pub const TORSO: [&str; 3] = ["pelvis", "spine_01", "spine_02"];

/// The canonical UAL1 skin order. Do not sort or rename these joints.
pub const UAL1_JOINT_COUNT: usize = 65;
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

pub(crate) fn canonical_landmark_names(name: &str) -> Option<Vec<String>> {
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

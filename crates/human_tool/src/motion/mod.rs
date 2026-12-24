//! Clips that this project writes itself: poses in the words of an animator, with weight,
//! breath and planted feet, solved on the skeleton of the library.
pub mod body;
pub mod clips;
pub mod couple;
pub mod dance;

use body::Skeleton;
use clips::{MOTIONS, Motion};
use human_assets::source::motion::MotionHeader;
use human_core::{
    AssetId,
    animation::{ClipVariant, SourceClip, SourceTrack, SourceTrackProperty},
    rig::{LocalTransform, UAL1_JOINT_COUNT, Ual1Profile},
};

/// The package of the clips.
pub const PACKAGE: &str = "human.motion";
/// The identity and the origin of the package.
pub fn header(revision: &str) -> MotionHeader {
    let file = |path: &str, text: &str| (path.to_owned(), text.as_bytes().to_vec());
    MotionHeader {
        id: PACKAGE.parse().expect("a package ID"),
        revision: revision.into(),
        license: "CC0-1.0".into(),
        notice: include_str!("license.txt").into(),
        sources: vec![
            file("motion/body.rs", include_str!("body.rs")),
            file("motion/clips.rs", include_str!("clips.rs")),
            file("motion/couple.rs", include_str!("couple.rs")),
            file("motion/dance.rs", include_str!("dance.rs")),
        ],
    }
}

/// All clips of the package.
pub fn clips(profile: &Ual1Profile) -> Vec<SourceClip> {
    MOTIONS
        .iter()
        .map(|motion| sample(motion, profile))
        .collect()
}

/// Sample a motion. A channel that does not change has one key.
pub fn sample(motion: &Motion, profile: &Ual1Profile) -> SourceClip {
    let id = format!("{PACKAGE}/animations/in_place/{}", motion.name);
    let skeleton = Skeleton::new(profile);
    let count = (motion.seconds * motion.keys).round() as usize;
    let mut poses: Vec<Vec<LocalTransform>> = (0..count)
        .map(|key| skeleton.solve(&(motion.pose)(key as f32 / count as f32)))
        .collect();
    poses.push(poses[0].clone());
    let times: Vec<f32> = (0..=count)
        .map(|key| motion.seconds * key as f32 / count as f32)
        .collect();
    let mut tracks = Vec::new();
    for joint in 0..UAL1_JOINT_COUNT {
        for property in [
            SourceTrackProperty::Translation,
            SourceTrackProperty::Rotation,
            SourceTrackProperty::Scale,
        ] {
            let mut before = None;
            let mut values: Vec<f32> = Vec::new();
            for pose in &poses {
                let local = &pose[joint];
                match property {
                    SourceTrackProperty::Translation => values.extend(local.translation.to_array()),
                    SourceTrackProperty::Scale => values.extend(local.scale.to_array()),
                    SourceTrackProperty::Rotation => {
                        // Neighbouring keys on the same side take the short way round.
                        let rotation = match before {
                            Some(before) if local.rotation.dot(before) < 0.0 => -local.rotation,
                            _ => local.rotation,
                        };
                        before = Some(rotation);
                        values.extend(rotation.to_array());
                    }
                }
            }
            let width = property.width();
            let still = values
                .chunks_exact(width)
                .all(|key| key.iter().zip(&values).all(|(a, b)| (a - b).abs() < 1e-6));
            // The last key gives the clip its length, so one channel keeps all of them.
            let whole = joint == 1 && property == SourceTrackProperty::Translation;
            if still && !whole {
                values.truncate(width);
            }
            tracks.push(SourceTrack {
                joint,
                property,
                times: times[..values.len() / width].to_vec(),
                values,
            });
        }
    }
    SourceClip {
        id: AssetId::new(id).expect("a clip ID"),
        source_name: motion.name.into(),
        variant: ClipVariant::InPlace,
        source_digest: profile.source_digest,
        duration: motion.seconds,
        tracks,
        holds: (motion.holds)(),
    }
}

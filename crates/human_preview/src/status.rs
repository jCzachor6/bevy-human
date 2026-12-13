//! HUD status text describing the current build, skinning, and animation.
use crate::{
    adapter::Session, app::PreviewConfig, inspection::InspectionSettings,
    queries::PreviewHumanQuery,
};
use bevy::prelude::*;
use bevy_human::{
    HumanBuildState, HumanFailed,
    human_core::recipe::{RootMotion, Skinning},
};

#[derive(Component)]
pub(crate) struct StatusText;

#[cfg(feature = "tinynedo")]
type PhysicsQuery<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static bevy_human::HumanClothStatus>,
        Has<bevy_human::HumanCloth>,
        Has<bevy_human::HumanSoftBody>,
        Option<&'static bevy_human::HumanHairStatus>,
    ),
    With<bevy_human::HumanRequest>,
>;

pub(crate) fn status(
    cfg: Res<PreviewConfig>,
    session: Res<Session>,
    inspection: Res<InspectionSettings>,
    human: PreviewHumanQuery,
    #[cfg(feature = "tinynedo")] physics: PhysicsQuery,
    mut failures: MessageReader<HumanFailed>,
    mut text: Query<&mut Text, With<StatusText>>,
) {
    let mut failure = None;
    for message in failures.read() {
        failure = Some(message.error.to_string());
    }
    let (state, detail) = if let Some(error) = &inspection.error {
        (format!("error  {error}"), String::new())
    } else if let Some(error) = session.machine.parse_error() {
        (format!("error  {error}"), String::new())
    } else if let Some(error) = failure {
        (format!("error  {error}"), String::new())
    } else {
        match human.iter().next() {
            Some((HumanBuildState::Ready, Some(active), skinning, animation)) => {
                let skin = skinning.map_or_else(String::new, |skinning| {
                    let mode = match skinning.mode {
                        Some(Skinning::CpuFull) => "cpu_full",
                        Some(Skinning::Gpu4) => "gpu4",
                        None => "unrigged",
                    };
                    format!(
                        "  {mode} {} joints  bind {:.1e}",
                        skinning.joints, skinning.bind_pose_max_error
                    )
                });
                let clip = animation.map_or_else(String::new, |animation| {
                    let policy = match animation.playback.root_motion {
                        RootMotion::InPlace => "in_place",
                        RootMotion::Preserve => "preserve",
                        RootMotion::Extract => "extract",
                    };
                    format!(
                        "  {} {:.2}/{:.2}s x{:.2} {}{}",
                        animation.clip.source_name,
                        animation.playback.time,
                        animation.clip.duration,
                        animation.playback.speed,
                        policy,
                        if animation.playback.paused {
                            " paused"
                        } else {
                            ""
                        }
                    )
                });
                (
                    format!(
                        "ready  {} logical vertices  feet Y {:.3} m{skin}{clip}",
                        active.logical_vertices, active.visible_min_y
                    ),
                    format!(
                        "{} triangles  digest {}",
                        active.triangles, active.position_digest
                    ),
                )
            }
            Some((HumanBuildState::Ready, None, _, _)) => ("ready".into(), String::new()),
            Some((HumanBuildState::Failed(error), _, _, _)) => {
                (format!("error  {error}"), String::new())
            }
            Some((HumanBuildState::Building, _, _, _)) => ("building".into(), String::new()),
            Some((HumanBuildState::Loading | HumanBuildState::Pending, _, _, _)) => {
                ("loading".into(), String::new())
            }
            None => ("waiting".into(), String::new()),
        }
    };
    let label = format!(
        "{}\n{state}\n{detail}\n{:?}  {}\nF5 reload  1-4 views  5 face  F frame  W edges  N normals\nB bounds  M masks  R refs  H helpers  K skeleton  Tab part\nSpace play/pause  Left/Right seek  Home reset  O root motion\n[ ] speed  I isolate  A attachments  Esc exit",
        cfg.path.display(),
        inspection.mode,
        inspection.selected.as_deref().unwrap_or("all surfaces")
    );
    #[cfg(feature = "tinynedo")]
    let (cloth, shirt, jelly, hair) = physics.iter().next().unwrap_or_default();
    #[cfg(feature = "tinynedo")]
    let label = match cloth {
        Some(bevy_human::HumanClothStatus::Waiting) => {
            format!("{label}\ntinyNeDO v3: waiting for the renderer")
        }
        Some(bevy_human::HumanClothStatus::Simulating { steps, resets }) => {
            let mode = match (shirt, jelly) {
                (true, true) => "Jelly + shirt",
                (false, true) => "Jelly",
                _ => "shirt simulation",
            };
            format!("{label}\ntinyNeDO v3: {mode} active  {steps} steps  {resets} resets")
        }
        Some(bevy_human::HumanClothStatus::Skinned(reason)) => {
            format!("{label}\ntinyNeDO v3: skinning ({reason})")
        }
        None => label,
    };
    #[cfg(feature = "tinynedo")]
    let label = match hair {
        Some(bevy_human::HumanHairStatus::Waiting) => {
            format!("{label}\nhair: waiting for the renderer")
        }
        Some(bevy_human::HumanHairStatus::Simulating { steps, resets }) => {
            format!("{label}\ntinyNeDO v3: hair active  {steps} steps  {resets} resets")
        }
        Some(bevy_human::HumanHairStatus::Skinned(reason)) => {
            format!("{label}\nhair: skinning ({reason})")
        }
        None => label,
    };
    for mut text in &mut text {
        text.0 = label.clone();
    }
}

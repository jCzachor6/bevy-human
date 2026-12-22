//! HUD status text describing the current build, skinning, and animation.
use crate::{
    adapter::Session, app::PreviewConfig, inspection::InspectionSettings,
    queries::PreviewHumanQuery,
};
use bevy::prelude::*;
use bevy_human::{
    HumanBuildState, HumanCharacter, HumanFailed, HumanLod, HumanLodLevel, HumanLodState,
    HumanRequest,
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
    ),
    With<bevy_human::HumanRequest>,
>;

pub(crate) fn lod_controls(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    roots: Query<(Entity, Option<&HumanLod>), With<HumanRequest>>,
) {
    use HumanLodLevel::*;
    for (root, mode) in &roots {
        if mode.is_none() {
            commands
                .entity(root)
                .insert((HumanCharacter::npc(), HumanLod::Automatic));
        }
        let next = if keys.just_pressed(KeyCode::Digit0) {
            HumanLod::Automatic
        } else if keys.just_pressed(KeyCode::KeyL) {
            match mode.copied().unwrap_or_default() {
                HumanLod::Automatic => HumanLod::Fixed(L0),
                HumanLod::Fixed(L0) => HumanLod::Fixed(L1),
                HumanLod::Fixed(L1) => HumanLod::Fixed(L2),
                HumanLod::Fixed(L2) => HumanLod::Fixed(L3),
                HumanLod::Fixed(L3) => HumanLod::Automatic,
            }
        } else {
            continue;
        };
        commands.entity(root).insert(next);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn status(
    cfg: Res<PreviewConfig>,
    session: Res<Session>,
    inspection: Res<InspectionSettings>,
    hair_view: Option<Res<bevy_human::bevy_human_hair::HairView>>,
    samples: Query<&bevy::render::view::Msaa, With<Camera3d>>,
    human: PreviewHumanQuery,
    lod: Query<(&HumanLod, Option<&HumanLodState>)>,
    #[cfg(feature = "tinynedo")] physics: PhysicsQuery,
    #[cfg(feature = "hair-motion")] hair: Query<&bevy_human::HumanHairMotionStatus>,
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
        "{}\n{state}\n{detail}\n{:?}  {}\nhair {}  samples {}\nF5 reload  1-4 views  5 face  F frame  W edges  N normals\nB bounds  M masks  R refs  H helpers  K skeleton  Tab part\nG hair guides  V hair view  X samples\nSpace play/pause  Left/Right seek  Home reset  O root motion\n[ ] speed  I isolate  A attachments  Esc exit",
        cfg.path.display(),
        inspection.mode,
        inspection.selected.as_deref().unwrap_or("all surfaces"),
        hair_view.as_deref().copied().unwrap_or_default().name(),
        samples.iter().next().map_or(1, |m| m.samples()),
    );
    let label = match lod.iter().next() {
        Some((mode, Some(state))) => {
            let mode = if *mode == HumanLod::Automatic {
                "auto"
            } else {
                "locked"
            };
            let height = state
                .projected_height
                .map(|p| format!(" {p:.0} px"))
                .unwrap_or_default();
            let issue = state
                .problem
                .as_ref()
                .map(|e| format!("  {e}"))
                .unwrap_or_default();
            format!(
                "{label}\nLOD {mode}{height}  requested {:?}  active {:?}  L cycle  0 auto{issue}",
                state.requested, state.active
            )
        }
        _ => label,
    };
    #[cfg(feature = "tinynedo")]
    let (cloth, shirt, jelly) = physics.iter().next().unwrap_or_default();
    #[cfg(feature = "tinynedo")]
    let suspended = lod
        .iter()
        .next()
        .is_some_and(|(_, s)| s.is_some_and(|s| s.active != HumanLodLevel::L0));
    #[cfg(feature = "tinynedo")]
    let label = match cloth {
        Some(_) if suspended => format!("{label}\ntinyNeDO v3: suspended at reduced detail"),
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
    #[cfg(feature = "hair-motion")]
    let label = match hair.iter().next() {
        Some(status) => format!("{label}\nhair motion: {}", hair_motion(status)),
        None => label,
    };
    for mut text in &mut text {
        text.0 = label.clone();
    }
}

#[cfg(feature = "hair-motion")]
pub(crate) fn hair_motion(status: &bevy_human::HumanHairMotionStatus) -> String {
    use bevy_human::HumanHairMotionStatus::*;
    match status {
        Inactive => "inactive".into(),
        Pending => "waiting for the solver".into(),
        Simulated { steps, resets } => format!("active  {steps} steps  {resets} resets"),
        Skinned(reason) => format!("skinning ({reason})"),
    }
}

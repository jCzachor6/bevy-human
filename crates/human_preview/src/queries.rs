//! Shared query aliases for systems that read one human's build state.
use bevy::prelude::*;
use bevy_human::{
    HumanActive, HumanAnimation, HumanBuildState, HumanDiagnostics, HumanInspection, HumanRequest,
    HumanSkinning,
};

pub(crate) type PreviewHumanQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static HumanBuildState,
        Option<&'static HumanActive>,
        Option<&'static HumanSkinning>,
        Option<&'static HumanAnimation>,
    ),
>;

pub(crate) type CaptureHuman = (
    &'static HumanBuildState,
    Option<&'static HumanActive>,
    &'static HumanRequest,
    Option<&'static HumanDiagnostics>,
    Option<&'static HumanSkinning>,
    Option<&'static bevy_human::HumanLodState>,
    Option<&'static HumanInspection>,
    HairMotion,
);

/// The state of the moving hair, in a build that can move it.
#[cfg(feature = "hair-motion")]
type HairMotion = Option<&'static bevy_human::HumanHairMotionStatus>;
#[cfg(not(feature = "hair-motion"))]
type HairMotion = ();

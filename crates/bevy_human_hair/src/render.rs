//! The Bevy side of the hair.
use bevy::prelude::*;
use human_core::ContentDigest;

/// Installs the hair renderer. `bevy_human::HumanPlugin` adds it when the app does not
/// have it yet.
#[derive(Default)]
pub struct HairPlugin;

/// What the installed renderer draws and moves.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HairRenderer {
    /// The identity of the generator of the builds that this renderer draws.
    pub generator: ContentDigest,
    /// True with the feature `motion`: the GPU moves the hair.
    pub motion: bool,
}

impl Plugin for HairPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(HairRenderer {
            generator: crate::generator(),
            motion: cfg!(feature = "motion"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_reports_its_generator_and_motion() {
        let mut app = App::new();
        app.add_plugins(HairPlugin);
        let renderer = app.world().resource::<HairRenderer>();
        assert_eq!(renderer.generator, crate::generator());
        assert_eq!(renderer.motion, cfg!(feature = "motion"));
    }
}

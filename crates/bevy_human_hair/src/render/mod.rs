//! The Bevy side of the hair: the plugin and the hair material.
mod material;

pub use material::{HairMaterial, HairUniform, HairView};

use bevy::prelude::*;
use human_core::ContentDigest;

/// Installs the hair renderer. `bevy_human::HumanPlugin` adds it when the app does not
/// have it yet. Add it after the render plugins of Bevy, such as `DefaultPlugins`; an
/// app without a renderer keeps the hair materials as data.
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
        })
        .init_resource::<HairView>();
        if !app.world().contains_resource::<AssetServer>() {
            return;
        }
        if app.get_sub_app(bevy::render::RenderApp).is_some() {
            bevy::shader::load_shader_library!(app, "common.wesl");
            bevy::shader::load_shader_library!(app, "fiber.wesl");
            bevy::shader::load_shader_library!(app, "light.wesl");
            bevy::asset::embedded_asset!(app, "vertex.wesl");
            bevy::asset::embedded_asset!(app, "hair.wesl");
            bevy::asset::embedded_asset!(app, "prepass.wesl");
            app.add_plugins(MaterialPlugin::<HairMaterial>::default());
        } else if !app.world().contains_resource::<Assets<HairMaterial>>() {
            app.init_asset::<HairMaterial>();
        }
        app.add_systems(PostUpdate, material::apply_view);
        #[cfg(feature = "motion")]
        crate::motion::install(app);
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

    #[test]
    fn a_headless_app_keeps_hair_materials_and_their_view() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), HairPlugin));
        let image = Handle::<Image>::default();
        let atlas = crate::maps::FiberImages::empty((64, 64), vec![[0, 0, 64, 64]]);
        let look = crate::HairLook {
            pigment: [0.1, 0.05, 0.02],
            gray_pigment: [0.6; 3],
            gray: 0.0,
        };
        let material =
            app.world_mut()
                .resource_mut::<Assets<HairMaterial>>()
                .add(HairMaterial::new(
                    look,
                    &atlas,
                    image.clone(),
                    image.clone(),
                    image,
                ));
        app.update();
        *app.world_mut().resource_mut::<HairView>() = HairView::Tangent;
        app.update();
        let materials = app.world().resource::<Assets<HairMaterial>>();
        assert_eq!(materials.get(&material).unwrap().view, HairView::Tangent);
    }
}

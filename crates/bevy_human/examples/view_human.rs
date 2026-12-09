//! One generated human in a window: the smallest complete host.
//!
//! ```sh
//! cargo run -p bevy_human --example view_human -- \
//!     assets/humans/dressed-walk.human.json assets/packs
//! ```
use bevy::prelude::*;
use bevy_human::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let recipe_path = args
        .next()
        .ok_or("usage: view_human <recipe.human.json> [package folder]")?;
    let package_root = args.next().unwrap_or_else(|| "assets/packs".to_owned());

    // The recipe is checked here. The plugin builds it on a task and reports with messages.
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string(recipe_path)?)?.into_recipe();
    let registry = HumanPackageRegistry::from_package_root(package_root)?;

    App::new()
        .add_plugins((DefaultPlugins, HumanPlugin))
        .insert_resource(registry)
        .add_systems(Startup, move |mut commands: Commands| {
            // The human stands on the origin of its root entity, with +Y up.
            commands.spawn(HumanRequest::from_recipe(recipe.clone()));
            commands.spawn((
                Camera3d::default(),
                Transform::from_xyz(0.0, 1.1, 3.4).looking_at(Vec3::new(0.0, 0.9, 0.0), Vec3::Y),
            ));
            commands.spawn((
                DirectionalLight {
                    illuminance: 6_000.0,
                    ..default()
                },
                Transform::from_xyz(2.2, 4.5, 3.0).looking_at(Vec3::new(0.0, 0.9, 0.0), Vec3::Y),
            ));
        })
        .add_systems(Update, report)
        .run();
    Ok(())
}

fn report(mut ready: MessageReader<HumanReady>, mut failed: MessageReader<HumanFailed>) {
    for message in ready.read() {
        println!("human ready: generation {}", message.generation);
    }
    for message in failed.read() {
        eprintln!("human failed: {}", message.error);
    }
}

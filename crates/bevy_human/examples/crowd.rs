//! Move the camera with Up and Down. The title shows how many actors use each level.
//! cargo run -p bevy_human --features example-window --example crowd -- assets/packs
mod common;
#[path = "common/scene.rs"]
mod scene;

use bevy::prelude::*;
use bevy_human::prelude::*;

fn main() -> Result<AppExit, Box<dyn std::error::Error>> {
    let (recipe, registry) = common::walker()?;
    let mut app = scene::scene(registry, Transform::from_xyz(0.0, 1.0, 2.1));
    app.add_systems(Startup, move |mut commands: Commands| {
        // Leave the central aisle open. All rows share one fitted appearance.
        for (z, count, spread) in [
            (0.0, 1, 0.0),
            (-3.0, 2, 1.8),
            (-9.0, 4, 5.8),
            (-22.0, 10, 14.0),
        ] {
            for i in 0..count {
                let x = if count == 1 {
                    0.0
                } else {
                    spread * (2.0 * i as f32 / (count - 1) as f32 - 1.0)
                };
                commands.spawn((
                    Transform::from_xyz(x, 0.0, z),
                    HumanRequest::from_recipe(recipe.clone()),
                    HumanCharacter::npc(),
                    HumanMotionSet::people(),
                    HumanLod::Automatic,
                ));
            }
        }
    })
    .add_systems(Update, (move_camera, show_levels));
    Ok(app.run())
}

fn move_camera(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut cameras: Query<&mut Transform, With<Camera3d>>,
) {
    let direction =
        i8::from(keys.pressed(KeyCode::ArrowDown)) - i8::from(keys.pressed(KeyCode::ArrowUp));
    for mut camera in &mut cameras {
        camera.translation.z = (camera.translation.z
            + f32::from(direction) * time.delta_secs() * 5.0)
            .clamp(2.1, 32.0);
    }
}

fn show_levels(actors: Query<&HumanLodState, With<HumanActive>>, mut windows: Query<&mut Window>) {
    let mut counts = [0; 4];
    for state in &actors {
        counts[state.active as usize] += 1;
    }
    let [a, b, c, d] = counts;
    let title = format!("Crowd    Up / Down to move    L0 {a}    L1 {b}    L2 {c}    L3 {d}");
    for mut window in &mut windows {
        if window.title != title {
            window.title.clone_from(&title);
        }
    }
}

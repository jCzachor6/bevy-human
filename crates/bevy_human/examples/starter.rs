//! A dressed player walks a circle. Hold Shift to run or Space to stand. Press C to change the tunic.
//! cargo run -p bevy_human --features example-window --example starter -- assets/packs
mod common;
#[path = "common/scene.rs"]
mod scene;

use bevy::prelude::*;
use bevy_human::{human_core::AssetId, prelude::*};

fn main() -> Result<AppExit, Box<dyn std::error::Error>> {
    let (recipe, registry) = common::walker()?;
    let camera = Transform::from_xyz(0.0, 1.25, 3.2).looking_at(Vec3::Y * 0.9, Vec3::Y);
    let mut app = scene::scene(registry, camera);
    app.add_systems(
        Startup,
        move |mut commands: Commands,
              mut meshes: ResMut<Assets<Mesh>>,
              mut materials: ResMut<Assets<StandardMaterial>>| {
            let player = commands
                .spawn((
                    HumanRequest::from_recipe(recipe.clone()),
                    HumanCharacter::player(),
                    HumanMotionSet::people(),
                    HumanLod::Fixed(HumanLodLevel::L0),
                ))
                .id();
            // Keep the baton on a game entity so it follows the new hand after a rebuild.
            commands.spawn((
                HumanSocket::right_hand(player, Transform::from_xyz(0.0, 0.08, 0.0)),
                Visibility::Hidden,
                Mesh3d(meshes.add(Cuboid::new(0.04, 0.46, 0.04))),
                MeshMaterial3d(materials.add(Color::srgb(0.95, 0.41, 0.07))),
            ));
        },
    )
    .add_systems(Update, (walk, change_tunic, show_bound_items));
    Ok(app.run())
}

fn show_bound_items(mut items: Query<(&HumanSocket, &mut Visibility)>) {
    for (socket, mut visibility) in &mut items {
        visibility.set_if_neq(if socket.joint().is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

fn walk(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut players: Query<(&mut Transform, &mut HumanMotion), With<HumanActive>>,
    mut cameras: Query<&mut Transform, (With<Camera3d>, Without<HumanActive>)>,
) {
    for (mut root, mut motion) in &mut players {
        let speed = if keys.pressed(KeyCode::Space) {
            0.0
        } else if keys.pressed(KeyCode::ShiftLeft) {
            4.5
        } else {
            1.4
        };
        // The game moves the root. The plugin animates the joints from the same velocity.
        let dt = time.delta_secs();
        root.rotate_y(speed * dt / 3.0);
        motion.velocity = root.rotation * Vec3::Z * speed;
        root.translation += motion.velocity * dt;
        for mut camera in &mut cameras {
            camera.translation = root.translation + Vec3::new(0.0, 1.25, 3.2);
        }
    }
}

fn change_tunic(keys: Res<ButtonInput<KeyCode>>, mut players: Query<&mut HumanRequest>) {
    if !keys.just_pressed(KeyCode::KeyC) {
        return;
    }
    for mut request in &mut players {
        if let HumanRequest::Recipe(recipe) = &mut *request
            && let Some(tunic) = recipe
                .attachments
                .iter_mut()
                .find(|part| part.asset.as_str() == "human.wardrobe/clothes/tunic")
        {
            tunic.material = tunic
                .material
                .is_none()
                .then(|| AssetId::new("human.wardrobe/materials/trousers").unwrap());
        }
    }
}

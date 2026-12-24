//! One generated human in a window: the smallest complete host.
//!
//! ```sh
//! cargo run -p bevy_human --features example-window --example view_human -- \
//!     assets/humans/dressed-walk.human.json assets/packs
//! ```
//!
//! With `--play`, the same recipe gives a player and an NPC in a small scene. Both run through
//! the same motion and equipment code of the game layer, in `support/game.rs`:
//!
//! ```sh
//! cargo run -p bevy_human --features example-window --example view_human -- --play \
//!     assets/humans/dressed-walk.human.json assets/packs
//! ```
//!
//! The keys of `--play` are W, A, S and D or the arrows (move), Shift (run), Space (jump), Tab
//! (swap the player and the NPC), E (equip or unequip a prop in the right hand of the player),
//! C (change the outfit of the player while it moves) and F (attack).
#[path = "support/game.rs"]
mod game;

use bevy::prelude::*;
use bevy_human::prelude::*;
use game::{NpcControl, Outfit, PlayerControl};
use std::collections::HashMap;

const CONTROLS: &str = "--play keys: W A S D or the arrows move, Shift runs, Space jumps, \
Tab swaps the player and the NPC, E equips or unequips a prop in the right hand of the player, \
C changes the outfit of the player, F attacks.";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let play = args.peek().is_some_and(|arg| arg.as_str() == "--play");
    if play {
        args.next();
    }
    let recipe_path = args
        .next()
        .ok_or("usage: view_human [--play] <recipe.human.json> [package folder]")?;
    let package_root = args.next().unwrap_or_else(|| "assets/packs".to_owned());

    // The recipe is checked here. The plugin builds it on a task and reports with messages.
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string(recipe_path)?)?.into_recipe();
    let registry = HumanPackageRegistry::from_package_root(package_root)?;

    if play {
        run_play(recipe, registry);
    } else {
        run_view(recipe, registry);
    }
    Ok(())
}

fn run_view(recipe: HumanRecipe, registry: HumanPackageRegistry) {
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
}

fn run_play(recipe: HumanRecipe, registry: HumanPackageRegistry) {
    println!("{CONTROLS}");
    App::new()
        .add_plugins((DefaultPlugins, HumanPlugin, HumanGamePlugin))
        .insert_resource(registry)
        .init_resource::<Props>()
        .add_systems(
            Startup,
            move |mut commands: Commands,
                  mut meshes: ResMut<Assets<Mesh>>,
                  mut materials: ResMut<Assets<StandardMaterial>>| {
                commands.spawn((
                    Mesh3d(meshes.add(Plane3d::default().mesh().size(30.0, 30.0))),
                    MeshMaterial3d(materials.add(StandardMaterial::default())),
                ));
                game::spawn_actor(&mut commands, &recipe, Vec3::new(-1.0, 0.0, 0.0), true);
                game::spawn_actor(&mut commands, &recipe, Vec3::new(1.0, 0.0, 0.0), false);
                commands.spawn((Camera3d::default(), Transform::default()));
                commands.spawn((
                    DirectionalLight {
                        illuminance: 6_000.0,
                        ..default()
                    },
                    Transform::from_xyz(2.2, 4.5, 3.0)
                        .looking_at(Vec3::new(0.0, 0.9, 0.0), Vec3::Y),
                ));
            },
        )
        .add_systems(
            Update,
            (
                (steer_player, game::steer_npcs, game::move_actors).chain(),
                controls,
                equip_prop,
                follow_camera,
            ),
        )
        .add_systems(Update, report)
        .run();
}

/// The intent of the keyboard: W, S, A and D or the arrows move, Shift runs and Space jumps.
fn steer_player(
    keys: Res<ButtonInput<KeyCode>>,
    mut players: Query<&mut game::Controlled, With<PlayerControl>>,
) {
    let mut direction = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
        direction.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
        direction.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        direction.x += 1.0;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        direction.x -= 1.0;
    }
    let intent = game::Intent {
        direction,
        run: keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight),
        jump: keys.just_pressed(KeyCode::Space),
    };
    for mut player in &mut players {
        player.intent = intent;
    }
}

/// The prop of each actor that holds one, keyed by the actor.
#[derive(Resource, Default)]
struct Props(HashMap<Entity, Entity>);

/// The keys of `--play` that swap, change or attack. The movement goes on while they run.
fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    players: Query<Entity, With<PlayerControl>>,
    npcs: Query<Entity, With<NpcControl>>,
    mut outfits: Query<&mut Outfit>,
    mut actions: Query<&mut HumanActions>,
) {
    if keys.just_pressed(KeyCode::Tab)
        && let (Ok(player), Ok(npc)) = (players.single(), npcs.single())
    {
        game::swap_controllers(&mut commands, player, npc);
    }
    let Ok(player) = players.single() else {
        return;
    };
    if keys.just_pressed(KeyCode::KeyC)
        && let Ok(mut outfit) = outfits.get_mut(player)
    {
        game::change_outfit(&mut commands, player, &mut outfit);
    }
    if keys.just_pressed(KeyCode::KeyF)
        && let Ok(mut actions) = actions.get_mut(player)
    {
        game::attack(&mut actions);
    }
}

/// The key E equips the player with a prop in the right hand, or takes the prop off again.
fn equip_prop(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut props: ResMut<Props>,
    players: Query<Entity, With<PlayerControl>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !keys.just_pressed(KeyCode::KeyE) {
        return;
    }
    let Ok(player) = players.single() else {
        return;
    };
    if let Some(prop) = props.0.remove(&player) {
        game::unequip(&mut commands, prop);
        return;
    }
    let prop = game::equip(&mut commands, player);
    let material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.5, 0.5, 0.52),
        ..default()
    });
    commands
        .entity(prop)
        .insert((
            Mesh3d(meshes.add(Cuboid::new(0.04, 0.9, 0.04))),
            MeshMaterial3d(material),
        ))
        .with_child((
            PointLight {
                range: 2.0,
                intensity: 20_000.0,
                ..default()
            },
            Transform::from_xyz(0.0, 0.45, 0.0),
        ));
    props.0.insert(player, prop);
}

/// Keeps the camera behind the player.
fn follow_camera(
    players: Query<&Transform, (With<PlayerControl>, Without<Camera3d>)>,
    mut cameras: Query<&mut Transform, With<Camera3d>>,
) {
    let Ok(player) = players.single() else {
        return;
    };
    let Ok(mut camera) = cameras.single_mut() else {
        return;
    };
    let target = player.translation + Vec3::new(0.0, 1.0, 0.0);
    *camera = Transform::from_translation(player.translation + Vec3::new(0.0, 2.2, -4.5))
        .looking_at(target, Vec3::Y);
}

fn report(
    mut ready: MessageReader<HumanReady>,
    mut complete: MessageReader<HumanComplete>,
    mut failed: MessageReader<HumanFailed>,
) {
    for message in ready.read() {
        println!("human ready: generation {}", message.generation);
    }
    for message in complete.read() {
        println!("human complete: generation {}", message.generation);
    }
    for message in failed.read() {
        eprintln!("human failed: {}", message.error);
    }
}

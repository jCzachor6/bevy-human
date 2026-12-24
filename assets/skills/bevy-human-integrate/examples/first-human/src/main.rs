//! A dressed guard walks a circle with a sword in his hand.
//! Shift: run. Space: stand. F: attack. C: dye the jerkin, then take it off, then put it on.
use bevy::{asset::io::file::FileAssetReader, prelude::*};
use bevy_human::{HumanDiskCache, prelude::*};

#[derive(Component)]
struct Guard;

fn main() -> Result<AppExit, Box<dyn std::error::Error>> {
    // Opens and checks every package in the folder, and tells here if one is missing. The recipe
    // comes from the same `assets` folder through the asset server.
    let packages = FileAssetReader::get_base_path().join("assets/packs");
    let registry = HumanPackageRegistry::from_package_root(packages)?;
    Ok(App::new()
        .add_plugins((DefaultPlugins, HumanPlugin, HumanGamePlugin))
        .insert_resource(registry)
        // The second start of the game reads the painted images in place of painting them.
        .insert_resource(HumanDiskCache::new("cache/humans", 2 << 30))
        .insert_resource(ClearColor(Color::srgb(0.52, 0.67, 0.8)))
        .add_systems(Startup, setup)
        .add_systems(Update, (report, walk, attack, change_clothes))
        .run())
}

fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Light from all sides: skin and hair look like plastic under one bare lamp. A game has an
    // environment map of its own.
    let (sky, walls, floor) = (
        Color::srgb(0.75, 0.85, 1.0),
        Color::srgb(0.75, 0.75, 0.72),
        Color::srgb(0.4, 0.38, 0.35),
    );
    commands.spawn((
        Camera3d::default(),
        EnvironmentMapLight::hemispherical_gradient(&mut images, sky, walls, floor)
            .with_intensity(1200.0),
        Transform::from_xyz(0.0, 1.3, 4.5).looking_at(Vec3::Y * 0.9, Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 9_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(3.0, 5.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(50.0, 50.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.41, 0.47, 0.42))),
    ));
    let guard = commands
        .spawn((
            Guard,
            HumanRequest::from_asset(assets.load("humans/guard.human.json")),
            Transform::from_xyz(-1.5, 0.0, 0.0),
            // The game layer: walking by speed, actions, detail levels.
            HumanCharacter::player(),
            HumanMotionSet::people(),
            HumanActionSet::new()
                .with(HumanAction::ual("attack", "Sword_Attack").with_marker("hit", 0.4)),
        ))
        .id();
    // The item is an entity of the game. It follows the hand, also after new clothes.
    commands.spawn((
        HumanSocket::right_hand(guard, Transform::from_xyz(0.0, 0.08, 0.0)),
        Mesh3d(meshes.add(Cuboid::new(0.03, 0.9, 0.03))),
        MeshMaterial3d(materials.add(Color::srgb(0.7, 0.7, 0.75))),
    ));
}

/// The game moves the root and gives the plugin the same velocity. The plugin moves the joints.
fn walk(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut guards: Query<(&mut Transform, &mut HumanMotion), (With<Guard>, With<HumanActive>)>,
) {
    let speed = match () {
        _ if keys.pressed(KeyCode::Space) => 0.0,
        _ if keys.pressed(KeyCode::ShiftLeft) => 3.5,
        _ => 1.4,
    };
    for (mut root, mut motion) in &mut guards {
        root.rotate_y(speed * time.delta_secs() / 1.5);
        motion.velocity = root.rotation * Vec3::Z * speed;
        root.translation += motion.velocity * time.delta_secs();
    }
}

fn attack(
    keys: Res<ButtonInput<KeyCode>>,
    mut guards: Query<&mut HumanActions, With<Guard>>,
    mut events: MessageReader<HumanAnimationEvent>,
) {
    for mut actions in &mut guards {
        if keys.just_pressed(KeyCode::KeyF) {
            actions.play("attack");
        }
    }
    for event in events.read() {
        if let HumanAnimationEventKind::Marker { marker, .. } = &event.kind {
            info!("{marker}");
        }
    }
}

/// A new request on the same root. The old look stays until the new one is ready.
fn change_clothes(
    keys: Res<ButtonInput<KeyCode>>,
    recipes: Res<Assets<HumanRecipeAsset>>,
    mut guards: Query<&mut HumanRequest, With<Guard>>,
) {
    if !keys.just_pressed(KeyCode::KeyC) {
        return;
    }
    for mut request in &mut guards {
        let mut recipe = match &*request {
            HumanRequest::Recipe(recipe) => (**recipe).clone(),
            HumanRequest::Asset(handle) => match recipes.get(handle) {
                Some(asset) => asset.0.recipe().clone(),
                None => continue,
            },
        };
        let jerkin = "human.wardrobe/clothes/leather-jerkin";
        let mut worn = recipe.attachments.iter_mut();
        let Some(jerkin) = worn.find(|part| part.asset.as_str() == jerkin) else {
            continue;
        };
        match (jerkin.enabled, &jerkin.inputs.primary) {
            (true, None) => jerkin.inputs.primary = Some("#4a1f1c".into()),
            (true, Some(_)) => jerkin.enabled = false,
            (false, _) => (jerkin.enabled, jerkin.inputs.primary) = (true, None),
        }
        *request = HumanRequest::from_recipe(recipe);
    }
}

/// `HumanReady`: it can walk. `HumanComplete`: it has all its details.
fn report(
    mut ready: MessageReader<HumanReady>,
    mut complete: MessageReader<HumanComplete>,
    mut failed: MessageReader<HumanFailed>,
) {
    for event in ready.read() {
        info!("{} is ready", event.entity);
    }
    for event in complete.read() {
        info!("{} is complete", event.entity);
    }
    for event in failed.read() {
        error!("{}: {}", event.entity, event.error);
    }
}

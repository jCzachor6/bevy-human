//! Window, light and ground shared by the two client examples.
use bevy::{core_pipeline::tonemapping::Tonemapping, prelude::*};
use bevy_human::prelude::*;

pub fn scene(registry: HumanPackageRegistry, camera: Transform) -> App {
    let mut app = App::new();
    app.add_plugins((DefaultPlugins, HumanPlugin, HumanGamePlugin))
        .insert_resource(registry)
        .insert_resource(ClearColor(Color::srgb(0.52, 0.67, 0.8)))
        .add_systems(
            Startup,
            move |mut commands: Commands,
                  mut meshes: ResMut<Assets<Mesh>>,
                  mut materials: ResMut<Assets<StandardMaterial>>| {
                commands.spawn((Camera3d::default(), Tonemapping::Reinhard, camera));
                commands.spawn((
                    DirectionalLight {
                        illuminance: 9_000.0,
                        shadow_maps_enabled: true,
                        ..default()
                    },
                    Transform::from_xyz(3.0, 5.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
                ));
                commands.spawn((
                    Mesh3d(meshes.add(Plane3d::default().mesh().size(100.0, 100.0))),
                    MeshMaterial3d(materials.add(Color::srgb(0.41, 0.47, 0.42))),
                ));
            },
        )
        .add_systems(
            Update,
            |mut failed: MessageReader<HumanFailed>, mut exit: MessageWriter<AppExit>| {
                for event in failed.read() {
                    eprintln!("Actor {:?} failed to build. {}", event.entity, event.error);
                    if !event.previous_generation_active {
                        exit.write(AppExit::error());
                    }
                }
            },
        );
    app
}

# Speed, memory and crowds

Contents: [detail levels](#detail-levels), [crowds](#crowds), [limits](#limits), [disk cache](#disk-cache),
[prebuilt characters](#prebuilt-characters), [measure](#measure), [fixed characters](#fixed-characters).

## Detail levels

With `HumanGamePlugin` a root with a `HumanCharacter` takes a level by its height on the screen. The level changes images and meshes and
never the joints, the clip or the items:

| Level | Height in pixels | Shows | Pose |
| --- | --- | --- | --- |
| L0 | 650 and more | Everything, and moving hair, cloth and flesh | Each frame |
| L1 | 240 to 650 | Fewer triangles, skin up to 1024 px | 30 Hz |
| L2 | 90 to 240 | Coarse surfaces, skin up to 512 px, a proxy for the shadow | 15 Hz |
| L3 | below 90 | One merged surface with an atlas of 256 px, no shadow | 8 Hz |

A root without `HumanCharacter`, and an app without `HumanGamePlugin`, stay at L0. Read `HumanLodState` on the root.

```rust
fn views(mut commands: Commands, minimap: Query<Entity, Added<Camera2d>>, main: Query<Entity, Added<Camera3d>>) {
    for camera in &minimap {
        commands.entity(camera).insert(HumanLodView::Exclude); // this view asks for no detail
    }
    for camera in &main {
        commands.entity(camera).insert(HumanCameraCut); // on a cut: take the new level at once
    }
}

fn hero(mut commands: Commands, actors: Query<(Entity, &HumanCharacter), Added<HumanCharacter>>) {
    for (actor, character) in &actors {
        if character.kind == HumanCharacterKind::Player {
            commands.entity(actor).insert(HumanLod::Fixed(HumanLodLevel::L0));
        }
    }
}
```

`HumanLodSettings` has the limits between the levels, `HumanLodShadows` on a root the policy of its shadow.

## Crowds

What a crowd costs depends on its different looks and not on its size. A hundred people in twelve looks stand on the screen of an Apple M5 after 1.4 s, are complete after 18 s, and
take 28 ms of the GPU for a frame.

- Same recipe, same work: ten people from one recipe are built once. Vary some tens of recipes at most, and dye their clothes: dyes share every image.
- A distant character is painted like a near one. Bring the images of a crowd with the [disk cache](#disk-cache): then no program runs again.
- `HumanCharacter::npc()` gives a skin color of 2048 pixels, a player and a root without the game layer one of 4096.
  `bevy_human::shading::HumanSkinDetail` changes that for all.
- Use `"skinning": "gpu4"` in every recipe of a crowd.
- Leave out `hair.motion` and `physics.cloth` for those who never come near.
- Makeup around the eyes belongs to one body, so its images are not shared between bodies.
- The nearest human to the camera is built first. `HumanBuildFocus(position)` chooses another place, for example the one behind a door.

## Limits

```rust
fn limits(app: &mut App) -> Result {
    app.insert_resource(HumanResourceLimits {
        max_active_builds: 2,                // workers at a time
        max_uploads_per_frame: 32,           // images and meshes for the GPU in a frame
        max_commits_per_frame: 8,            // humans that appear or change in a frame
        image_bytes: 1024 * 1024 * 1024,     // the default is 512 MiB
        mesh_bytes: 512 * 1024 * 1024,       // the default is 256 MiB
    });
    let registry = HumanPackageRegistry::from_package_root("assets/packs")?
        .with_variant_limit(16)              // finished builds that stay in memory, default 8
        .with_clip_limit(64)                 // adapted clips, default 32
        .with_skin_memory(0);                // raw painted skins, default 320 MiB
    app.insert_resource(registry);
    Ok(())
}
```

A human that does not fit fails with `HUMAN_RESOURCE_LIMIT`, and the one on the screen stays. While a human changes its look both sets are in
memory, so leave room for one more. A long frame while people appear: lower `max_uploads_per_frame` and `max_commits_per_frame`.

## Disk cache

```rust
use bevy_human::HumanDiskCache;

fn keep_images(app: &mut App) {
    app.insert_resource(HumanDiskCache::new("cache/humans", 2 << 30)); // folder, limit in bytes
}
```

Insert it before the first request. The app paints a human once, and each later start reads it: the human appears complete, without the
simple form. The name of a file is the digest of all that its images depend on, so nothing goes out of date and nothing has to be
cleaned. Use a folder that the player can write. A game can bring the folder for its heroes: fill it with the release build, once for each platform,
because devices read different formats.

## Prebuilt characters

A bake holds the finished shape of one recipe. It saves the fit of the body, the clothes, the hair and the rig, and not the painting:

```sh
human_tool bake assets/humans/guard.human.json --package-root assets/packs --output assets/characters/guard.human.baked
```

```rust
fn prebuilt(app: &mut App, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    let recipe = HumanRecipe::from_json(text)?;
    let limits = PackageLimits::default();
    let registry = HumanPackageRegistry::for_recipe(&PackageSource::disk("assets/packs")?, &recipe, &limits)?
        .with_prebuilt(&recipe, PackageSource::disk("assets/characters")?, "guard.human.baked", &limits)?;
    app.insert_resource(registry);
    Ok(())
}
```

Spawn the usual `HumanRequest`, and keep the packages. `HumanBuildSource` on the root says `Prebuilt`, or `Rebuilt` when the file did not fit:
the reason is in `HumanDiagnostics::warnings`. Bake again after each change of the recipe, the packages or the crate.

`PackageSource::from_reader` takes a function that reads a path, for packages inside an archive of the game.

## Measure

Measured on an Apple M5 with a release build and nothing else running:

| | First picture | Complete |
| --- | ---: | ---: |
| The first human of the app | 0.4 s | 2.8 s |
| One more with another look | 0.1 s | 1.6 s |
| Eight humans | 0.4 s, all after 0.6 s | 4.5 s |
| The first one, painted by an earlier run | 0.7 s | 0.7 s |
| One more from the disk | 0.25 s | 0.25 s |

The first complete human makes one long frame, because the shaders are compiled for it: up to 3 s at the very first start of the program on macOS, and 0.15 s later. Hide it
behind a loading screen that ends at `HumanComplete`.

Do not guess about your own people. In a checkout of the repository, on a machine that does nothing else:

```sh
cargo run --release --locked -p human_preview --features hair-motion,cloth-motion --bin human_bench -- --recipe assets/humans/cast/osric.human.json --scene hero --json bench.json
```

It prints the build, the memory, and the time of the CPU and the GPU for the scenes `close-up`, `hero`, `line` (eight heroes) and `crowd`
(100 people). In the game, read `bevy_human::HumanBuildTimes` on the root for the stages of a build, and `human_tool generate` for the triangles.
What costs most: long hair that fills the picture, and the skin in a close-up. See the
[measurements](https://github.com/jCzachor6/bevy-human/blob/main/docs/performance.md).

## Fixed characters

A person that never changes can be a glTF file. The game then needs neither the crate nor the packages for it:

```sh
human_tool export-glb assets/humans/guard.human.json --package-root assets/packs --clip ual.core/animations/in_place/Walk_Loop --output guard.glb
```

A GLB has four weights for each vertex, no detail levels, no moving hair and cloth, and simpler materials.

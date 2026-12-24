# Change a human while the game runs

Contents: [the rule](#the-rule), [clothes and dyes](#clothes-and-dyes), [another body, face or hair](#another-body-face-or-hair),
[hidden parts](#hidden-parts), [hair, cloth and flesh in motion](#hair-cloth-and-flesh-in-motion),
[one material or image](#one-material-or-image).

## The rule

Take the recipe, change it, insert it as a new `HumanRequest` on the **same root**. The plugin builds only what changed, on a
task, and swaps it in one frame. Until then the old look stays, and it stays for good if the new recipe fails.

| Goes on | Starts again |
| --- | --- |
| The root and its `Transform`, `HumanClock`, locomotion, running actions, items with a `HumanSocket`, `HumanHiddenParts`, `HumanDimensionsOverride` | Joint entities after a change of the body: find them again through `HumanJointRoles` |
| The clip time, when the new recipe plays the same clip | A `HumanAnimation` that the game inserted on a recipe without a clip |

`HumanReady` comes again with a new generation, then `HumanComplete`. `HumanActive::rig_change` tells whether the joints are the same.

A request from an asset holds no recipe. Take it from the asset:

```rust
fn recipe_of(request: &HumanRequest, recipes: &Assets<HumanRecipeAsset>) -> Option<HumanRecipe> {
    match request {
        HumanRequest::Recipe(recipe) => Some((**recipe).clone()),
        HumanRequest::Asset(handle) => Some(recipes.get(handle)?.0.recipe().clone()),
    }
}
```

With a request from an asset, a change of the JSON file rebuilds the human too, if the app has the Bevy feature `file_watcher`. Use it to
tune a person beside the running game.

## Clothes and dyes

```rust
use bevy_human::human_core::{AssetId, recipe::{Attachment, AttachmentSlot, GarmentInputs}};

/// Put a garment on, or give a worn one another dye.
fn wear(recipe: &mut HumanRecipe, garment: &str, dye: Option<&str>) -> Result {
    let asset = AssetId::new(format!("human.wardrobe/clothes/{garment}"))?;
    let inputs = GarmentInputs { primary: dye.map(Into::into), ..default() };
    match recipe.attachments.iter_mut().find(|worn| worn.asset == asset) {
        Some(worn) => (worn.enabled, worn.inputs) = (true, inputs),
        None => recipe.attachments.push(Attachment {
            slot: AttachmentSlot::Clothes,
            asset,
            material: None,
            enabled: true,
            inputs,
        }),
    }
    Ok(())
}

fn take_off(recipe: &mut HumanRecipe, garment: &str) {
    recipe.attachments.retain(|worn| !worn.asset.as_str().ends_with(&format!("/{garment}")));
}
```

A dye, wear and dirt cost no image: they are numbers of the material. Do one change per key press or event, not one per frame.
Which garments there are and what their three dyes color: the skill `bevy-human-clothes`.

## Another body, face or hair

Edit the fields, or lay a fragment over the recipe. An object goes in key by key, `null` removes a key:

```rust
fn older(recipe: &HumanRecipe) -> Result<HumanRecipe, HumanError> {
    let fragment = r##"{
        "body": { "age": 0.8 },
        "hair": { "style": "textured_crop", "gray": 0.8 },
        "beard": null
    }"##;
    Ok(recipe.with_fragment(fragment)?.into_recipe())
}
```

A new body fits the clothes, the rig and the clips again. New skin or makeup paints images, which takes some seconds.

## Hidden parts

`HumanHiddenParts` on the root hides surfaces and keeps them hidden through every rebuild:

```rust
use bevy_human::human_core::face::FaceKind;

fn put_helmet_on(mut commands: Commands, actors: Query<Entity, Added<HumanActive>>) {
    for actor in &actors {
        commands.entity(actor).insert(HumanHiddenParts::new([HumanPart::Hair]));
    }
}

fn first_person(mut commands: Commands, player: Single<Entity, Added<HumanActive>>) {
    let face = FaceKind::ALL.map(|kind| HumanPart::Attachment(kind.asset()));
    let parts = [HumanPart::Body, HumanPart::Hair, HumanPart::Beard].into_iter().chain(face);
    commands.entity(*player).insert(HumanHiddenParts::new(parts));
}
```

The body is one surface: the head has no part of its own. Put the component on before the first build, even when it is empty, if single
garments hide and show in play. The camera of a first person view stands at `HumanDimensions::eye_point()`. Hide the whole person with
`Visibility` on the root.

## Hair, cloth and flesh in motion

| Motion | Feature | Recipe | Component on the root |
| --- | --- | --- | --- |
| Hair, long beards | `hair-motion` | `hair.motion`, `beard.motion` | `HumanHairMotion`, status `HumanHairMotionStatus` |
| Skirts, coats, cloaks, hanging things | `cloth-motion` | `physics.cloth.enabled` | `HumanClothMotion`, status `HumanClothMotionStatus` |
| Belly, chest, thighs, cheeks | none | `physics.jelly.strength`, `0` to `2`, on by default with `1` | `HumanJelly` |

```rust
fn storm(mut wind: ResMut<HumanWind>) {
    wind.0 = Vec3::new(3.0, 0.0, 0.0); // meters per second, for hair and cloth of all humans
}

fn calm(mut commands: Commands, actors: Query<Entity, With<HumanClothMotion>>) {
    for actor in &actors {
        commands.entity(actor).remove::<HumanClothMotion>();
        commands.entity(actor).insert(HumanJelly { strength: 0.5 });
    }
}

fn why_not(actors: Query<(Entity, &HumanHairMotionStatus), Changed<HumanHairMotionStatus>>) {
    for (actor, status) in &actors {
        if let HumanHairMotionStatus::Skinned(reason) = status {
            warn!("the hair of {actor} follows the skin: {reason}");
        }
    }
}
```

They move at detail level L0 while the human is visible, need a rig and compute shaders, and follow the clock of the actor. Without them
the same hair and cloth follow the skin. A root may turn, move and have one scale for all axes.

## One material or image

Each actor has materials of its own, and shares the images. Wait for `HumanComplete`: the surfaces of the simple form go away.

```rust
fn blush(world: &mut World) {
    let mut parts = world.query::<(Entity, &HumanPart)>();
    let bodies: Vec<Entity> = parts
        .iter(world)
        .filter_map(|(entity, part)| (*part == HumanPart::Body).then_some(entity))
        .collect();
    for body in bodies {
        edit_human_material(world, body, |material| material.base_color = Color::srgb(1.0, 0.9, 0.9));
    }
}
```

`human_material(world, part)` reads the standard material of a surface, and `edit_human_image(world, part, &image, |rgba| ...)` gives this one
actor a copy of an image and edits its pixels: a tattoo, a wound, a crest. The hair has a material of another kind and no editable
images. An edit lasts until the next rebuild of that surface, so keep it in the recipe where the recipe has a field for it.

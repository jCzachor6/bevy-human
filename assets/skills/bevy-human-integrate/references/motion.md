# Motion

Contents: [two ways to play clips](#two-ways-to-play-clips), [locomotion](#locomotion), [actions and hits](#actions-and-hits),
[footsteps](#footsteps), [time](#time), [one clip without the game layer](#one-clip-without-the-game-layer),
[root motion](#root-motion), [items](#items), [corrections, IK and ragdolls](#corrections-ik-and-ragdolls),
[eyes and faces](#eyes-and-faces), [two people in one clip](#two-people-in-one-clip), [teleports](#teleports),
[which clips there are](#which-clips-there-are).

## Two ways to play clips

| Root has | What plays | Change it with |
| --- | --- | --- |
| `HumanRequest` alone | The clip of the recipe, in a loop | `HumanAnimation::set_clip`, `seek`, `set_speed`, `set_paused` |
| `HumanCharacter` and `HumanMotionSet` too, with `HumanGamePlugin` | Clips that fit the velocity of the root, and actions over them | `HumanMotion`, `HumanActions` |

While the game layer has clips it owns the joints (marker `HumanGameDriven`), and `HumanAnimation` stands still. Do not
mix both on one actor.

## Locomotion

Write `HumanMotion` in `Update` or earlier, each frame:

| Field | Meaning |
| --- | --- |
| `velocity` | World space, m/s. `x` and `z` are the way over the ground, `y` is the vertical speed |
| `grounded` | From the controller of the game. `false` with a rise of more than `JUMP_MIN_SPEED` is a jump, else a fall |
| `facing` | `HumanFacing::Root` (default), or `HumanFacing::Direction(world)` to look one way and walk another: that gives strafes and steps back |

`HumanMotionSet::people()` fills all ten roles from `human.motion` and `ual.core`, so the recipe pins both. Replace a
role with a clip of your choice. A `speed_clip` lets the plugin measure the speed of a gait on this body:

```rust
use bevy_human::human_core::AssetId;

fn tired(mut commands: Commands, assets: Res<AssetServer>) -> Result {
    let clip = |family: &str, name: &str| AssetId::new(format!("ual.core/animations/{family}/{name}"));
    let walk = HumanMotionClip::measured(
        clip("in_place", "Walk_Formal_Loop")?,
        clip("root_motion", "Walk_Formal_Loop")?,
    );
    let set = HumanMotionSet::people()
        .with(LocomotionRole::Walk, walk)
        .with(LocomotionRole::Idle, HumanMotionClip::new(clip("in_place", "Idle_Tired_Loop")?));
    commands.spawn((
        HumanRequest::from_asset(assets.load("humans/guard.human.json")),
        HumanCharacter::npc(),
        set,
    ));
    Ok(())
}
```

A role without a clip falls back to a near one. `HumanMotionClips::problems()` on the root tells why a clip is missing.
`HumanCharacter::player()` answers the velocity faster than `npc()`: `response` 0.08 s against 0.25 s, see `with_motion`.

## Actions and hits

An action is a clip over the locomotion. The mask `UpperBody` (default) leaves the legs to the walk, `WholeBody` takes all.
Markers are times in the clip in seconds: the game sets them, no package has any.

```rust
#[derive(Component)]
struct Fighter;

fn arm(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn((
        Fighter,
        HumanRequest::from_asset(assets.load("humans/guard.human.json")),
        HumanCharacter::player(),
        HumanMotionSet::people(),
        HumanActionSet::new()
            .with(HumanAction::ual("attack", "Sword_Attack").with_marker("hit", 0.4))
            .with(HumanAction::ual("roll", "Roll").with_mask(HumanActionMask::WholeBody)),
    ));
}

fn fight(keys: Res<ButtonInput<KeyCode>>, mut fighters: Query<(&mut HumanActions, &HumanActionClips), With<Fighter>>) {
    for (mut actions, clips) in &mut fighters {
        if keys.just_pressed(KeyCode::KeyF) && clips.is_ready("attack") {
            let _instance = actions.play("attack"); // the same number is in each event of this play
        }
    }
}

fn hits(mut events: MessageReader<HumanAnimationEvent>) {
    for event in events.read() {
        match &event.kind {
            HumanAnimationEventKind::Marker { marker, .. } if &**marker == "hit" => info!("{} strikes", event.actor),
            HumanAnimationEventKind::Cancelled { reason, .. } => info!("no hit: {reason:?}"),
            _ => {}
        }
    }
}
```

- `actions.play` waits for the next tick. An action whose clip is not ready is refused with `Cancelled`, reason `NotReady`.
- Each play ends with exactly one `Completed` or `Cancelled`. After an interrupt no marker comes.
- Read the messages in `Update`, or in `PostUpdate` after `HumanGameSet::Actions` for those of the same frame. A system in
  `FixedUpdate` can miss some.
- A change of the set prepares its clips again, so list all actions once, when the actor is spawned.

## Footsteps

`HumanAnimationEventKind::Contact(HumanFoot::Left)` and `Right` come when a foot lands in a walk or a run, with the
instance `HumanPlayInstance::LOCOMOTION`. They come for no jump and not while the actor stands.

## Time

Each actor has a `HumanClock`. By default it follows `Time`. For a fixed step give the actor `HumanClock::manual()` and
advance it yourself. The derived motion, the clips, the actions, the hair and the cloth all follow this clock, so a paused
clock freezes them.

```rust
fn step(time: Res<Time>, mut clocks: Query<&mut HumanClock>) {
    for mut clock in &mut clocks {
        clock.advance(time.delta_secs()); // in FixedUpdate this is the fixed step
    }
}

fn install(app: &mut App) {
    app.add_systems(FixedUpdate, step);
}
```

## One clip without the game layer

For a statue, a cut scene or a crowd in the distance. `adapted_clip` fits a clip to this body and caches it. Call it when
the clip changes, never each frame:

```rust
fn sit(
    registry: Res<HumanPackageRegistry>,
    mut commands: Commands,
    mut ready: MessageReader<HumanReady>,
    mut people: Query<(&HumanInspection, &HumanSkeleton, Option<&mut HumanAnimation>)>,
) -> Result {
    let sit = "ual.core/animations/in_place/Sitting_Idle_Loop".parse()?;
    for event in ready.read() {
        let Ok((human, skeleton, playing)) = people.get_mut(event.entity) else { continue };
        let clip = registry.adapted_clip(human, &sit)?;
        match playing {
            Some(mut playing) => playing.set_clip(clip),
            // A recipe without a clip has no `HumanAnimation` yet.
            None => {
                if let Some(playing) = HumanAnimation::for_human(skeleton, human, clip) {
                    commands.entity(event.entity).insert((playing, HumanRootMotion::default()));
                }
            }
        }
    }
    Ok(())
}
```

## Root motion

`in_place` clips are the rule: the game moves the root. To let a clip move the actor, give the recipe
`"root_motion": "extract"` and apply the step once per frame:

```rust
fn follow_clip(mut actors: Query<(&HumanRootMotion, &mut Transform)>) {
    for (motion, mut root) in &mut actors {
        let turn = root.rotation;
        root.translation += turn * motion.step.translation;
        root.rotation = (turn * motion.step.rotation).normalize();
    }
}
```

`delta` is the whole way since the start: apply it to a stored origin, and never add it up. The game layer always gives the
identity. After a move of your own call `HumanAnimation::reset_root_motion`.

## Items

`HumanSocket::right_hand`, `left_hand`, `at_role(actor, JointRole::Head, grip)` or `new(actor, "spine_03", grip)`. The item is an
entity of the game with any parent. The plugin writes its `Transform` each frame: change `grip` to move it in the hand.
Until the human is ready the item is `Unbound`; hide it while `socket.joint()` is `None`. `socket.missing()` tells why.

Roles: `Head`, `Chest`, `Pelvis`, `LeftShoulder`, `RightShoulder`, `LeftHand`, `RightHand`, `LeftFoot`, `RightFoot`.

## Corrections, IK and ragdolls

In `PostUpdate` the pose is made in this order: the game layer, `HumanPlaybackSet::Animation`, `Face`, `Corrections`, `Ik`,
`Helpers`, `Sockets`, then Bevy propagates the transforms. Put your systems into `Corrections` or `Ik`:

```rust
fn lean(actors: Query<&HumanJointRoles>, mut joints: Query<&mut Transform>) {
    for roles in &actors {
        if let Some(mut chest) = roles.get(JointRole::Chest).and_then(|joint| joints.get_mut(joint).ok()) {
            chest.rotate_local_x(0.15); // the clips write the joint again each frame, so this never adds up
        }
    }
}

fn install_lean(app: &mut App) {
    app.add_systems(PostUpdate, lean.in_set(HumanPlaybackSet::Corrections));
}
```

- Read joints there with `TransformHelper`. The `GlobalTransform` of this frame does not exist yet.
- `bevy_human::human_core::reach::reach` brings one palm to a point of the world.
- For an animation graph of your own or a ragdoll insert `HumanHostPose` on the root and write the 65 canonical joints yourself, before
  `HumanPlaybackSet::Sockets`. Remove it to give the pose back.

## Eyes and faces

`HumanFaceMotion` on the root makes a human blink and look at a point of the world. A face that never blinks looks dead.

```rust
fn wake(mut commands: Commands, humans: Query<Entity, Added<HumanActive>>) {
    for human in &humans {
        commands.entity(human).insert(HumanFaceMotion { seed: Some(7), ..default() });
    }
}

fn look_at_camera(camera: Single<&GlobalTransform, With<Camera3d>>, mut faces: Query<&mut HumanFaceMotion>) {
    for mut face in &mut faces {
        face.target = Some(camera.translation());
    }
}
```

An expression changes through the values of `HumanFacialPose`, which the root has when its recipe has an expression or facial
units, or when it has `HumanFaceMotion`. `changing_face` moves the parts of a face one after another, as on a person:

```rust
use bevy_human::human_core::animation::changing_face;
use std::collections::BTreeMap;

fn surprise(time: Res<Time>, mut faces: Query<&mut HumanFacialPose>, mut share: Local<f32>) {
    let from = BTreeMap::new();
    let to = BTreeMap::from([
        ("LeftInnerBrowUp".to_owned(), 0.8),
        ("RightInnerBrowUp".to_owned(), 0.8),
        ("JawDrop".to_owned(), 0.35),
    ]);
    *share = (*share + time.delta_secs() / 0.5).min(1.0); // half a second
    for mut face in &mut faces {
        face.layer.set_values(changing_face(&from, &to, *share));
    }
}
```

The [table of the units](https://github.com/jCzachor6/bevy-human/blob/main/docs/poses-and-animation.md#face-units) tells what each one does.

## Two people in one clip

`human.motion` has a dance: `Couple_Dance_Loop` for him and `Couple_Dance_F_Loop` for her. Give both the same `Transform`, let their
recipes play these clips, and name the partner. The arms of both then reach until their hands meet, on any two bodies. One of them is ready first and starts
alone, so the other one joins at the time of the partner. The roots stay in their place: keep a circle with a radius of 2 m free around it.

```rust
use bevy_human::HumanPartner;

fn dance(mut commands: Commands, assets: Res<AssetServer>) {
    let place = Transform::from_xyz(0.0, 0.0, -3.0);
    let man = commands.spawn((HumanRequest::from_asset(assets.load("humans/he.human.json")), place)).id();
    commands.spawn((HumanRequest::from_asset(assets.load("humans/she.human.json")), place, HumanPartner(man)));
}

fn join_in_time(mut ready: MessageReader<HumanReady>, pairs: Query<(Entity, &HumanPartner)>, mut dancers: Query<&mut HumanAnimation>) {
    for HumanReady { entity: late, .. } in ready.read() {
        let pair = pairs.iter().find(|(own, partner)| own == late || partner.0 == *late);
        let Some((own, partner)) = pair else { continue };
        let other = if own == *late { partner.0 } else { own };
        if let Ok([mut late, other]) = dancers.get_many_mut([*late, other]) {
            late.seek(other.playback.time);
        }
    }
}
```

## Teleports

Insert `HumanSimulationReset` on the root together with the new `Transform`: hair and cloth start again from the pose and do not fly
across the level. A jump of more than 1 m or 75 degrees in one frame does the same by itself.

## Which clips there are

`human_tool catalog --package assets/packs/ual.core/desktop-ual1-v3/manifest.human.pack.json` prints all of them. The names go into
`ual.core/animations/in_place/<name>` or `ual.core/animations/root_motion/<name>`.

| For | Clips of `ual.core` |
| --- | --- |
| Moving | `Walk_Loop`, `Walk_Formal_Loop`, `Jog_Fwd_Loop`, `Sprint_Loop`, `Crouch_Fwd_Loop`, `Crawl_Fwd_Loop`, `Swim_Fwd_Loop`, `Climb_Up_Loop`, `Roll`, `Dodge_Left`, `Dodge_Right` |
| Fighting | `Sword_Idle`, `Sword_Attack`, `Sword_Attack_Standing`, `Punch_Jab`, `Punch_Cross`, `Kick`, `Hit_Chest`, `Hit_Head`, `Death01`, `Death02`, `Pistol_Shoot`, `Spell_Simple_Shoot` |
| Living | `Sitting_Idle_Loop`, `Sitting_Talking_Loop`, `GroundSit_Idle_Loop`, `Idle_Talking_Loop`, `Counter_Idle_Loop`, `Drink`, `Interact`, `PickUp_Table`, `Fixing_Kneeling`, `Push_Loop`, `Driving_Loop`, `Dance_Loop` |

`human.motion` has `Stand_Relaxed`, `Stand_Shift`, `Stand_Belt`, `Stand_Crossed`, `Listen`, `Talk` and `Couple_Dance`, as
`human.motion/animations/in_place/<name>_Loop` for a man and `<name>_F_Loop` for a woman. Prefer them to `Idle_Loop` of `ual.core`,
which tips the head down, so a face looks up from under its lids.

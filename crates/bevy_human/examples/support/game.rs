//! Shared game code of the examples: one motion and equipment path for the player and the NPC.
//!
//! Each actor is a root with a request, a [`HumanCharacter`], a motion set and an action set.
//! The controllers only write an [`Intent`]; [`drive`] turns it into the host motion and moves
//! the root. Items go into the right hand through a [`HumanSocket`] with the role of the joint,
//! so no code here names a joint or an entity of the generated body.
//!
//! The headless probe of `minimal_host` and of the `game_example` test is in `probe.rs`.
use bevy::prelude::*;
use bevy_human::human_core::AssetId;
use bevy_human::prelude::*;

pub const WALK_SPEED: f32 = 1.4;
pub const RUN_SPEED: f32 = 4.5;
pub const JUMP_SPEED: f32 = 4.0;
pub const GRAVITY: f32 = 9.81;
pub const TURN_RATE: f32 = 8.0; // radians per second

const TUNIC: &str = "human.wardrobe/clothes/tunic";
const TROUSERS: &str = "human.wardrobe/materials/trousers";

/// What a controller wants this frame. Both the keyboard and the NPC script produce it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Intent {
    /// Planar direction in world space (x, z). Length 0 = stand.
    pub direction: Vec2,
    pub run: bool,
    pub jump: bool,
}

/// The actor that the keyboard controls.
#[derive(Component, Debug, Default)]
pub struct PlayerControl;

/// An actor that follows a script.
#[derive(Component, Debug, Default)]
pub struct NpcControl {
    pub time: f32,
}

/// The intent of a controller, written by the keyboard or the script, read by `drive`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Controlled {
    pub intent: Intent,
}

/// Vertical state that the game keeps for its own jump.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Kinematics {
    pub vertical: f32,
}

/// The recipe that the actor currently wears. The outfit change edits this copy.
#[derive(Component, Debug, Clone)]
pub struct Outfit {
    pub recipe: HumanRecipe,
}

/// The same motion code for every actor: turns an intent into `HumanMotion` and moves the root.
pub fn drive(
    intent: Intent,
    motion: &mut HumanMotion,
    transform: &mut Transform,
    kinematics: &mut Kinematics,
    dt: f32,
) {
    let speed = if intent.run { RUN_SPEED } else { WALK_SPEED };
    let planar = if intent.direction.length() < 0.01 {
        Vec2::ZERO
    } else {
        intent.direction.normalize_or_zero() * speed
    };
    let (vx, vz) = (planar.x, planar.y);
    if intent.jump && transform.translation.y <= 0.0 && kinematics.vertical <= 0.0 {
        kinematics.vertical = JUMP_SPEED;
    }
    transform.translation += Vec3::new(vx, kinematics.vertical, vz) * dt;
    kinematics.vertical -= GRAVITY * dt;
    if transform.translation.y <= 0.0 {
        transform.translation.y = 0.0;
        kinematics.vertical = 0.0;
    }
    if planar != Vec2::ZERO {
        let target = Quat::from_rotation_y(vx.atan2(vz));
        transform.rotation = transform.rotation.slerp(target, (TURN_RATE * dt).min(1.0));
    }
    motion.velocity = Vec3::new(vx, kinematics.vertical, vz);
    motion.grounded = transform.translation.y <= 0.0 && kinematics.vertical <= 0.0;
    motion.facing = HumanFacing::Root;
}

/// The intent of the script of an NPC: a walk on a circle, a run, a stand and a jump, over
/// 16 seconds in a loop.
pub fn npc_intent(npc: &mut NpcControl, dt: f32) -> Intent {
    npc.time += dt;
    let t = npc.time % 16.0;
    let tangent = Vec2::new((npc.time * 0.4).cos(), -(npc.time * 0.4).sin());
    if t < 6.0 {
        Intent {
            direction: tangent,
            ..default()
        }
    } else if t < 10.0 {
        Intent {
            direction: tangent,
            run: true,
            jump: false,
        }
    } else if t < 12.0 {
        Intent::default()
    } else {
        Intent {
            direction: tangent,
            run: false,
            jump: (14.0..14.05).contains(&t),
        }
    }
}

/// Keep the player input under host control in both the scene and the headless probe.
pub fn steer_npcs(mut actors: Query<(&mut Controlled, &mut NpcControl)>, time: Res<Time>) {
    for (mut controlled, mut npc) in &mut actors {
        controlled.intent = npc_intent(&mut npc, time.delta_secs());
    }
}

/// Moves every actor with [`drive`], the player and the NPC alike.
pub fn move_actors(
    mut actors: Query<(
        &Controlled,
        &mut HumanMotion,
        &mut Transform,
        &mut Kinematics,
    )>,
    time: Res<Time>,
) {
    let dt = time.delta_secs();
    for (controlled, mut motion, mut transform, mut kinematics) in &mut actors {
        drive(
            controlled.intent,
            &mut motion,
            &mut transform,
            &mut kinematics,
            dt,
        );
    }
}

/// Gives the control of the player to `npc` and the control of the NPC to `player`. The
/// caller finds the player again with `With<PlayerControl>`.
pub fn swap_controllers(commands: &mut Commands, player: Entity, npc: Entity) {
    commands
        .entity(player)
        .remove::<PlayerControl>()
        .insert((NpcControl::default(), HumanCharacter::npc()));
    commands
        .entity(npc)
        .remove::<NpcControl>()
        .insert((PlayerControl, HumanCharacter::player()));
}

/// The place of an item in the right hand, in the space of the hand joint.
pub fn grip() -> Transform {
    Transform::from_xyz(0.0, 0.08, 0.0)
}

/// Spawns an item in the right hand of `actor` and returns it.
pub fn equip(commands: &mut Commands, actor: Entity) -> Entity {
    commands
        .spawn((
            Name::new("prop"),
            HumanSocket::right_hand(actor, grip()),
            Transform::default(),
        ))
        .id()
}

/// Removes an item that [`equip`] made.
#[allow(dead_code, reason = "only view_human calls it, the probe does not")]
pub fn unequip(commands: &mut Commands, prop: Entity) {
    commands.entity(prop).despawn();
}

/// The next outfit of `recipe`: the tunic is worn, then tinted with the trousers' material,
/// then taken off, and then worn again. `None` if the recipe has no tunic.
pub fn next_outfit(recipe: &HumanRecipe) -> Option<HumanRecipe> {
    let mut next = recipe.clone();
    let tunic = next
        .attachments
        .iter_mut()
        .find(|attachment| attachment.asset.as_str() == TUNIC)?;
    if !tunic.enabled {
        tunic.enabled = true;
        tunic.material = None;
    } else if tunic.material.is_none() {
        tunic.material = Some(AssetId::new(TROUSERS).ok()?);
    } else {
        tunic.enabled = false;
        tunic.material = None;
    }
    Some(next)
}

/// Changes the outfit of `actor` to the next one. Returns false if the recipe has no tunic.
pub fn change_outfit(commands: &mut Commands, actor: Entity, outfit: &mut Outfit) -> bool {
    match next_outfit(&outfit.recipe) {
        Some(next) => {
            outfit.recipe = next;
            commands
                .entity(actor)
                .insert(HumanRequest::from_recipe(outfit.recipe.clone()));
            true
        }
        None => false,
    }
}

/// Plays the sword attack of the action set of the actor.
#[allow(dead_code, reason = "only view_human calls it, the probe does not")]
pub fn attack(actions: &mut HumanActions) -> HumanPlayInstance {
    actions.play("sword_attack")
}

/// Spawns a game actor: the player under the keyboard or the NPC of the script. Both get the
/// same components, and only the control and the preset differ.
pub fn spawn_actor(
    commands: &mut Commands,
    recipe: &HumanRecipe,
    at: Vec3,
    player: bool,
) -> Entity {
    let character = if player {
        HumanCharacter::player()
    } else {
        HumanCharacter::npc()
    };
    let actor = commands
        .spawn((
            HumanRequest::from_recipe(recipe.clone()),
            character,
            HumanMotionSet::people(),
            HumanActionSet::ual(),
            Transform::from_translation(at),
            Controlled::default(),
            Kinematics::default(),
            Outfit {
                recipe: recipe.clone(),
            },
        ))
        .id();
    if player {
        commands.entity(actor).insert(PlayerControl);
    } else {
        commands.entity(actor).insert(NpcControl::default());
    }
    actor
}

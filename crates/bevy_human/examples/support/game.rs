//! Shared game code of the examples: one motion and equipment path for the player and the NPC.
//!
//! Each actor is a root with a request, a [`HumanCharacter`], a motion set and an action set.
//! The controllers only write an [`Intent`]; [`drive`] turns it into the host motion and moves
//! the root. Items go into the right hand through a [`HumanSocket`] with the role of the joint,
//! so no code here names a joint or an entity of the generated body.
#![allow(dead_code)]
use bevy::{ecs::world::CommandQueue, prelude::*, time::TimeUpdateStrategy};
use bevy_human::human_core::AssetId;
use bevy_human::human_core::recipe::Skinning;
use bevy_human::prelude::*;
use std::{
    path::Path,
    time::{Duration, Instant},
};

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

/// The intent of the keyboard: W, S, A and D or the arrows move, Shift runs and Space jumps.
pub fn keyboard_intent(keys: &ButtonInput<KeyCode>) -> Intent {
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
    Intent {
        direction,
        run: keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight),
        jump: keys.just_pressed(KeyCode::Space),
    }
}

/// Writes the intent of each controlled actor. A player without keys keeps the intent that
/// the host or a probe gave it.
pub fn steer(
    mut actors: Query<(&mut Controlled, Option<&mut NpcControl>, Has<PlayerControl>)>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
) {
    let dt = time.delta_secs();
    for (mut controlled, npc, is_player) in &mut actors {
        if let Some(mut npc) = npc {
            controlled.intent = npc_intent(&mut npc, dt);
        } else if is_player && let Some(keys) = keys.as_deref() {
            controlled.intent = keyboard_intent(keys);
        }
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
            HumanMotionSet::ual(),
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

/// The state of one probe run, for the test and for `minimal_host`.
pub struct ProbeReport {
    pub player_ticks: u64,
    pub npc_ticks: u64,
    pub player_generation_before: u64,
    pub player_generation_after: u64,
    pub rig_change: HumanRigChange,
    pub props_on_hands: bool,
    pub npc_generation_unchanged: bool,
    pub largest_phase_jump: f32,
    /// After the swap of the controllers, each entity has the other control and kind.
    pub swapped: bool,
    /// Both actors are still driven by the game layer at the end.
    pub driven_after_swap: bool,
    /// The ticks that each actor advanced in the 60 frames after the swap.
    pub ticks_after_swap: (u64, u64),
    /// The largest phase step of either actor in those 60 frames.
    pub largest_phase_jump_after_swap: f32,
}

/// Runs the same motion and equipment path for a player and an NPC on a real package root:
/// the player walks, both hold an item, the player changes its outfit while it walks, the two
/// controllers swap, and the report says what happened. Returns an error text on a timeout or a failed build.
pub fn run_probe(package_root: &Path, recipe: HumanRecipe) -> Result<ProbeReport, String> {
    let registry = HumanPackageRegistry::from_package_root(package_root)
        .map_err(|error| format!("the packages did not load: {error}"))?;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
        HumanGamePlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )))
    .add_systems(Update, (steer, move_actors).chain());

    let (player, npc) = with_commands(app.world_mut(), |commands| {
        (
            spawn_actor(commands, &recipe, Vec3::new(-1.0, 0.0, 0.0), true),
            spawn_actor(commands, &recipe, Vec3::new(1.0, 0.0, 0.0), false),
        )
    });
    if let Some(mut controlled) = app.world_mut().get_mut::<Controlled>(player) {
        controlled.intent = Intent {
            direction: Vec2::Y,
            run: false,
            jump: false,
        };
    }

    let started = Instant::now();
    while !(is_driven(app.world(), player)? && is_driven(app.world(), npc)?) {
        app.update();
        check_time(started, "the motion sets of the actors")?;
        std::thread::sleep(Duration::from_millis(2));
    }

    let (player_prop, npc_prop) = with_commands(app.world_mut(), |commands| {
        (equip(commands, player), equip(commands, npc))
    });
    let player_ticks_start = clock_tick(app.world(), player);
    let npc_ticks_start = clock_tick(app.world(), npc);

    let mut measure = PhaseMeter::new(player);
    for _ in 0..60 {
        app.update();
        measure.frame(app.world());
    }

    let player_generation_before = generation(app.world(), player)?;
    let npc_generation_before = generation(app.world(), npc)?;
    let mut outfit = app
        .world()
        .get::<Outfit>(player)
        .ok_or("the player has no outfit")?
        .clone();
    let changed = with_commands(app.world_mut(), |commands| {
        change_outfit(commands, player, &mut outfit)
    });
    if !changed {
        return Err("the recipe of the player has no tunic".to_owned());
    }
    app.world_mut()
        .get_mut::<Outfit>(player)
        .ok_or("the player has no outfit")?
        .recipe = outfit.recipe;

    let started = Instant::now();
    while generation(app.world(), player)? == player_generation_before {
        app.update();
        measure.frame(app.world());
        if let Some(HumanBuildState::Failed(error)) = app.world().get::<HumanBuildState>(player) {
            return Err(format!("the outfit change failed: {error}"));
        }
        check_time(started, "the outfit change")?;
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..60 {
        app.update();
        measure.frame(app.world());
    }

    // The controllers swap while both actors walk: the player becomes the NPC and the reverse.
    {
        let mut commands = app.world_mut().commands();
        swap_controllers(&mut commands, player, npc);
    }
    app.world_mut().flush();
    let swapped = {
        let world = app.world();
        let kind = |actor| {
            world
                .get::<HumanCharacter>(actor)
                .map(|character| character.kind)
        };
        world.get::<PlayerControl>(player).is_none()
            && world.get::<NpcControl>(player).is_some()
            && kind(player) == Some(HumanCharacterKind::Npc)
            && world.get::<PlayerControl>(npc).is_some()
            && world.get::<NpcControl>(npc).is_none()
            && kind(npc) == Some(HumanCharacterKind::Player)
    };
    let swap_ticks_start = (
        clock_tick(app.world(), player),
        clock_tick(app.world(), npc),
    );
    let mut after_swap_player = PhaseMeter::new(player);
    let mut after_swap_npc = PhaseMeter::new(npc);
    for _ in 0..60 {
        app.update();
        after_swap_player.frame(app.world());
        after_swap_npc.frame(app.world());
    }

    let world = app.world();
    let driven_after_swap = world.get::<HumanGameDriven>(player).is_some()
        && world.get::<HumanGameDriven>(npc).is_some();
    let ticks_after_swap = (
        clock_tick(world, player) - swap_ticks_start.0,
        clock_tick(world, npc) - swap_ticks_start.1,
    );
    let player_generation_after = generation(world, player)?;
    let rig_change = world
        .get::<HumanActive>(player)
        .ok_or("the player has no active human")?
        .rig_change;
    let props_on_hands =
        [(player, player_prop), (npc, npc_prop)]
            .into_iter()
            .all(|(actor, prop)| {
                let hand = world
                    .get::<HumanJointRoles>(actor)
                    .and_then(|roles| roles.get(JointRole::RightHand));
                let socket = world
                    .get::<HumanSocket>(prop)
                    .and_then(|socket| socket.joint());
                hand.is_some() && socket == hand
            });
    Ok(ProbeReport {
        player_ticks: clock_tick(world, player) - player_ticks_start,
        npc_ticks: clock_tick(world, npc) - npc_ticks_start,
        player_generation_before,
        player_generation_after,
        rig_change,
        props_on_hands,
        npc_generation_unchanged: generation(world, npc)? == npc_generation_before,
        largest_phase_jump: measure.largest,
        swapped,
        driven_after_swap,
        ticks_after_swap,
        largest_phase_jump_after_swap: after_swap_player.largest.max(after_swap_npc.largest),
    })
}

/// Runs `f` with a `Commands` of `world` and applies what it queued.
fn with_commands<T>(world: &mut World, f: impl FnOnce(&mut Commands) -> T) -> T {
    let mut queue = CommandQueue::default();
    let result = {
        let mut commands = Commands::new(&mut queue, world);
        f(&mut commands)
    };
    queue.apply(world);
    result
}

/// Whether the game layer drives the actor with the clips of its current skeleton.
fn is_driven(world: &World, actor: Entity) -> Result<bool, String> {
    if let Some(HumanBuildState::Failed(error)) = world.get::<HumanBuildState>(actor) {
        return Err(format!("the human failed to build: {error}"));
    }
    Ok(world
        .get::<HumanMotionClips>(actor)
        .is_some_and(HumanMotionClips::any_ready)
        && world.get::<HumanGameDriven>(actor).is_some())
}

fn generation(world: &World, actor: Entity) -> Result<u64, String> {
    world
        .get::<HumanActive>(actor)
        .map(|active| active.generation)
        .ok_or_else(|| "the actor has no active human".to_owned())
}

fn clock_tick(world: &World, actor: Entity) -> u64 {
    world.get::<HumanClock>(actor).map_or(0, HumanClock::tick)
}

fn check_time(started: Instant, what: &str) -> Result<(), String> {
    if started.elapsed() > Duration::from_secs(120) {
        Err(format!("timed out waiting for {what}"))
    } else {
        Ok(())
    }
}

/// Follows the phase of the player frame by frame and keeps the largest step, wrapped into
/// 0..0.5: a left foot and a right foot are half a cycle apart, so a step is never above half.
struct PhaseMeter {
    last: Option<f32>,
    largest: f32,
    player: Entity,
}

impl PhaseMeter {
    fn new(player: Entity) -> Self {
        Self {
            last: None,
            largest: 0.0,
            player,
        }
    }

    fn frame(&mut self, world: &World) {
        let Some(phase) = world.get::<HumanClock>(self.player).map(HumanClock::phase) else {
            return;
        };
        if let Some(last) = self.last {
            let step = (phase - last).rem_euclid(1.0);
            self.largest = self.largest.max(step.min(1.0 - step));
        }
        self.last = Some(phase);
    }
}

/// The skinning that the tests use to keep many updates cheap.
pub fn gpu4(mut recipe: HumanRecipe) -> HumanRecipe {
    if let Some(rig) = recipe.rig.as_mut() {
        rig.skinning = Skinning::Gpu4;
    }
    recipe
}

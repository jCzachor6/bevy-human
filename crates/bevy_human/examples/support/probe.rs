//! The headless probe of the game path, for `minimal_host` and the `game_example` test. It runs
//! the shared code of `game.rs` for a player and an NPC on a real package root.
use crate::game::{
    Controlled, Intent, NpcControl, Outfit, PlayerControl, change_outfit, equip, move_actors,
    spawn_actor, steer_npcs, swap_controllers,
};
use bevy::{ecs::world::CommandQueue, prelude::*, time::TimeUpdateStrategy};
use bevy_human::prelude::*;
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// The state of one probe run, for the test and for `minimal_host`.
pub struct ProbeReport {
    pub player_ticks: u64,
    pub npc_ticks: u64,
    #[allow(dead_code, reason = "only minimal_host reads it, the test does not")]
    pub player_generation_before: u64,
    #[allow(dead_code, reason = "only minimal_host reads it, the test does not")]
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
    .add_systems(Update, (steer_npcs, move_actors).chain());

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

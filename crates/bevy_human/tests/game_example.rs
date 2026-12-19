//! The playable reference scene: the shared game code of the examples. One test runs the
//! player and the NPC on the real hm08, wardrobe and UAL packages; the other two check the
//! motion math and the source of the examples without packages.
#[path = "../examples/support/game.rs"]
mod game;
#[path = "../examples/support/probe.rs"]
mod probe;

use bevy::prelude::{Transform, Vec2, Vec3};
use bevy_human::human_core::recipe::Skinning;
use bevy_human::{HumanFacing, HumanMotion, HumanRecipe, HumanRigChange};
use game::{Intent, Kinematics, NpcControl, drive, npc_intent};
use std::path::PathBuf;

const RECIPE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/humans/dressed-walk.human.json"
);
const TICK: f32 = 1.0 / 60.0;

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08, wardrobe and UAL packages"]
fn the_player_and_the_npc_share_one_motion_and_equipment_path() {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let recipe = HumanRecipe::from_json(&std::fs::read_to_string(RECIPE).unwrap())
        .expect("the recipe is valid")
        .into_recipe();
    let report = probe::run_probe(&root, gpu4(recipe))
        .unwrap_or_else(|error| panic!("the game probe failed: {error}"));

    assert!(report.props_on_hands, "a prop is not in the right hand");
    assert!(
        report.npc_generation_unchanged,
        "the outfit change rebuilt the NPC"
    );
    assert_eq!(report.rig_change, HumanRigChange::Compatible);
    assert!(
        report.largest_phase_jump < 0.2,
        "the walk phase jumped by {}",
        report.largest_phase_jump
    );
    assert!(report.player_ticks > 100, "the player ticked too little");
    assert!(report.npc_ticks > 100, "the NPC ticked too little");
    assert!(report.swapped, "the controllers did not swap");
    assert!(
        report.driven_after_swap,
        "an actor is not driven after the swap"
    );
    assert!(
        report.ticks_after_swap.0 >= 59 && report.ticks_after_swap.1 >= 59,
        "the clocks stopped after the swap: {:?}",
        report.ticks_after_swap
    );
    assert!(
        report.largest_phase_jump_after_swap < 0.2,
        "the walk phase jumped by {} after the swap",
        report.largest_phase_jump_after_swap
    );
}

/// The skinning that the probe test uses to keep many updates cheap.
fn gpu4(mut recipe: HumanRecipe) -> HumanRecipe {
    if let Some(rig) = recipe.rig.as_mut() {
        rig.skinning = Skinning::Gpu4;
    }
    recipe
}

/// Steps one actor with `drive` for `frames` frames and returns its transform.
fn walk(intent: Intent, frames: usize) -> (Transform, Kinematics, HumanMotion) {
    let mut transform = Transform::default();
    let mut kinematics = Kinematics::default();
    let mut motion = HumanMotion {
        velocity: Vec3::ZERO,
        grounded: true,
        facing: HumanFacing::Root,
    };
    for _ in 0..frames {
        drive(intent, &mut motion, &mut transform, &mut kinematics, TICK);
    }
    (transform, kinematics, motion)
}

#[test]
fn drive_moves_and_turns_both_kinds_of_actor_the_same_way() {
    let intent = Intent {
        direction: Vec2::new(1.0, 0.0),
        run: false,
        jump: false,
    };
    // The player and the NPC have the same code path, so the same intent gives the same state.
    let (player, player_kinematics, player_motion) = walk(intent, 60);
    let (npc, npc_kinematics, npc_motion) = walk(intent, 60);
    assert_eq!(player, npc, "the same intent gave different transforms");
    assert_eq!(player_kinematics.vertical, npc_kinematics.vertical);
    assert_eq!(player_motion, npc_motion);

    // One second of walking covers about 1.4 m, along x, and the root turns to face x.
    assert!(
        (player.translation.x - 1.4).abs() < 1e-3,
        "walked {} m in one second",
        player.translation.x
    );
    assert!(player.translation.z.abs() < 1e-6);
    assert!(
        (player.rotation * Vec3::Z).x > 0.99,
        "the root did not turn"
    );
    assert_eq!(player_motion.velocity, Vec3::new(1.4, 0.0, 0.0));
    assert!(player_motion.grounded);

    // A jump leaves the ground and lands. Two seconds after the jump, the actor is down.
    let mut transform = Transform::default();
    let mut kinematics = Kinematics::default();
    let mut motion = HumanMotion::default();
    let jump = Intent {
        jump: true,
        ..Intent::default()
    };
    let mut highest = 0.0_f32;
    for frame in 0..120 {
        let intent = if frame == 0 { jump } else { Intent::default() };
        drive(intent, &mut motion, &mut transform, &mut kinematics, TICK);
        highest = highest.max(transform.translation.y);
    }
    assert!(highest > 0.5, "the jump reached only {highest} m");
    assert_eq!(transform.translation.y, 0.0, "the actor did not land");
    assert!(motion.grounded);
}

#[test]
fn npc_script_stands_between_ten_and_twelve_seconds() {
    for time in [10.0, 10.5, 11.9] {
        let mut npc = NpcControl { time };
        let intent = npc_intent(&mut npc, 0.0);
        assert_eq!(intent.direction, Vec2::ZERO, "the NPC moves at {time} s");
        assert!(!intent.run && !intent.jump);
    }
    let mut npc = NpcControl { time: 3.0 };
    let walking = npc_intent(&mut npc, 0.0);
    assert!(walking.direction.length() > 0.99 && !walking.run);
    let mut npc = NpcControl { time: 8.0 };
    assert!(npc_intent(&mut npc, 0.0).run);
}

/// Whether `word` occurs in `text` as a whole word, that is, not next to an ASCII letter, a digit
/// or an underscore.
fn contains_word(text: &str, word: &str) -> bool {
    let is_word_char = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
    })
}

#[test]
fn the_examples_never_read_generated_children_or_bone_indices() {
    let sources = [
        ("starter.rs", include_str!("../examples/starter.rs")),
        ("crowd.rs", include_str!("../examples/crowd.rs")),
        ("server.rs", include_str!("../examples/server.rs")),
        (
            "support/game.rs",
            include_str!("../examples/support/game.rs"),
        ),
        (
            "support/probe.rs",
            include_str!("../examples/support/probe.rs"),
        ),
        ("view_human.rs", include_str!("../examples/view_human.rs")),
        (
            "minimal_host.rs",
            include_str!("../examples/minimal_host.rs"),
        ),
    ];
    for (name, text) in sources {
        for word in ["HumanJoint", "HumanOwned", "Children"] {
            assert!(!contains_word(text, word), "{name} uses {word}");
        }
        assert!(!text.contains(".joints["), "{name} indexes the joints");
    }
}

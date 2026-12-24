//! A tall and a short human dance the clips of a couple. Their hands meet and their feet stand
//! still, in the world that a game sees.
use bevy::{asset::AssetPlugin, prelude::*, time::TimeUpdateStrategy};
use bevy_human::{
    HumanAnimation, HumanBuildState, HumanPackageRegistry, HumanPartner, HumanPlugin, HumanRecipe,
    HumanRequest, HumanSkeleton,
    human_core::{
        reach::{Grip, Side},
        rig::UAL1_JOINT_NAMES,
    },
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const FRAME: f32 = 1.0 / 60.0;

fn app() -> App {
    let root = PathBuf::from(
        std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"),
    );
    let registry = HumanPackageRegistry::from_manifests([
        root.join("human.core/hm08-v1/manifest.human.pack.json"),
        root.join("human.motion/people-v1/manifest.human.pack.json"),
        root.join("ual.core/desktop-ual1-v3/manifest.human.pack.json"),
    ])
    .unwrap();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::transform::TransformPlugin,
        AssetPlugin::default(),
        HumanPlugin,
    ))
    .insert_resource(registry)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        FRAME,
    )));
    app
}

/// A dancer with one of the ready bodies.
fn dancer(body: &str, clip: &str) -> HumanRequest {
    let recipe = include_str!("../../../assets/humans/ual-walk.human.json");
    let recipe = HumanRecipe::from_json(recipe).unwrap().into_recipe();
    let id = format!("human.motion/animations/in_place/{clip}");
    let motion =
        serde_json::json!({"pose": {"animation": {"asset": id}}, "rig": {"skinning": "gpu4"}});
    let recipe = recipe.with_fragment(body).unwrap().into_recipe();
    HumanRequest::from_recipe(
        recipe
            .with_fragment(&motion.to_string())
            .unwrap()
            .into_recipe(),
    )
}

fn joint(app: &App, human: Entity, name: &str) -> GlobalTransform {
    let index = UAL1_JOINT_NAMES.iter().position(|n| *n == name).unwrap();
    let skeleton = app.world().get::<HumanSkeleton>(human).unwrap();
    *app.world()
        .get::<GlobalTransform>(skeleton.joints[index])
        .unwrap()
}

/// The place where a hand holds: the skin of the palm, or the fingers.
fn hold_of(app: &App, human: Entity, side: Side, grip: Grip) -> Vec3 {
    let (end, sign) = match side {
        Side::Left => ("l", 1.0),
        Side::Right => ("r", -1.0),
    };
    let hand = joint(app, human, &format!("hand_{end}"));
    let knuckle = joint(app, human, &format!("middle_01_{end}")).translation();
    let way = knuckle - hand.translation();
    let part = if grip == Grip::Palms { 0.80 } else { 1.35 };
    let out = hand.rotation() * Vec3::X * sign;
    hand.translation() + way * part + out * 0.016 * way.length() / 0.10
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_tall_man_and_a_short_woman_dance_hand_in_hand() {
    let mut app = app();
    // The couple stands somewhere and faces somewhere.
    let place = Transform::from_xyz(3.0, 0.4, -2.0).with_rotation(Quat::from_rotation_y(0.7));
    let man = include_str!("../../../assets/humans/bodies/strong-man.json");
    let woman = include_str!("../../../assets/humans/bodies/old-woman.json");
    let man = app
        .world_mut()
        .spawn((dancer(man, "Couple_Dance_Loop"), place))
        .id();
    let woman = app
        .world_mut()
        .spawn((
            dancer(woman, "Couple_Dance_F_Loop"),
            place,
            HumanPartner(man),
        ))
        .id();
    let pair = [man, woman];
    let started = Instant::now();
    while !pair.iter().all(|human| {
        matches!(
            app.world().get::<HumanBuildState>(*human),
            Some(HumanBuildState::Ready)
        )
    }) {
        app.update();
        assert!(started.elapsed() < Duration::from_secs(120), "no dancers");
        std::thread::sleep(Duration::from_millis(2));
    }
    for human in pair {
        let mut animation = app.world_mut().get_mut::<HumanAnimation>(human).unwrap();
        animation.seek(0.0);
    }
    let clip = app.world().get::<HumanAnimation>(man).unwrap().clip.clone();
    assert!(clip.holds.len() >= 8 && clip.duration > 20.0);
    let mut worst = (0.0f32, 0.0f32);
    let mut firm = 0;
    // The place where each sole came down, and the furthest that one slides.
    let mut down = [[None::<Vec3>; 2]; 2];
    let mut slides = 0.0f32;
    for _ in 0..(clip.duration / FRAME) as usize {
        app.update();
        let time = app
            .world()
            .get::<HumanAnimation>(man)
            .unwrap()
            .playback
            .time;
        for hold in &clip.holds {
            if hold.weight(time, Some(clip.duration)) < 1.0 {
                continue;
            }
            let [a, b] = [(man, hold.own), (woman, hold.other)]
                .map(|(human, side)| hold_of(&app, human, side, hold.grip));
            firm += 1;
            if a.distance(b) > worst.0 {
                worst = (a.distance(b), time);
            }
        }
        for (human, down) in pair.iter().zip(&mut down) {
            for (end, down) in ["l", "r"].iter().zip(down) {
                let foot = joint(&app, *human, &format!("foot_{end}"));
                let ball = joint(&app, *human, &format!("ball_{end}"));
                let skeleton = app.world().get::<HumanSkeleton>(*human).unwrap();
                let index = |name: String| UAL1_JOINT_NAMES.iter().position(|n| *n == name);
                let rest = |name: String| skeleton.inverse_binds[index(name).unwrap()].inverse();
                let [rest_foot, rest_ball] =
                    ["foot", "ball"].map(|name| rest(format!("{name}_{end}")));
                // The sole below the ball turns with the foot.
                let sole = rest_foot
                    .inverse()
                    .transform_point3(rest_ball.w_axis.truncate().with_y(0.0));
                let sole = foot.transform_point(sole);
                if sole.y - place.translation.y < 0.004 {
                    let from = *down.get_or_insert(sole);
                    slides = slides.max((sole - from).with_y(0.0).length());
                } else {
                    *down = None;
                }
                assert!(
                    sole.y - place.translation.y > -0.01,
                    "a foot in the ground at {time}: {sole} {ball:?}"
                );
            }
        }
    }
    println!(
        "hands: {:.1} mm apart at most, at {:.2} s, in {firm} frames of holds; soles slide {:.1} mm at most",
        worst.0 * 1000.0,
        worst.1,
        slides * 1000.0
    );
    assert!(firm > 900, "{firm}");
    assert!(
        worst.0 < 0.005,
        "hands {} m apart at {} s",
        worst.0,
        worst.1
    );
    assert!(slides < 0.005, "a planted sole slides {slides} m");
}

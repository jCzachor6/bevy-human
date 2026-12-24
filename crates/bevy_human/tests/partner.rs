//! Two couples dance the clips for two: a tall man with a short woman, and two people of the cast. Their
//! hands meet, their feet stand still, no limb snaps and no arm goes through a head, in the world that a game
//! sees.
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

/// The bodies of a couple, and the radius of a head with its hair in meters.
struct Couple<'a> {
    man: &'a str,
    woman: &'a str,
    hair: f32,
}

/// The body of a recipe, without its clothes and its face.
fn body(recipe: &str) -> String {
    let recipe: serde_json::Value = serde_json::from_str(recipe).unwrap();
    serde_json::json!({"body": recipe["body"], "modifiers": recipe["modifiers"]}).to_string()
}

/// The least room in meters between an arm of the couple and a head. A head with its hair is a ball, a
/// forearm in a wide sleeve is 14 cm thick, a hand 8 cm, and the upper arm above the elbow 9 cm.
fn nearest(app: &App, pair: [Entity; 2], hair: f32) -> (f32, String) {
    let names = ["man", "woman"];
    let heads = pair.map(|human| {
        // The middle of a head lies over the joint and a little before it, in the rest pose.
        let index = UAL1_JOINT_NAMES.iter().position(|n| *n == "Head").unwrap();
        let skeleton = app.world().get::<HumanSkeleton>(human).unwrap();
        let rest = skeleton.inverse_binds[index].inverse();
        let middle = rest.w_axis.truncate() + Vec3::new(0.0, 0.045, 0.015);
        joint(app, human, "Head").transform_point(rest.inverse().transform_point3(middle))
    });
    let mut least = (f32::MAX, String::new());
    for (human, who) in pair.into_iter().zip(names) {
        for side in ["l", "r"] {
            let at = |name: &str| joint(app, human, &format!("{name}_{side}")).translation();
            let [shoulder, elbow, wrist, knuckle] =
                ["upperarm", "lowerarm", "hand", "middle_01"].map(at);
            for (part, from, to, radius) in [
                ("upper arm", shoulder.lerp(elbow, 0.67), elbow, 0.045),
                ("forearm", elbow, wrist, 0.07),
                ("hand", wrist, wrist.lerp(knuckle, 1.6), 0.04),
            ] {
                for (head, whose) in heads.into_iter().zip(names) {
                    let along = to - from;
                    let share = (head - from).dot(along) / along.length_squared();
                    let place = from + along * share.clamp(0.0, 1.0);
                    let room = place.distance(head) - hair - radius;
                    if room < least.0 {
                        least = (
                            room,
                            format!("{part} {side} of the {who}, head of the {whose}"),
                        );
                    }
                }
            }
        }
    }
    least
}

/// The elbows and the knees of a couple.
fn bends(app: &App, pair: [Entity; 2]) -> [Vec3; 8] {
    let names = ["lowerarm_l", "lowerarm_r", "calf_l", "calf_r"];
    std::array::from_fn(|i| joint(app, pair[i / 4], names[i % 4]).translation())
}

/// Dance the whole clip once, and over the point where it starts again.
fn dance(couple: Couple) {
    let mut app = app();
    // The couple stands somewhere and faces somewhere.
    let place = Transform::from_xyz(3.0, 0.4, -2.0).with_rotation(Quat::from_rotation_y(0.7));
    let man = app
        .world_mut()
        .spawn((dancer(couple.man, "Couple_Dance_Loop"), place))
        .id();
    let woman = app
        .world_mut()
        .spawn((
            dancer(couple.woman, "Couple_Dance_F_Loop"),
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
    let mut room = (f32::MAX, String::new());
    let mut limbs = Vec::new();
    for _ in 0..(clip.duration / FRAME) as usize + 6 {
        app.update();
        limbs.push(bends(&app, pair));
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
        let near = nearest(&app, pair, couple.hair);
        if near.0 < room.0 {
            room = (near.0, format!("{} at {time:.2} s", near.1));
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
    // The way of a joint in one frame against the middle of the ways before and after it. A limb that comes to
    // its full length at once, or a loop that does not close, breaks that pace.
    let breaks = limbs.windows(4).flat_map(|at| {
        (0..8).map(|i| {
            let way = |k: usize| at[k + 1][i] - at[k][i];
            (way(1) - (way(0) + way(2)) * 0.5).length()
        })
    });
    let snap = breaks.fold(0.0f32, f32::max);
    println!(
        "hands: {:.1} mm apart at most, at {:.2} s, in {firm} frames of holds; soles slide {:.1} mm at most; \
         limbs break their pace by {:.1} mm at most; {:.0} mm between {}",
        worst.0 * 1000.0,
        worst.1,
        slides * 1000.0,
        snap * 1000.0,
        room.0 * 1000.0,
        room.1,
    );
    assert!(firm > 900, "{firm}");
    assert!(
        worst.0 < 0.005,
        "hands {} m apart at {} s",
        worst.0,
        worst.1
    );
    assert!(slides < 0.005, "a planted sole slides {slides} m");
    assert!(snap < 0.02, "a limb snaps by {snap} m");
    assert!(room.0 > 0.0, "{} m deep: {}", -room.0, room.1);
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn a_tall_man_and_a_short_woman_dance_hand_in_hand() {
    dance(Couple {
        man: include_str!("../../../assets/humans/bodies/strong-man.json"),
        woman: include_str!("../../../assets/humans/bodies/old-woman.json"),
        // Short hair, and tied hair.
        hair: 0.13,
    });
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with the real hm08 and UAL packages"]
fn two_people_of_the_cast_dance_and_no_arm_goes_through_a_head() {
    dance(Couple {
        man: &body(include_str!("../../../assets/humans/cast/jiro.human.json")),
        woman: &body(include_str!("../../../assets/humans/cast/amara.human.json")),
        // Her curls stand off by five centimeters.
        hair: 0.16,
    });
}

//! The soft parts of a body follow its movement a little late, and settle.
//!
//! The joint of each part ([`SoftJoint`]) hangs on a damped spring under the joint that carries the
//! part. Two things pull at it: the acceleration of the body, and gravity when the body leans. The
//! model has its shape while it stands upright, so gravity does nothing there.
//!
//! The spring has an exact solution while the joint above moves in a straight line, which it does
//! between two frames. So the frame rate hardly changes the result, and a long frame is stable.
//!
//! The hips of a run move up and down by a hand. A swing that a run or a landing makes too wide is
//! scaled as a whole, so it stays a swing: a cut at the limit would let the part jump from one end
//! to the other.
use crate::{
    HumanAnimation, HumanClock, HumanGameDriven, HumanJoint, HumanSkeleton,
    lod::pose::Display,
    simulation::{EpochSystems, Seen, SimulationEpoch, one_scale},
    skin::VisibilitySupport,
};
use bevy::{
    math::{Affine3A, Vec3A},
    prelude::*,
};
use human_core::{
    profile::hm08::soft::{SoftJoint, SoftPart, softness},
    recipe::HumanRecipe,
    rig::FittedRig,
};
use std::f32::consts::TAU;

/// The systems that move the soft joints, after the transforms propagate. All that reads the skin
/// of this frame runs later.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct JellySystems;

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        swing_parts
            .in_set(JellySystems)
            .after(EpochSystems)
            .before(crate::skin::prepare_bounds)
            .before(crate::HumanPlaybackSet::Skinning),
    );
}

/// Lets the soft parts of a human follow its movement a little late: the belly, the chest, the
/// seat, the thighs, the upper arms, the cheeks and the flesh under the chin. How far they go comes
/// from the body of the recipe: a heavy human has more of it, and a lean one nearly nothing.
///
/// A recipe puts it on the root with the strength of `physics.jelly`. Insert it yourself to choose
/// another one, and remove it to keep the parts on their bones. It works for an adult at the detail
/// level L0 while the human is visible, and it costs no GPU time.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(SimulationEpoch)]
pub struct HumanJelly {
    /// 1 is natural, and 0 is none.
    pub strength: f32,
}

impl Default for HumanJelly {
    fn default() -> Self {
        Self { strength: 1.0 }
    }
}

/// How a kind of part swings: its swings in a second, its damping as a share of the critical one, and
/// the widest swing in millimeters on the softest body.
struct Swing {
    rate: f32,
    damping: f32,
    limit: f32,
}

const fn swing(rate: f32, damping: f32, limit: f32) -> Swing {
    Swing {
        rate,
        damping,
        limit,
    }
}

const fn swing_of(part: SoftPart) -> Swing {
    match part {
        SoftPart::Belly => swing(3.4, 0.32, 18.0),
        SoftPart::Chest => swing(3.8, 0.34, 12.0),
        SoftPart::Seat => swing(4.4, 0.34, 10.0),
        SoftPart::Thigh => swing(5.2, 0.38, 7.0),
        SoftPart::UpperArm => swing(4.8, 0.34, 7.5),
        SoftPart::Cheek => swing(6.5, 0.38, 2.5),
        SoftPart::Chin => swing(5.5, 0.38, 4.0),
    }
}

/// Meters per second, squared.
const GRAVITY: f32 = 9.81;
/// The greatest change of speed in one frame that is a movement. A greater one is a jump of the
/// pose, when the frame after it has the old speed again.
const ABRUPT: f32 = 6.0;
/// How long a wide swing makes the next ones smaller, in seconds. It is longer than the swing itself
/// fades, so a landing ends in ever smaller swings.
const MEMORY: f32 = 0.5;

/// The soft parts of one body, on its root.
#[derive(Component)]
pub(crate) struct SoftBody {
    parts: Vec<Part>,
    /// What the springs saw in the last frame. Without it they begin at rest.
    seen: Option<Seen>,
}

struct Part {
    joint: Entity,
    driver: Entity,
    /// The middle of the part in the frame of the joint above it.
    place: Vec3,
    /// The way down in that frame while the body stands.
    down: Vec3,
    swing: Swing,
    /// The share of the swing that this body shows.
    soft: f32,
    state: State,
}

/// The spring of a part, in the space of the world and in the size of the model.
#[derive(Clone, Copy, Default)]
struct State {
    /// Where the part rests, and how fast this place moved in the last frame.
    rest: Vec3,
    speed: Option<Vec3>,
    /// The part from there, and its speed in relation to it.
    away: Vec3,
    going: Vec3,
    /// How wide it swung lately.
    reach: f32,
    /// The last change of speed was abrupt.
    abrupt: bool,
}

impl State {
    /// The place at which the part rests moves to `rest` in `delta` seconds. After a break the
    /// springs go on from where they are, and the way to the new place is no movement.
    fn step(&mut self, swing: &Swing, rest: Vec3, delta: f32, broken: bool) {
        if delta <= 0.0 {
            self.rest = rest;
            return;
        }
        let speed = (rest - self.rest) / delta;
        self.rest = rest;
        if broken {
            self.speed = None;
        } else if let Some(last) = self.speed {
            let change = speed - last;
            let abrupt = change.length() > ABRUPT;
            // Wait for the next frame: after a jump of the pose the old speed comes back.
            if !abrupt || self.abrupt {
                self.going -= change.clamp_length_max(ABRUPT);
                self.speed = Some(speed);
            }
            self.abrupt = abrupt && !self.abrupt;
        } else {
            self.speed = Some(speed);
        }
        let rate = TAU * swing.rate;
        let fade = swing.damping * rate;
        let turn = rate * (1.0 - swing.damping * swing.damping).sqrt();
        let (sin, cos) = (turn * delta).sin_cos();
        let left = (-fade * delta).exp();
        let push = (self.going + self.away * fade) / turn;
        let away = (self.away * cos + push * sin) * left;
        self.going =
            (self.going * cos - (self.going * fade + self.away * rate * rate) / turn * sin) * left;
        self.away = away;
        // The width of a free swing with this place and this speed.
        let width = away.length().hypot(self.going.length() / rate);
        self.reach = width.max(self.reach * (-delta / MEMORY).exp());
    }

    /// The way that the part shows on the softest body. Gravity has some room beside the swing.
    fn shown(&self, swing: &Swing, sag: Vec3) -> Vec3 {
        let limit = swing.limit * 1e-3;
        within(
            self.away / 1.0f32.hypot(self.reach / limit) + sag,
            1.5 * limit,
        )
    }

    fn settled(&self) -> bool {
        self.away.length_squared() < 1e-10 && self.going.length_squared() < 1e-8
    }
}

/// How far gravity moves a part whose way down at rest points to `down` now.
fn sag(swing: &Swing, down: Vec3) -> Vec3 {
    (Vec3::NEG_Y - down) * (GRAVITY / (TAU * swing.rate).powi(2))
}

/// A way that ends softly at a limit.
fn within(way: Vec3, limit: f32) -> Vec3 {
    way / 1.0f32.hypot(way.length() / limit)
}

/// Take the soft joints of a new build. The marker of the recipe follows it. That of a host stays.
pub(crate) fn install(
    world: &mut World,
    root: Entity,
    recipe: &HumanRecipe,
    rig: Option<&FittedRig>,
) {
    let parts = world
        .get::<HumanSkeleton>(root)
        .zip(rig)
        .map(|(skeleton, rig)| {
            let parts = rig.soft_joints().into_iter();
            let parts = parts.filter_map(|SoftJoint { part, joint }| {
                let driver = rig.bones[joint].parent? as usize;
                let soft = softness(recipe, part);
                let upright = rig.rest_globals[driver].to_scale_rotation_translation().1;
                (soft > 0.0).then(|| Part {
                    joint: skeleton.joints[joint],
                    driver: skeleton.joints[driver],
                    place: rig.bones[joint].rest_local.translation,
                    down: upright.inverse() * Vec3::NEG_Y,
                    swing: swing_of(part),
                    soft,
                    state: State::default(),
                })
            });
            parts.collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut root = world.entity_mut(root);
    let strength = recipe.physics.jelly.strength as f32;
    let wanted = strength > 0.0 && !parts.is_empty();
    if parts.is_empty() {
        root.remove::<SoftBody>();
    } else {
        root.insert(SoftBody { parts, seen: None });
    }
    if wanted && (root.contains::<FromRecipe>() || !root.contains::<HumanJelly>()) {
        root.insert((HumanJelly { strength }, FromRecipe));
    } else if !wanted && root.contains::<FromRecipe>() {
        root.remove::<(HumanJelly, FromRecipe)>();
    }
}

/// The recipe put the marker on the root. A marker of the host stays when the recipe changes.
#[derive(Component)]
struct FromRecipe;

type Root<'a> = (
    &'a GlobalTransform,
    &'a mut SoftBody,
    Option<&'a HumanJelly>,
    Option<&'a SimulationEpoch>,
    Option<&'a HumanAnimation>,
    Option<&'a HumanClock>,
    Has<HumanGameDriven>,
    Option<&'a Display>,
    Option<&'a InheritedVisibility>,
);

/// Move the soft joints of each human that has them. They have no children, so this writes their
/// place in the world after the transforms propagated.
fn swing_parts(
    time: Res<Time>,
    support: Res<VisibilitySupport>,
    mut roots: Query<Root, Without<HumanJoint>>,
    mut joints: Query<&mut GlobalTransform, With<HumanJoint>>,
) {
    for (transform, mut body, jelly, epoch, animation, clock, driven, display, visible) in
        &mut roots
    {
        let strength = jelly.map_or(0.0, |jelly| jelly.strength.clamp(0.0, 2.0));
        // Without the systems of Bevy for visibility nothing is hidden.
        let hidden = support.0 && visible.is_some_and(|v| !v.get())
            || display.is_some_and(Display::suspended);
        let runs = strength > 0.0 && !hidden && one_scale(transform);
        if !runs && body.seen.is_none() {
            continue;
        }
        let body = &mut *body;
        let delta = if animation.is_some_and(|a| a.playback.paused) {
            0.0
        } else if driven {
            clock.map_or(0.0, HumanClock::delta_secs)
        } else {
            time.delta_secs()
        };
        let seen = epoch.map(|epoch| Seen::new(epoch.with_jumps(), animation));
        let begins = body.seen.is_none();
        let broken = begins || !matches!((&body.seen, &seen), (Some(a), Some(b)) if a.same(b));
        body.seen = seen.filter(|_| runs);
        let size = transform.affine().matrix3.x_axis.length();
        for part in &mut body.parts {
            let Ok(above) = joints.get_mut(part.driver) else {
                continue;
            };
            let (moved, above) = (above.is_changed(), above.affine());
            if !runs {
                part.state = State::default();
                if let Ok(mut joint) = joints.get_mut(part.joint) {
                    *joint = (above * Affine3A::from_translation(part.place)).into();
                }
                continue;
            }
            if !moved && !broken && part.state.settled() {
                continue;
            }
            let down = Vec3::from(above.matrix3 * Vec3A::from(part.down)) / size;
            let sag = sag(&part.swing, down);
            let rest = above.transform_point3(part.place) / size + sag;
            if begins {
                part.state = State { rest, ..default() };
            }
            part.state.step(&part.swing, rest, delta, broken);
            let way = part.state.shown(&part.swing, sag) * (part.soft * strength * size);
            if let Ok(mut joint) = joints.get_mut(part.joint) {
                let place = above * Affine3A::from_translation(part.place);
                *joint = (Affine3A::from_translation(way) * place).into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BELLY: Swing = swing_of(SoftPart::Belly);

    /// Move the place of a part along a way for some seconds, and give the part at each tenth of one.
    fn follow(rate: f32, seconds: f32, way: impl Fn(f32) -> Vec3) -> Vec<Vec3> {
        let mut state = State {
            rest: way(0.0),
            ..default()
        };
        let delta = 1.0 / rate;
        let mut seen = Vec::new();
        for frame in 1..=(seconds * rate) as usize {
            let time = frame as f32 * delta;
            state.step(&BELLY, way(time), delta, false);
            if (time * 10.0).fract() < delta * 9.9 {
                seen.push(state.away);
            }
        }
        seen
    }

    #[test]
    fn a_part_comes_late_swings_and_settles() {
        // The body stops after a walk of a meter in a second.
        let away = follow(120.0, 4.0, |t| Vec3::X * t.min(1.0));
        let (walk, stop) = away.split_at(9);
        assert!(
            walk[8].length() < 1e-3,
            "a steady walk moves nothing: {}",
            walk[8]
        );
        let most = stop.iter().map(|p| p.x).fold(0.0, f32::max);
        let least = stop.iter().map(|p| p.x).fold(0.0, f32::min);
        assert!(most > 0.02 && least < -0.003, "{most} {least}");
        assert!(away.last().unwrap().length() < 1e-4);
    }

    #[test]
    fn the_frame_rate_does_not_change_the_swing() {
        // The pelvis of a walk: up and down twice in a second, and a little to the sides.
        let walk = |t: f32| {
            let turn = TAU * t;
            Vec3::new(0.02 * turn.sin(), 0.025 * (2.0 * turn).cos(), 1.4 * t)
        };
        let [slow, middle, fast] = [30.0, 60.0, 144.0].map(|rate| follow(rate, 3.0, walk));
        for ((a, b), c) in slow.iter().zip(&middle).zip(&fast).skip(5) {
            assert!(a.distance(*c) < 1.8e-3, "{a} {c}");
            assert!(b.distance(*c) < 0.8e-3, "{b} {c}");
        }
    }

    #[test]
    fn a_wide_swing_keeps_its_shape_and_a_landing_fades() {
        // The hips of a run: a bounce of 25 cm, twice in a second.
        let run = |t: f32| Vec3::Y * 0.125 * (2.1 * TAU * t).sin();
        let shown = |way: &dyn Fn(f32) -> Vec3, rate: f32| {
            let mut state = State {
                rest: way(0.0),
                ..default()
            };
            let frames = 1..(4.0 * rate) as usize;
            let frames = frames.map(|frame| {
                state.step(&BELLY, way(frame as f32 / rate), 1.0 / rate, false);
                state.shown(&BELLY, Vec3::ZERO).y * 1000.0
            });
            frames.collect::<Vec<_>>()
        };
        let swings = shown(&run, 120.0).split_off(240);
        let most = swings.iter().map(|y| y.abs()).fold(0.0, f32::max);
        assert!((10.0..BELLY.limit).contains(&most), "{most}");
        // A sine is above 80 percent of its height for 41 percent of the time, and a cut one for nearly
        // all of it.
        let high = swings.iter().filter(|y| y.abs() > 0.8 * most).count();
        let share = high as f32 / swings.len() as f32;
        assert!((0.3..0.65).contains(&share), "{share}");
        for (slow, fast) in shown(&run, 30.0)
            .iter()
            .zip(shown(&run, 120.0).iter().skip(3).step_by(4))
        {
            assert!((slow - fast).abs() < 2.0, "{slow} {fast}");
        }

        // A landing at 3 m/s: every turn of the part is much smaller than the last one.
        let fall = |t: f32| Vec3::Y * (1.0 - 3.0 * t).max(0.0);
        let ways = shown(&fall, 120.0);
        let turns = ways
            .windows(3)
            .filter(|w| (w[1] - w[0]) * (w[2] - w[1]) < 0.0);
        let turns = turns
            .map(|w| w[1].abs())
            .filter(|y| *y > 0.5)
            .collect::<Vec<_>>();
        assert!(turns[0] > 11.0 && turns.len() < 7, "{turns:?}");
        assert!(turns.windows(2).all(|w| w[1] < 0.75 * w[0]), "{turns:?}");
    }

    #[test]
    fn a_jump_of_the_pose_and_a_long_frame_throw_nothing_about() {
        let mut state = State::default();
        let mut most = 0.0f32;
        for frame in 1..200 {
            // The pose jumps by half a meter in one frame.
            let place = Vec3::Z * if frame < 50 { 0.0 } else { 0.5 };
            let delta = if frame == 120 { 0.7 } else { 1.0 / 60.0 };
            state.step(&BELLY, place, delta, false);
            most = most.max(state.away.length());
        }
        assert!(most < 1e-4, "{most}");
        // A hard landing stays one: the speed does not come back.
        let mut state = State::default();
        for frame in 1..=60 {
            let height = (1.0 - frame as f32 * 8.0 / 60.0).max(0.0);
            state.step(&BELLY, Vec3::Y * height, 1.0 / 60.0, false);
            most = most.max(state.away.length());
        }
        assert!(most > 0.05, "{most}");
    }

    #[test]
    fn a_part_sags_when_the_body_leans_and_stays_within_its_limit() {
        assert_eq!(sag(&BELLY, Vec3::NEG_Y), Vec3::ZERO);
        // On all fours the belly hangs down from the trunk.
        let way = sag(&BELLY, Vec3::Z);
        assert!(way.y < -0.01 && way.z < -0.01);
        for far in [0.001, 0.01, 0.1, 10.0] {
            let short = within(Vec3::X * far, 0.018);
            assert!(short.x < 0.018 && short.x > 0.69 * far.min(0.018));
        }
    }
}

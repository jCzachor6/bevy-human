//! Hands that reach a point, and two humans who hold hands.
//!
//! A clip is made for one body, and a dance for one couple. On other bodies the hands of the same
//! clips miss each other by a hand's breadth. Here the arms of a pose close that gap: a shoulder and
//! an elbow turn, the elbow keeps its axis, and the hand turns only as far as a grip needs it. A
//! hand that is already in its place stays there.
use crate::{
    Mat4, Quat, Vec3,
    animation::bend,
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS},
};

/// The left or the right side of a human.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// How two hands hold each other.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Grip {
    /// Palm on palm. The hands turn until the palms face each other.
    #[default]
    Palms,
    /// At the fingers. Each hand keeps its direction, and raised hands go straight over the head of the
    /// human who is under them. So this one can turn under the arm of the other.
    Fingers,
}

/// A time in which a hand of one human holds a hand of the partner.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Hold {
    /// The hand of the human who plays the clip, and the hand of the partner.
    pub own: Side,
    pub other: Side,
    pub grip: Grip,
    /// The hands are together from here to here, in seconds of the clip.
    pub from: f32,
    pub to: f32,
    /// They come together in this time before, and part in this time after it.
    pub fade: f32,
}

impl Hold {
    /// Whether the hold lies in a clip of this length.
    pub fn is_valid(&self, duration: f32) -> bool {
        (0.0..=self.to).contains(&self.from)
            && self.to <= duration + 1e-3
            && self.fade.is_finite()
            && self.fade >= 0.0
    }

    /// How firmly the hands hold each other at a time of a clip, from 0 to 1. A looping clip has a
    /// `length`: a hold at its end goes on at its start.
    pub fn weight(&self, time: f32, length: Option<f32>) -> f32 {
        let at = |time: f32| {
            let away = (self.from - time).max(time - self.to).max(0.0);
            let near = (1.0 - away / self.fade.max(1e-4)).clamp(0.0, 1.0);
            near * near * (3.0 - 2.0 * near)
        };
        match length {
            Some(length) => at(time).max(at(time - length)).max(at(time + length)),
            None => at(time),
        }
    }
}

/// The holds that count at a time of a clip, with their weights. A looping clip has a `length`. Two
/// holds of the same hands, such as those at the end and at the start of a loop, count once, with the
/// larger weight.
pub fn due(holds: &[Hold], time: f32, length: Option<f32>) -> Vec<(Hold, f32)> {
    let mut due: Vec<(Hold, f32)> = Vec::new();
    for hold in holds {
        let weight = hold.weight(time, length);
        if weight <= 0.0 {
            continue;
        }
        let hands = |hold: &Hold| (hold.own, hold.other, hold.grip);
        match due
            .iter_mut()
            .find(|(other, _)| hands(other) == hands(hold))
        {
            Some((_, most)) => *most = most.max(weight),
            None => due.push((*hold, weight)),
        }
    }
    due
}

/// The palm lies at this part of the way from the wrist to the knuckle of the middle finger, and its
/// skin this far before the bones, in meters of a hand of 10 cm from the wrist to that knuckle.
const PALM: f32 = 0.80;
/// The fingers hold at this part of that way.
const FINGERS: f32 = 1.35;
const SKIN: f32 = 0.016;
/// An arm gets no straighter than this part of its length, and over the last part before it, it gets straight
/// slowly: near the limit a short way of the hand is a long way of the elbow.
const STRETCH: f32 = 0.995;
const LAST: f32 = 0.065;
/// The least way from the joint of the head up to fingers over it, in meters: the crown is 0.16 above that
/// joint. Fingers count as over the head while they are less than this beside its middle.
const OVER: f32 = 0.30;
const BESIDE: f32 = 0.28;
/// Hands are raised when they are this high above the shoulders, in meters.
const RISE: f32 = 0.25;
/// The widest turn of a hand toward the other palm, as the tangent of half of the angle: 60 degrees.
const TURN: f32 = 0.58;
/// The length of the difference of the directions of two palms from which on it tells where they meet. It
/// is 2 for palms that face each other.
const CLEAR: f32 = 0.8;

fn joint(name: &str) -> usize {
    let is = |joint: &&str| *joint == name;
    UAL1_JOINT_NAMES
        .iter()
        .position(is)
        .expect("a canonical joint")
}

/// One arm of a pose in the space of the world.
struct Arm {
    joints: [usize; 4],
    /// The turns of the collar bone, both bones of the arm and the hand.
    turns: [Quat; 4],
    head: Vec3,
    shoulder: Vec3,
    elbow: Vec3,
    wrist: Vec3,
    /// From the wrist to the middle of the palm, and the way out of the palm.
    palm: Vec3,
    out: Vec3,
}

impl Arm {
    /// `root` is the transform of the human. `None` when the pose has no complete canonical rig.
    fn of(pose: &[LocalTransform], root: &Mat4, side: Side, grip: Grip) -> Option<Self> {
        if pose.len() < UAL1_JOINT_COUNT {
            return None;
        }
        let (end, sign) = match side {
            Side::Left => ("l", 1.0),
            Side::Right => ("r", -1.0),
        };
        let own = |name: &str| joint(&format!("{name}_{end}"));
        let joints = ["clavicle", "upperarm", "lowerarm", "hand"].map(own);
        let (scale, turn, place) = root.to_scale_rotation_translation();
        // The turn and the place of a joint in the world, from the root down to it.
        let at = |index: usize| {
            let mut chain = vec![index];
            while let Some(parent) = UAL1_JOINT_PARENTS[chain[chain.len() - 1]] {
                chain.push(parent as usize);
            }
            chain.iter().rev().fold((turn, place), |frame, index| {
                let local = &pose[*index];
                (
                    (frame.0 * local.rotation).normalize(),
                    frame.1 + frame.0 * (local.translation * scale),
                )
            })
        };
        let [collar, upper, lower, hand] = joints.map(at);
        let knuckle = pose[own("middle_01")].translation * scale;
        let out = hand.0 * (Vec3::X * sign);
        let part = match grip {
            Grip::Palms => PALM,
            Grip::Fingers => FINGERS,
        };
        Some(Self {
            joints,
            turns: [collar.0, upper.0, lower.0, hand.0],
            head: at(joint("Head")).1,
            shoulder: upper.1,
            elbow: lower.1,
            wrist: hand.1,
            palm: hand.0 * knuckle * part + out * (SKIN * knuckle.length() / 0.10),
            out,
        })
    }

    fn length(&self) -> f32 {
        self.shoulder.distance(self.elbow) + self.elbow.distance(self.wrist)
    }

    /// Turn the hand about the wrist.
    fn turn(&mut self, turn: Quat) {
        self.turns[3] = (turn * self.turns[3]).normalize();
        self.palm = turn * self.palm;
        self.out = turn * self.out;
    }

    /// The place that holds.
    fn hold(&self) -> Vec3 {
        self.wrist + self.palm
    }

    /// The way that a point goes toward the shoulder until the hand reaches it with a bent arm. It grows
    /// smoothly from zero, so an elbow does not snap when a point comes into reach.
    fn nearer(&self, point: Vec3) -> Vec3 {
        let away = point - self.palm - self.shoulder;
        let [most, last] = [STRETCH, LAST].map(|part| part * self.length());
        let more = (away.length() - most + last) / last;
        if more > 0.0 {
            away.normalize_or_zero() * (most - last / (1.0 + more)) - away
        } else {
            Vec3::ZERO
        }
    }

    /// Bring the hand to a point as far as the arm reaches, and write the arm back into the pose. The
    /// result is where the hand holds then.
    fn place(&self, pose: &mut [LocalTransform], point: Vec3) -> Vec3 {
        let bones = [self.elbow - self.shoulder, self.wrist - self.elbow];
        let most = self.length() * STRETCH;
        let away = (point - self.palm - self.shoulder).clamp_length_max(most);
        let Some([upper, lower]) = bend(
            away,
            bones.map(Vec3::length),
            bones.map(|bone| bone.normalize_or_zero()),
            self.turns[1] * Vec3::X,
        ) else {
            return self.hold();
        };
        let [collar, old_upper, old_lower, hand] = self.turns;
        let (upper, lower) = (upper * old_upper, lower * old_lower);
        let [_, shoulder, elbow, end] = self.joints;
        pose[shoulder].rotation = (collar.inverse() * upper).normalize();
        pose[elbow].rotation = (upper.inverse() * lower).normalize();
        pose[end].rotation = (lower.inverse() * hand).normalize();
        self.shoulder + away + self.palm
    }
}

/// The turn from one direction to another one, a part of it, and no more than [`TURN`]. It has no sine,
/// so it is the same on each platform.
fn toward(from: Vec3, to: Vec3, share: f32) -> Quat {
    // Opposite directions have no axis.
    let half = from.cross(to) / (1.0 + from.dot(to)).max(0.05);
    let half = (half * share).clamp_length_max(TURN);
    Quat::from_vec4(half.extend(1.0)).normalize()
}

/// The joints that [`reach`] and [`join`] turn: both arms from the shoulder to the wrist.
pub fn joints() -> [usize; 6] {
    [
        "upperarm_l",
        "lowerarm_l",
        "hand_l",
        "upperarm_r",
        "lowerarm_r",
        "hand_r",
    ]
    .map(joint)
}

/// Bring a palm of a pose to a point of the world. `root` is the transform of the human, and `weight`
/// goes from 0, which keeps the pose, to 1. The result is how far the palm is from the point then: an
/// arm does not get longer.
pub fn reach(
    pose: &mut [LocalTransform],
    root: &Mat4,
    side: Side,
    point: Vec3,
    weight: f32,
) -> Option<f32> {
    let arm = Arm::of(pose, root, side, Grip::Palms)?;
    let mut palm = arm.hold();
    if weight > 0.0 {
        palm = arm.place(pose, palm.lerp(point, weight.min(1.0)));
    }
    Some(palm.distance(point))
}

/// Join a hand of one human with a hand of another one, in the middle between both hands or as near
/// to it as both arms reach. `weight` goes from 0, which keeps both poses, to 1. The result is the gap
/// between the hands then.
pub fn join(
    poses: [&mut [LocalTransform]; 2],
    roots: [&Mat4; 2],
    sides: [Side; 2],
    grip: Grip,
    weight: f32,
) -> Option<f32> {
    let [first, second] = poses;
    let mut arms = [
        Arm::of(first, roots[0], sides[0], grip)?,
        Arm::of(second, roots[1], sides[1], grip)?,
    ];
    if weight <= 0.0 {
        return Some(arms[0].hold().distance(arms[1].hold()));
    }
    let weight = weight.min(1.0);
    if grip == Grip::Palms {
        // The palms face each other: one looks along this line, the other one against it.
        let way = arms[1].hold() - arms[0].hold();
        let line = arms[0].out - arms[1].out + way.normalize_or_zero() * 0.3;
        // Two palms that look the same way have no such line. Near to it a small move of a hand turns the
        // line far, so the hands follow it less.
        let share = weight * (line.length() / CLEAR).min(1.0);
        let line = line.normalize_or(arms[0].out);
        let turns = [
            toward(arms[0].out, line, share),
            toward(arms[1].out, -line, share),
        ];
        for (arm, turn) in arms.iter_mut().zip(turns) {
            arm.turn(turn);
        }
    }
    // The nearest point to the middle that both arms reach.
    let mut point = arms[0].hold().midpoint(arms[1].hold());
    if grip == Grip::Fingers {
        // Raised hands belong to the human who has them over the own head: the clip has the arm beside this
        // head, and the other arm follows. Below the shoulders they meet in the middle.
        let up = roots[0].y_axis.truncate().normalize_or(Vec3::Y);
        let soft = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let beside = |point: Vec3, arm: &Arm| (point - arm.head).reject_from_normalized(up);
        let aside = arms
            .each_ref()
            .map(|arm| beside(arm.hold(), arm).length_squared());
        let share = aside[0] / (aside[0] + aside[1]).max(1e-6);
        let over = arms[0].hold().lerp(arms[1].hold(), share);
        let shoulders = arms[0].shoulder.midpoint(arms[1].shoulder);
        let raised = soft((point - shoulders).dot(up) / RISE);
        point = point.lerp(over, raised);
        for arm in &arms {
            point += arm.nearer(point);
        }
        // Over a head they stay out of its hair.
        let lift = arms.each_ref().map(|arm| {
            let least = (OVER - (point - arm.head).dot(up)).max(0.0);
            least * soft(1.0 - beside(point, arm).length() / BESIDE)
        });
        point += up * (lift[0].max(lift[1]) * raised);
    }
    for _ in 0..12 {
        for arm in &arms {
            let away = point - arm.palm - arm.shoulder;
            point += away.clamp_length_max(arm.length() * STRETCH) - away;
        }
    }
    let [a, b] = &arms;
    let a = a.place(first, a.hold().lerp(point, weight));
    let b = b.place(second, b.hold().lerp(point, weight));
    Some(a.distance(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Arms of 54 cm that hang from shoulders 1.4 m above the ground, lifted to the front. The hands are
    /// a little rolled.
    fn human(size: f32) -> Vec<LocalTransform> {
        let mut pose = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
        for (end, sign) in [("l", 1.0), ("r", -1.0)] {
            let mut set = |name: &str, at: Vec3, turn: Quat| {
                let own = &mut pose[joint(&format!("{name}_{end}"))];
                own.translation = at * size;
                own.rotation = turn;
            };
            set("clavicle", Vec3::new(0.18 * sign, 1.4, 0.0), Quat::IDENTITY);
            let lifted = Quat::from_rotation_x(-0.5);
            set("upperarm", Vec3::ZERO, lifted);
            set("lowerarm", Vec3::NEG_Y * 0.28, lifted);
            set("hand", Vec3::NEG_Y * 0.26, Quat::from_rotation_y(0.5));
            set("middle_01", Vec3::NEG_Y * 0.1, Quat::IDENTITY);
        }
        pose
    }

    fn palm(pose: &[LocalTransform], root: &Mat4, side: Side, grip: Grip) -> (Vec3, Vec3) {
        let arm = Arm::of(pose, root, side, grip).unwrap();
        (arm.hold(), arm.out)
    }

    #[test]
    fn the_hands_of_two_sizes_meet_and_nothing_else_moves() {
        let mut man = human(1.1);
        let mut woman = human(0.85);
        let before = [man.clone(), woman.clone()];
        // They face each other somewhere in the world.
        let place = Mat4::from_rotation_y(0.6) * Mat4::from_translation(Vec3::new(3.0, 0.2, -1.0));
        let away = |z: f32, turn: f32| {
            place * Mat4::from_translation(Vec3::Z * z) * Mat4::from_rotation_y(turn)
        };
        let roots = [away(-0.42, 0.0), away(0.42, std::f32::consts::PI)];
        let sides = [Side::Left, Side::Left];
        for grip in [Grip::Fingers, Grip::Palms] {
            let gap = join(
                [&mut man, &mut woman],
                [&roots[0], &roots[1]],
                sides,
                grip,
                1.0,
            );
            assert!(gap.unwrap() < 1e-5, "{gap:?}");
            let [(a, out), (b, back)] =
                [(&man, 0), (&woman, 1)].map(|(pose, i)| palm(pose, &roots[i], sides[i], grip));
            assert!(a.distance(b) < 1e-4, "{grip:?}: {a} {b}");
            // Only a grip of palms turns the hands.
            assert_eq!(out.dot(back) < -0.99, grip == Grip::Palms, "{out} {back}");
        }
        for (pose, before) in [&man, &woman].into_iter().zip(&before) {
            for (index, name) in UAL1_JOINT_NAMES.iter().enumerate() {
                let own = joints().contains(&index) && name.ends_with("_l");
                assert_eq!(pose[index] != before[index], own, "{name}");
            }
        }
        // Hands out of reach come as near as the arms allow, and a weight of zero keeps the pose.
        let far = away(1.6, std::f32::consts::PI);
        let mut kept = before[1].clone();
        let gap = |woman: &mut [LocalTransform], weight| {
            let mut man = before[0].clone();
            let roots = [&roots[0], &far];
            join([&mut man, woman], roots, sides, Grip::Fingers, weight).unwrap()
        };
        let apart = gap(&mut kept, 0.0);
        assert!(kept == before[1], "a weight of zero keeps the pose");
        let left = gap(&mut kept, 1.0);
        assert!(0.5 < left && left < apart - 0.1, "{left} of {apart}");
    }

    #[test]
    fn raised_fingers_go_over_the_head_of_the_human_under_them() {
        let turn = Mat4::from_rotation_y(std::f32::consts::PI);
        let roots = [
            Mat4::from_translation(Vec3::Z * -0.25),
            Mat4::from_translation(Vec3::Z * 0.25) * turn,
        ];
        let sides = [Side::Right, Side::Left];
        // The man lifts his arm to the front. The woman has hers straight up beside the head, or as he does.
        let holds = |hers: f32| {
            let mut pair = [(1.0, "r", -2.1f32), (0.9, "l", hers)].map(|(size, side, lift)| {
                let mut pose = human(size);
                pose[joint("Head")].translation = Vec3::new(0.0, 1.55, 0.0) * size;
                pose[joint(&format!("upperarm_{side}"))].rotation = Quat::from_rotation_x(lift);
                pose
            });
            let [man, woman] = &mut pair;
            let gap = join(
                [man, woman],
                [&roots[0], &roots[1]],
                sides,
                Grip::Fingers,
                1.0,
            );
            assert!(gap.unwrap() < 1e-5, "{gap:?}");
            palm(&pair[1], &roots[1], sides[1], Grip::Fingers).0
        };
        let head = roots[1].transform_point3(Vec3::Y * 1.55 * 0.9);
        let over = holds(-2.8) - head;
        assert!(over.y > OVER - 1e-3, "{over}");
        // Hands before the chest stay in the middle, lower than the heads.
        let between = holds(-0.6);
        assert!(between.y < head.y && between.z.abs() < 0.2, "{between}");
    }

    #[test]
    fn a_hold_over_the_end_of_a_loop_counts_once_and_stays_firm() {
        let hold = |from: f32, to: f32| Hold {
            own: Side::Left,
            other: Side::Right,
            grip: Grip::Palms,
            from,
            to,
            fade: 0.4,
        };
        let holds = [hold(0.0, 3.0), hold(9.0, 10.0)];
        for time in [0.0, 0.2, 9.0, 9.9, 10.0] {
            assert_eq!(
                due(&holds, time, Some(10.0)),
                [(hold_at(&holds, time), 1.0)]
            );
        }
        assert!(due(&holds, 5.0, Some(10.0)).is_empty());
        let [(_, fading)] = due(&holds, 3.2, Some(10.0))[..] else {
            panic!("one hold fades");
        };
        assert!((fading - 0.5).abs() < 1e-4);
        assert!(!hold(9.0, 11.0).is_valid(10.0) && !hold(2.0, 1.0).is_valid(10.0));
    }

    /// The first hold that counts at all at a time.
    fn hold_at(holds: &[Hold], time: f32) -> Hold {
        let counts = |hold: &&Hold| hold.weight(time, Some(10.0)) > 0.0;
        *holds.iter().find(counts).unwrap()
    }
}

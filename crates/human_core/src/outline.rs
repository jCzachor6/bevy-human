//! Arms that keep out of the body, and hands that keep out of the clothes.
//!
//! A clip is made on one body. On a wide one, or in a coat, hanging hands sink into the hips. The
//! outline knows how far the body and its clothes reach around the trunk and the thighs, and moves
//! an arm that is inside until it lies on the surface. Fingers that are inside turn the hand first, so
//! a hand lies along a hip and the arm hangs close to it. A clip can rely on it: a hand that is
//! written a little inside the waist rests at the belt of each human.
use crate::{
    Quat, Vec2, Vec3,
    animation::bend,
    build::GeneratedHuman,
    rig::{
        FittedRig, Influence, LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES,
        UAL1_JOINT_PARENTS,
    },
};

/// The outline has this many places along each tube and directions around it. A cell is about
/// four centimetres wide.
const ROWS: usize = 14;
const SECTORS: usize = 24;
/// Clothes that stand off further than this from the body give way to a hand.
const GIVE: f32 = 0.025;
/// The furthest that a hand moves, and the tangent of half of its widest turn, 20 degrees. A clip
/// that needs more was not made for this body.
const FURTHEST: f32 = 0.20;
const WIDEST: f32 = 0.18;
/// The highest speed of a wrist on its way out, in meters per second, and that of the tangent of half of
/// the turn of its hand. It is 5 radians per second.
const SPEED: f32 = 1.0;
const TURN_SPEED: f32 = 2.5;
/// A vertex belongs to a tube when its joints have this share of it.
const SHARE: f32 = 0.35;
/// The most steps that move an arm out. The fingers turn the hand in all of them and move the arm
/// in the second half.
const ROUNDS: usize = 10;

/// The joints that carry a tube, and the two whose places give its axis. The trunk goes on below the
/// pelvis by a part of its length.
const TUBES: [(&[&str], [&str; 2], f32); 3] = [
    (
        &["pelvis", "spine_01", "spine_02", "spine_03"],
        ["pelvis", "neck_01"],
        0.18,
    ),
    (&["thigh_l"], ["thigh_l", "calf_l"], 0.0),
    (&["thigh_r"], ["thigh_r", "calf_r"], 0.0),
];
/// Joints that hang on a tube and are no part of it.
const OUTSIDE: [&str; 5] = ["clavicle_l", "clavicle_r", "neck_01", "calf_l", "calf_r"];

/// Half of the thickness of a wrist, in meters.
const WRIST: f32 = 0.022;
/// The joints of a hand with half of its thickness there.
const FINGERS: [(&str, f32); 6] = [
    ("index_01", 0.014),
    ("middle_01", 0.014),
    ("pinky_01", 0.014),
    ("middle_02", 0.011),
    ("middle_04_leaf", 0.009),
    ("thumb_03", 0.011),
];
/// A sleeve may press into a wide shirt, so the rest of the arm only keeps out of the body: the
/// radius of the elbow and that of the forearm near the wrist, at this part of its length.
const ELBOW: f32 = 0.048;
const FOREARM: (f32, f32) = (0.82, 0.036);

fn joint(name: &str) -> usize {
    let is = |joint: &&str| *joint == name;
    UAL1_JOINT_NAMES
        .iter()
        .position(is)
        .expect("a canonical joint")
}

/// A turn and a place.
#[derive(Clone, Copy, Debug)]
struct Frame {
    turn: Quat,
    place: Vec3,
}

impl Frame {
    const REST: Self = Self {
        turn: Quat::IDENTITY,
        place: Vec3::ZERO,
    };
}

/// The canonical joints of a pose as seen from the actor.
fn globals(locals: &[LocalTransform]) -> Vec<Frame> {
    let mut pose: Vec<Frame> = Vec::with_capacity(UAL1_JOINT_COUNT);
    for (local, parent) in locals.iter().zip(UAL1_JOINT_PARENTS) {
        let parent = parent.map_or(Frame::REST, |parent| pose[parent as usize]);
        pose.push(Frame {
            turn: parent.turn * local.rotation,
            place: parent.place + parent.turn * local.translation,
        });
    }
    pose
}

/// The reach of a surface around the axis of one tube, in the rest pose.
#[derive(Clone, Debug)]
struct Tube {
    /// The joints that carry the tube, each with the middle of its part of the length.
    joints: Vec<(usize, f32)>,
    from: Vec3,
    along: Vec3,
    length: f32,
    /// Two directions across the axis: to the left side and to the front.
    side: Vec3,
    front: Vec3,
    body: Vec<f32>,
    /// The reach of the body with its clothes, and the widest one.
    dressed: Vec<f32>,
    widest: f32,
}

type Surface = fn(&Tube) -> &[f32];

/// A mean with weights. The depth of each part is its weight, so the deepest one decides. It changes
/// smoothly when another part becomes the deepest one, and a moving arm does not jump.
#[derive(Default)]
struct Mean {
    sum: Vec3,
    weight: f32,
}

impl Mean {
    fn add(&mut self, value: Vec3, weight: f32) {
        self.sum += value * weight;
        self.weight += weight;
    }

    fn value(&self) -> Vec3 {
        self.sum / self.weight.max(1e-9)
    }
}

/// The turn about `half` by twice the angle whose tangent is its length. Unlike one with a sine, it is
/// the same on each platform.
fn turned(half: Vec3) -> Quat {
    Quat::from_vec4(half.extend(1.0)).normalize()
}

/// What brings an arm out of a body: the way of its wrist and the turn of its hand.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clearance {
    way: Vec3,
    /// The axis of the turn, as long as the tangent of half of the angle.
    turn: Vec3,
}

/// The clearances of the left and the right arm of a pose.
pub type Clearances = [Clearance; 2];

impl Clearance {
    fn toward(self, other: Self, seconds: f32) -> Self {
        Self {
            way: self.way.move_towards(other.way, SPEED * seconds),
            turn: self.turn.move_towards(other.turn, TURN_SPEED * seconds),
        }
    }
}

/// The outline of a dressed body and the arms that keep out of it.
#[derive(Clone, Debug)]
pub struct Outline {
    tubes: Vec<Tube>,
    /// The canonical joints at rest.
    rest: Vec<Frame>,
    arms: [Arm; 2],
}

#[derive(Clone, Debug)]
struct Arm {
    collar: usize,
    shoulder: usize,
    elbow: usize,
    wrist: usize,
    fingers: Vec<(usize, f32)>,
}

impl Arm {
    fn of(side: &str) -> Self {
        let own = |name: &str| joint(&format!("{name}_{side}"));
        Self {
            collar: own("clavicle"),
            shoulder: own("upperarm"),
            elbow: own("lowerarm"),
            wrist: own("hand"),
            fingers: FINGERS.map(|(name, radius)| (own(name), radius)).to_vec(),
        }
    }
}

impl Outline {
    /// Measure a human in its rest pose. `None` when its rig is not the complete UAL1 rig.
    pub fn of(human: &GeneratedHuman) -> Option<Self> {
        let rig = human.rig.as_ref()?;
        let mut outline = Self::new(rig)?;
        let owner = outline.owners(rig);
        let widen = |tubes: &mut [Tube], positions: &[Vec3], weights: &[Vec<Influence>]| {
            for (position, weights) in positions.iter().zip(weights) {
                let mut shares = [0.0f32; TUBES.len()];
                for influence in weights {
                    if let Some(tube) = owner[influence.bone as usize] {
                        shares[tube] += influence.weight;
                    }
                }
                for (tube, share) in tubes.iter_mut().zip(shares) {
                    if share > SHARE {
                        tube.widen(*position);
                    }
                }
            }
        };
        let mut clothes = outline.tubes.clone();
        widen(
            &mut outline.tubes,
            &human.body.positions,
            &human.body_weights,
        );
        for part in &human.attachments {
            widen(&mut clothes, &part.geometry.positions, &part.skin_weights);
        }
        for (tube, clothes) in outline.tubes.iter_mut().zip(&clothes) {
            close(&mut tube.body);
            let over = |(body, cloth): (&f32, &f32)| cloth.clamp(*body, body + GIVE);
            tube.dressed = tube.body.iter().zip(&clothes.body).map(over).collect();
            smooth(&mut tube.body);
            smooth(&mut tube.dressed);
            tube.widest = tube.dressed.iter().copied().fold(0.0, f32::max);
        }
        Some(outline)
    }

    fn new(rig: &FittedRig) -> Option<Self> {
        if rig.canonical_joints != UAL1_JOINT_COUNT {
            return None;
        }
        let rest: Vec<Frame> = rig.rest_globals[..UAL1_JOINT_COUNT]
            .iter()
            .map(|rest| Frame {
                turn: Quat::from_mat4(rest).normalize(),
                place: rest.w_axis.truncate(),
            })
            .collect();
        let mut tubes = Vec::new();
        for (joints, ends, below) in TUBES {
            let [mut from, to] = ends.map(|name| rest[joint(name)].place);
            from += (from - to) * below;
            let length = from.distance(to);
            let along = (to - from).try_normalize()?;
            let front = (Vec3::Z - along * along.z).try_normalize()?;
            let place = |index: usize| (rest[index].place - from).dot(along) / length;
            let own: Vec<usize> = joints.iter().map(|name| joint(name)).collect();
            let joints = own
                .iter()
                .enumerate()
                .map(|(i, index)| {
                    let end = own.get(i + 1).map_or(1.0, |next| place(*next));
                    (*index, (place(*index) + end) * 0.5)
                })
                .collect();
            tubes.push(Tube {
                joints,
                from,
                along,
                length,
                side: along.cross(front),
                front,
                body: vec![0.0; ROWS * SECTORS],
                dressed: Vec::new(),
                widest: 0.0,
            });
        }
        Some(Self {
            tubes,
            rest,
            arms: ["l", "r"].map(Arm::of),
        })
    }

    /// The tube of each bone. A joint that hangs on another one belongs to the same tube, so the
    /// chest carries the breasts. The arms, the head and the lower legs have none.
    fn owners(&self, rig: &FittedRig) -> Vec<Option<usize>> {
        let mut owner: Vec<Option<usize>> = Vec::with_capacity(rig.bones.len());
        let helpers = rig.helpers();
        for (index, bone) in rig.bones.iter().enumerate() {
            let named = TUBES
                .iter()
                .position(|(joints, ..)| joints.contains(&bone.name.as_str()));
            // A helper shapes the skin of the joint that it follows.
            let helped = helpers
                .iter()
                .find(|helper| helper.joint == index)
                .map(|helper| owner[helper.driver]);
            owner.push(match (named, helped) {
                (Some(tube), _) => Some(tube),
                (None, Some(tube)) => tube,
                _ if OUTSIDE.contains(&bone.name.as_str()) => None,
                _ => bone.parent.and_then(|parent| owner[parent as usize]),
            });
        }
        owner
    }

    /// The joints that [`Self::clear`] turns.
    pub fn joints(&self) -> impl Iterator<Item = usize> {
        let arms = self.arms.iter();
        arms.flat_map(|arm| [arm.shoulder, arm.elbow, arm.wrist])
    }

    /// Move the arms of a pose out of the outline. `locals` starts with the canonical joints.
    ///
    /// `before` has the clearances of the frame before and the seconds since then. In a short fade a
    /// hand can come deep into the body within one frame. With `before` it comes out at a limited
    /// speed and does not twitch. The result has the clearances that the arms got.
    pub fn clear(
        &self,
        locals: &mut [LocalTransform],
        before: Option<(Clearances, f32)>,
    ) -> Clearances {
        let mut clearances = Clearances::default();
        if locals.len() < UAL1_JOINT_COUNT {
            return clearances;
        }
        let pose = globals(locals);
        for (side, arm) in self.arms.iter().enumerate() {
            let mut clearance = self.clearance(arm, &pose);
            if let Some((before, seconds)) = before {
                clearance = before[side].toward(clearance, seconds);
            }
            clearances[side] = clearance;
            if clearance == Clearance::default() {
                continue;
            }
            let Clearance { way, turn } = clearance;
            let [shoulder, elbow, wrist] =
                [arm.shoulder, arm.elbow, arm.wrist].map(|index| pose[index].place);
            let bones = [elbow - shoulder, wrist - elbow];
            let lengths = bones.map(Vec3::length);
            // An arm that moves aside keeps the bend of its elbow, and the elbow keeps its axis.
            let old = wrist - shoulder;
            let distance = old.length() + way.dot(old.normalize_or_zero());
            let Some([upper, lower]) = bend(
                (old + way).normalize_or_zero() * distance,
                lengths,
                bones.map(|bone| bone.normalize_or_zero()),
                pose[arm.shoulder].turn * Vec3::X,
            ) else {
                continue;
            };
            let upper = upper * pose[arm.shoulder].turn;
            let lower = lower * pose[arm.elbow].turn;
            let hand = turned(turn) * pose[arm.wrist].turn;
            locals[arm.shoulder].rotation = (pose[arm.collar].turn.inverse() * upper).normalize();
            locals[arm.elbow].rotation = (upper.inverse() * lower).normalize();
            locals[arm.wrist].rotation = (lower.inverse() * hand).normalize();
        }
        clearances
    }

    /// The clearance that brings an arm to the surface.
    fn clearance(&self, arm: &Arm, pose: &[Frame]) -> Clearance {
        let [shoulder, elbow, wrist] =
            [arm.shoulder, arm.elbow, arm.wrist].map(|index| pose[index].place);
        // The elbow and the forearm follow the wrist by their share of the arm.
        let [upper, lower] = [elbow.distance(shoulder), wrist.distance(elbow)];
        let share = upper / (upper + lower).max(1e-6);
        let parts: [(Vec3, f32, f32, Surface); 3] = [
            (wrist, 1.0, WRIST, Tube::dressed),
            (
                elbow.lerp(wrist, FOREARM.0),
                share + (1.0 - share) * FOREARM.0,
                FOREARM.1,
                Tube::body,
            ),
            (elbow, share, ELBOW, Tube::body),
        ];
        let mut clearance = Clearance::default();
        for round in 0..ROUNDS {
            let (way, turn) = (clearance.way, turned(clearance.turn));
            let (mut moves, mut turns) = (Mean::default(), Mean::default());
            for (place, share, radius, surface) in parts {
                let push = self.push(place + way * share, radius, surface, pose);
                moves.add(push, push.length());
            }
            for (index, radius) in &arm.fingers {
                let lever = turn * (pose[*index].place - wrist);
                let push = self.push(wrist + way + lever, *radius, Tube::dressed, pose);
                // The turn that moves the end of the lever by the push.
                let turn = lever.cross(push) / lever.length_squared().max(1e-6);
                turns.add(turn, push.length());
                if round >= ROUNDS / 2 {
                    moves.add(push, push.length());
                }
            }
            let (step, more) = (moves.value(), turns.value());
            // A hundredth of a millimeter: a coarser end would let a calm hand shimmer.
            if step.length_squared() < 1e-10 && more.length_squared() < 1e-8 {
                break;
            }
            let whole = turned(more * 0.5) * turn;
            clearance = Clearance {
                way: (way + step).clamp_length_max(FURTHEST),
                turn: (whole.xyz() / whole.w).clamp_length_max(WIDEST),
            };
        }
        clearance
    }

    /// How far a ball must move to come out of one surface of a posed body.
    fn push(&self, point: Vec3, radius: f32, surface: Surface, pose: &[Frame]) -> Vec3 {
        let mut mean = Mean::default();
        for tube in &self.tubes {
            let push = tube.push(point, radius, surface(tube), [&self.rest, pose]);
            mean.add(push, push.length());
        }
        mean.value()
    }
}

/// Fill the cells without a vertex from their neighbours.
fn close(reach: &mut [f32]) {
    for _ in 0..SECTORS {
        let old = reach.to_vec();
        for (cell, reach) in reach.iter_mut().enumerate() {
            if *reach > 0.0 {
                continue;
            }
            let (row, sector) = (cell / SECTORS, cell % SECTORS);
            let beside = [
                (row, (sector + 1) % SECTORS),
                (row, (sector + SECTORS - 1) % SECTORS),
                (row.saturating_sub(1), sector),
                ((row + 1).min(ROWS - 1), sector),
            ];
            let known = beside.map(|(row, sector)| old[row * SECTORS + sector]);
            let count = known.iter().filter(|reach| **reach > 0.0).count();
            if count > 0 {
                *reach = known.iter().sum::<f32>() / count as f32;
            }
        }
    }
}

fn smooth(reach: &mut [f32]) {
    let old = reach.to_vec();
    for (cell, reach) in reach.iter_mut().enumerate() {
        let (row, sector) = (cell / SECTORS, cell % SECTORS);
        let beside = |step: usize| old[row * SECTORS + (sector + step) % SECTORS];
        *reach = 0.5 * *reach + 0.25 * (beside(1) + beside(SECTORS - 1));
    }
}

impl Tube {
    fn body(&self) -> &[f32] {
        &self.body
    }

    fn dressed(&self) -> &[f32] {
        &self.dressed
    }

    /// The part of the length, the direction across and the distance of a point at rest.
    fn around(&self, point: Vec3) -> (f32, Vec2, f32) {
        let away = point - self.from;
        let across = Vec2::new(away.dot(self.side), away.dot(self.front));
        let distance = across.length();
        let along = away.dot(self.along) / self.length;
        (along, across / distance.max(1e-6), distance)
    }

    /// The direction as a place between the sectors, without an angle: it runs evenly around a
    /// square.
    fn sector(way: Vec2) -> f32 {
        let quarter = way.x / (way.x.abs() + way.y.abs()).max(1e-6);
        let turn = if way.y >= 0.0 {
            1.0 - quarter
        } else {
            3.0 + quarter
        };
        turn * (SECTORS as f32 / 4.0)
    }

    fn widen(&mut self, point: Vec3) {
        let (along, way, distance) = self.around(point);
        let row = (along * ROWS as f32).floor();
        if (0.0..ROWS as f32).contains(&row) {
            let sector = Self::sector(way) as usize % SECTORS;
            let cell = &mut self.body[row as usize * SECTORS + sector];
            *cell = cell.max(distance);
        }
    }

    /// The reach at a place between the cells.
    fn at(reach: &[f32], along: f32, way: Vec2) -> f32 {
        let row = (along * ROWS as f32 - 0.5).clamp(0.0, (ROWS - 1) as f32);
        let sector = Self::sector(way) - 0.5 + SECTORS as f32;
        let (r, s) = (row as usize, sector as usize);
        let mix = |row: usize| {
            let cell = |sector: usize| reach[row * SECTORS + sector % SECTORS];
            cell(s) + (cell(s + 1) - cell(s)) * sector.fract()
        };
        let next = (r + 1).min(ROWS - 1);
        mix(r) + (mix(next) - mix(r)) * row.fract()
    }

    /// `frames` are the joints at rest and in the pose.
    fn push(&self, point: Vec3, radius: f32, reach: &[f32], frames: [&[Frame]; 2]) -> Vec3 {
        let [rest, pose] = frames;
        // The place of the point at rest, as each joint of the tube carries it.
        let back = |index: usize| {
            let (rest, pose) = (rest[index], pose[index]);
            rest.place + rest.turn * (pose.turn.inverse() * (point - pose.place))
        };
        let last = self.joints.len() - 1;
        let (guess, _, away) = self.around(back(self.joints[last / 2].0));
        // Most hands are far from most of the body. A bent trunk leaves its middle joint by less than
        // these 15 cm.
        if away > self.widest + radius + 0.15 {
            return Vec3::ZERO;
        }
        // The two joints beside this height share the point.
        let next = self
            .joints
            .iter()
            .position(|(_, middle)| *middle > guess)
            .unwrap_or(last)
            .max(1)
            .min(last);
        let before = next.saturating_sub(1);
        let ((a, from), (b, to)) = (self.joints[before], self.joints[next]);
        let share = if a == b {
            0.0
        } else {
            ((guess - from) / (to - from)).clamp(0.0, 1.0)
        };
        let (along, way, distance) = self.around(back(a).lerp(back(b), share));
        // The push fades beyond both ends, so an arm that passes an end does not jump.
        let past = (-along).max(along - 1.0).max(0.0);
        let depth = Self::at(reach, along, way) + radius - distance;
        let depth = depth * (1.0 - (past / 0.12).min(1.0));
        if depth <= 0.0 {
            return Vec3::ZERO;
        }
        let out = (self.side * way.x + self.front * way.y) * depth;
        let turn = |index: usize| pose[index].turn * (rest[index].turn.inverse() * out);
        turn(a).lerp(turn(b), share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One round tube along Y with a radius of 0.2 m, carried by one joint.
    fn round() -> (Tube, Frame) {
        let mut tube = Tube {
            joints: vec![(0, 0.5)],
            from: Vec3::ZERO,
            along: Vec3::Y,
            length: 1.0,
            side: Vec3::X,
            front: Vec3::Z,
            body: vec![0.0; ROWS * SECTORS],
            dressed: Vec::new(),
            widest: 0.0,
        };
        for step in 0..4000 {
            let angle = step as f32 * 0.37;
            let height = (step % 97) as f32 / 97.0;
            tube.widen(Vec3::new(0.2 * angle.cos(), height, 0.2 * angle.sin()));
        }
        close(&mut tube.body);
        smooth(&mut tube.body);
        tube.dressed = tube.body.clone();
        tube.widest = 0.25;
        (tube, Frame::REST)
    }

    #[test]
    fn a_ball_inside_a_tube_moves_out_to_its_surface() {
        let (tube, rest) = round();
        let pose = Frame {
            turn: Quat::from_rotation_y(0.7) * Quat::from_rotation_z(0.4),
            place: Vec3::new(1.0, 2.0, 3.0),
        };
        for (x, z) in [(0.1, 0.02), (-0.05, 0.12), (-0.15, -0.1), (0.0, -0.16)] {
            let inside = Vec3::new(x, 0.5, z);
            let point = pose.place + pose.turn * inside;
            let push = tube.push(point, 0.03, tube.body(), [&[rest], &[pose]]);
            let moved = pose.turn.inverse() * (point + push - pose.place);
            assert!((moved.with_y(0.0).length() - 0.23).abs() < 1e-3, "{moved}");
            assert!((moved.y - 0.5).abs() < 1e-5);
            // The ball moves straight away from the axis.
            assert!(moved.with_y(0.0).cross(inside.with_y(0.0)).length() < 1e-5);
        }
    }

    #[test]
    fn a_ball_outside_stays_and_the_push_fades_beyond_the_ends() {
        let (tube, rest) = round();
        let push = |point: Vec3| {
            let push = tube.push(point, 0.03, tube.body(), [&[rest], &[rest]]);
            push.length()
        };
        assert_eq!(push(Vec3::new(0.24, 0.5, 0.0)), 0.0);
        let [end, past, far] = [1.0, 1.06, 1.13].map(|y| push(Vec3::new(0.1, y, 0.0)));
        assert!(end > past && past > 0.0 && far == 0.0, "{end} {past} {far}");
    }

    /// An actor that is only the round tube with two arms. The bones lie along their Y and the
    /// elbows bend about X, as in the canonical rig. The left arm hangs beside the tube, turned
    /// inwards by `inside` and forwards by `ahead`.
    fn swing(inside: f32, ahead: f32) -> Vec<LocalTransform> {
        let mut locals = vec![LocalTransform::default(); UAL1_JOINT_COUNT];
        let mut set = |name: &str, rotation: Quat, translation: Vec3| {
            locals[joint(name)] = LocalTransform {
                translation,
                rotation,
                ..LocalTransform::default()
            };
        };
        let down = Quat::from_rotation_z(std::f32::consts::PI);
        let turn = Quat::from_rotation_z(-inside) * Quat::from_rotation_x(-ahead) * down;
        set("upperarm_l", turn, Vec3::new(0.26, 1.0, 0.0));
        set("lowerarm_l", Quat::from_rotation_x(0.15), Vec3::Y * 0.28);
        set("hand_l", Quat::from_rotation_z(-0.3), Vec3::Y * 0.26);
        set("index_01_l", Quat::IDENTITY, Vec3::new(0.0, 0.09, 0.03));
        set("thumb_03_l", Quat::IDENTITY, Vec3::new(0.03, 0.08, 0.04));
        set("upperarm_r", down, Vec3::new(-0.6, 1.0, 0.0));
        locals
    }

    fn person() -> Outline {
        let (tube, rest) = round();
        Outline {
            tubes: vec![tube],
            rest: vec![rest; UAL1_JOINT_COUNT],
            arms: ["l", "r"].map(Arm::of),
        }
    }

    #[test]
    fn an_arm_lies_on_the_body_without_a_jump_and_its_elbow_stays_a_hinge() {
        let outline = person();
        let [elbow, wrist, thumb] = ["lowerarm_l", "hand_l", "thumb_03_l"].map(joint);
        let mut before: Option<Vec<LocalTransform>> = None;
        for step in 0..=800 {
            let part = step as f32 / 800.0;
            let source = swing(part * 0.8 - 0.3, 0.5 - part);
            let mut pose = source.clone();
            outline.clear(&mut pose, None);
            if step == 0 {
                assert_eq!(pose, source, "an arm outside must stay as it is");
            }
            let places = globals(&pose);
            for (index, radius) in [(wrist, WRIST), (thumb, 0.011), (elbow, ELBOW)] {
                let away = places[index].place.with_y(0.0).length();
                assert!(
                    away > 0.2 + radius - 0.005,
                    "step {step}: {index} at {away}"
                );
            }
            let hinge = pose[elbow].rotation;
            assert!(hinge.y.abs() < 1e-3 && hinge.z.abs() < 1e-3, "{hinge}");
            // The arm of the clip turns by 1.6 mrad in a step, and its fingers have a short lever.
            if let Some(before) = before.replace(pose.clone()) {
                for (index, (a, b)) in before.iter().zip(&pose).enumerate() {
                    let turn = a.rotation.angle_between(b.rotation);
                    assert!(turn < 0.02, "step {step}: joint {index} jumps by {turn}");
                }
            }
        }
    }

    #[test]
    fn a_hand_that_is_deep_in_the_body_at_once_comes_out_with_a_limited_speed() {
        let outline = person();
        let [wrist, thumb] = ["hand_l", "thumb_03_l"].map(joint);
        let source = swing(0.35, 0.0);
        let mut goal = source.clone();
        let target = outline.clear(&mut goal, None);
        assert!(target[0].way.length() > 0.05 && target[1] == Clearance::default());
        let mut before = Clearances::default();
        let mut shown: Vec<LocalTransform> = source.clone();
        for frame in 1..=30 {
            let mut pose = source.clone();
            let now = outline.clear(&mut pose, Some((before, 1.0 / 60.0)));
            let turn = shown[wrist].rotation.angle_between(pose[wrist].rotation);
            let way = globals(&shown)[wrist]
                .place
                .distance(globals(&pose)[wrist].place);
            assert!(
                turn < 0.12 && way < 0.03,
                "frame {frame}: {turn} rad, {way} m"
            );
            (before, shown) = (now, pose);
        }
        // It ends at the surface, exactly where a still picture has it.
        assert_eq!((before, &shown), (target, &goal));
        assert!(globals(&shown)[thumb].place.with_y(0.0).length() > 0.2);
        // A paused frame keeps what it shows.
        let mut paused = source.clone();
        outline.clear(&mut paused, Some((Clearances::default(), 0.0)));
        assert_eq!(paused, source);
    }
}

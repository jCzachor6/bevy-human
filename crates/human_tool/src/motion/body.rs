//! A pose in the words of an animator, and the joints that make it.
//!
//! The poses stand on the rest skeleton of the library: 1.8 m tall, upright, with flat feet and
//! the arms stretched out to the sides. X is the left side of the human, Y is up and Z is the
//! front. Lengths are in meters and angles in degrees.
use human_core::{
    Mat4, Quat, Vec3,
    rig::{LocalTransform, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES, UAL1_JOINT_PARENTS, Ual1Profile},
};

/// The values of a pose. Between two poses each value moves on its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    /// The place on the floor where the human stands, and where the human faces. All other values are
    /// seen from there.
    pub place: Vec3,
    pub face: f32,
    /// The move of the pelvis from its place between the feet: left, up, to the front.
    pub shift: Vec3,
    /// The turn of the pelvis.
    pub hips: Turn,
    /// The bend of the spine from the pelvis to the chest.
    pub spine: Turn,
    /// Where the head looks, in the space of the ground. The neck takes a part of the way.
    pub head: Turn,
    pub left: Side,
    pub right: Side,
}

/// Each angle turns to the left of the human or to the front: `yaw` turns the front to the left,
/// `pitch` nods to the front, and `roll` lowers the right side.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// The arm and the leg of one side. All values are those of the left side; the right side is
/// the mirror image.
#[derive(Clone, Copy, Debug, Default)]
pub struct Side {
    pub shoulder: Shoulder,
    pub arm: Arm,
    pub hand: Hand,
    pub foot: Foot,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Shoulder {
    pub up: f32,
    pub front: f32,
}

/// Where the hand is. The places are blended by their shares.
#[derive(Clone, Copy, Debug, Default)]
pub struct Arm {
    /// The share of the place that hangs from the shoulder, and that place: out, up, front.
    pub hang: f32,
    pub from_shoulder: Vec3,
    /// The share of the place at the hips, from the middle of the pelvis.
    pub rest: f32,
    pub from_hips: Vec3,
    /// The share of the place at the chest, from the lower end of the neck.
    pub show: f32,
    pub from_chest: Vec3,
    /// The share of a point that the palm reaches, seen from the place of the human. Unlike the
    /// others it is not mirrored for the right arm.
    pub grasp: f32,
    pub point: Vec3,
    /// The direction of the elbow: 0 points back, 90 points out to the side.
    pub elbow: f32,
    /// How softly the arm gets straight, from 0 to 1. When a hand comes back from a place out of reach, the
    /// elbow of a hard arm snaps.
    pub soft: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Hand {
    /// 0 has the thumb to the front when the arm hangs, 90 has the palm to the back.
    pub pronation: f32,
    /// Bends to the palm.
    pub flex: f32,
    /// Bends to the thumb.
    pub tilt: f32,
    /// The bend of the index, middle, ring and little finger: 0 is straight, 1 is a fist.
    pub curl: [f32; 4],
    pub spread: f32,
    /// The bend of the thumb, and how far it lies across the palm, both from 0 to 1.
    pub thumb: f32,
    pub across: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Foot {
    /// The place of the heel on the ground: out from the middle, and to the front.
    pub out: f32,
    pub front: f32,
    /// How far the toes point out.
    pub yaw: f32,
    /// The height of the whole foot above the ground.
    pub up: f32,
    /// The heel rises about the ball of the foot; a negative value raises the toes.
    pub heel: f32,
    /// How far the knee turns out from the direction of the toes.
    pub knee: f32,
}

/// Blends each value of a type that has only numbers.
pub trait Mix: Sized {
    fn mix(self, other: Self, share: f32) -> Self;
}

impl Mix for f32 {
    fn mix(self, other: Self, share: f32) -> Self {
        self + (other - self) * share
    }
}
impl Mix for Vec3 {
    fn mix(self, other: Self, share: f32) -> Self {
        self + (other - self) * share
    }
}
impl<const N: usize> Mix for [f32; N] {
    fn mix(self, other: Self, share: f32) -> Self {
        std::array::from_fn(|i| self[i].mix(other[i], share))
    }
}
macro_rules! mix {
    ($($name:ident { $($field:ident),* })*) => {$(
        impl Mix for $name {
            fn mix(self, other: Self, share: f32) -> Self {
                Self { $($field: self.$field.mix(other.$field, share)),* }
            }
        }
    )*};
}
mix! {
    Pose { place, face, shift, hips, spine, head, left, right }
    Turn { yaw, pitch, roll }
    Side { shoulder, arm, hand, foot }
    Shoulder { up, front }
    Hand { pronation, flex, tilt, curl, spread, thumb, across }
    Foot { out, front, yaw, up, heel, knee }
}

impl Mix for Arm {
    /// A place counts by its share, so a hand goes straight from a place at the hips to one at the
    /// chest.
    fn mix(self, other: Self, share: f32) -> Self {
        let part = |a: f32, from: Vec3, b: f32, to: Vec3| {
            let (a, b) = (a * (1.0 - share), b * share);
            let whole = a + b;
            let place = (from * a + to * b) / whole.max(1e-6);
            (whole, place)
        };
        let (hang, from_shoulder) = part(
            self.hang,
            self.from_shoulder,
            other.hang,
            other.from_shoulder,
        );
        let (rest, from_hips) = part(self.rest, self.from_hips, other.rest, other.from_hips);
        let (show, from_chest) = part(self.show, self.from_chest, other.show, other.from_chest);
        let (grasp, point) = part(self.grasp, self.point, other.grasp, other.point);
        Self {
            hang,
            from_shoulder,
            rest,
            from_hips,
            show,
            from_chest,
            grasp,
            point,
            elbow: self.elbow.mix(other.elbow, share),
            soft: self.soft.mix(other.soft, share),
        }
    }
}

impl Turn {
    pub const fn new(yaw: f32, pitch: f32, roll: f32) -> Self {
        Self { yaw, pitch, roll }
    }

    /// Both turns together, value by value.
    pub fn and(self, more: Self) -> Self {
        Self::new(
            self.yaw + more.yaw,
            self.pitch + more.pitch,
            self.roll + more.roll,
        )
    }

    fn rotation(self) -> Quat {
        Quat::from_rotation_y(self.yaw.to_radians())
            * Quat::from_rotation_x(self.pitch.to_radians())
            * Quat::from_rotation_z(self.roll.to_radians())
    }

    fn part(self, share: f32) -> Quat {
        Self::default().mix(self, share).rotation()
    }
}

/// The mirror image of a turn and of a point, for the other side of the body.
fn mirror(turn: Quat) -> Quat {
    Quat::from_xyzw(turn.x, -turn.y, -turn.z, turn.w)
}
fn mirrored(point: Vec3) -> Vec3 {
    Vec3::new(-point.x, point.y, point.z)
}

/// The rest skeleton that the poses are made on.
pub struct Skeleton {
    place: Vec<Vec3>,
    frame: Vec<Quat>,
}

fn joint(name: &str) -> usize {
    UAL1_JOINT_NAMES
        .iter()
        .position(|joint| *joint == name)
        .expect("a joint of the library")
}

/// From the wrist to the middle of the palm.
const PALM: f32 = 0.085;

/// A pose while it is solved: the turn of each joint from the rest pose, and its place.
struct Solved {
    turn: Vec<Quat>,
    place: Vec<Vec3>,
}

impl Skeleton {
    pub fn new(profile: &Ual1Profile) -> Self {
        let rest = |matrix: &Mat4| {
            (
                matrix.w_axis.truncate(),
                Quat::from_mat4(matrix).normalize(),
            )
        };
        let (place, frame) = profile.source_rest_global.iter().map(rest).unzip();
        Self { place, frame }
    }

    /// Turn a joint, and put it at the end of its parent.
    fn set(&self, solved: &mut Solved, index: usize, turn: Quat) {
        let parent = UAL1_JOINT_PARENTS[index].map_or(0, |parent| parent as usize);
        solved.turn[index] = turn.normalize();
        if index != parent && index != joint("pelvis") {
            let bone = self.place[index] - self.place[parent];
            solved.place[index] = solved.place[parent] + solved.turn[parent] * bone;
        }
    }

    fn length(&self, from: usize, to: usize) -> f32 {
        self.place[from].distance(self.place[to])
    }

    /// The local transforms of all canonical joints.
    pub fn solve(&self, pose: &Pose) -> Vec<LocalTransform> {
        let mut solved = Solved {
            turn: vec![Quat::IDENTITY; UAL1_JOINT_COUNT],
            place: self.place.clone(),
        };
        let pelvis = joint("pelvis");
        let hips = pose.hips.rotation();
        // The pelvis turns about the middle between the hip joints.
        let middle = (self.place[joint("thigh_l")] + self.place[joint("thigh_r")]) * 0.5;
        solved.place[pelvis] = middle + pose.shift + hips * (self.place[pelvis] - middle);
        self.set(&mut solved, pelvis, hips);
        let mut chest = hips;
        for (name, share) in [("spine_01", 0.28), ("spine_02", 0.36), ("spine_03", 0.36)] {
            chest *= pose.spine.part(share);
            self.set(&mut solved, joint(name), chest);
        }
        let head = pose.head.rotation();
        self.set(&mut solved, joint("neck_01"), chest.slerp(head, 0.45));
        self.set(&mut solved, joint("Head"), head);
        for (side, name) in [(&pose.left, "l"), (&pose.right, "r")] {
            self.arm(&mut solved, side, name);
            self.leg(&mut solved, side, name);
        }
        // The whole body stands somewhere and faces somewhere. The root of the rig stays.
        let face = Quat::from_rotation_y(pose.face.to_radians());
        for index in pelvis..UAL1_JOINT_COUNT {
            solved.turn[index] = face * solved.turn[index];
            solved.place[index] = pose.place + face * solved.place[index];
        }
        (0..UAL1_JOINT_COUNT)
            .map(|index| {
                let global = |index: usize| (solved.turn[index] * self.frame[index]).normalize();
                let (origin, parent) = match UAL1_JOINT_PARENTS[index] {
                    Some(parent) => (solved.place[parent as usize], global(parent as usize)),
                    None => (Vec3::ZERO, Quat::IDENTITY),
                };
                LocalTransform {
                    translation: parent.inverse() * (solved.place[index] - origin),
                    rotation: (parent.inverse() * global(index)).normalize(),
                    scale: Vec3::ONE,
                }
            })
            .collect()
    }

    /// The turn from the rest pose of a joint of the left side, for a joint of either side.
    fn sided(turn: Quat, side: &str) -> Quat {
        if side == "l" { turn } else { mirror(turn) }
    }

    fn arm(&self, solved: &mut Solved, side: &Side, name: &str) {
        let at = |base: &str| joint(&format!("{base}_{name}"));
        let left = |base: &str| joint(&format!("{base}_l"));
        // Work on the left side. The other side is its mirror image.
        let image = |point: Vec3| if name == "l" { point } else { mirrored(point) };
        let turned = |turn: Quat| Self::sided(turn, name);
        let chest = turned(solved.turn[joint("spine_03")]);
        // The collar bone turns about the axis across it and about the vertical one.
        let collar = left("clavicle");
        let bone = self.frame[collar];
        let lift = Quat::from_rotation_x(side.shoulder.up.to_radians());
        let push = Quat::from_rotation_z(-side.shoulder.front.to_radians());
        let clavicle = chest * (bone * lift * push * bone.inverse());
        self.set(solved, at("clavicle"), turned(clavicle));
        self.set(solved, at("upperarm"), Quat::IDENTITY);

        let shoulder = image(solved.place[at("upperarm")]);
        let hips = turned(solved.turn[joint("pelvis")]);
        // A hanging arm turns with the chest and does not lean with it.
        let front = chest * Vec3::Z;
        let facing = Quat::from_rotation_y(front.x.atan2(front.z));
        let point = image(side.arm.point);
        let palm = point - (point - shoulder).normalize_or_zero() * PALM;
        let wrist = side.arm.grasp * palm
            + side.arm.hang * (shoulder + facing * side.arm.from_shoulder)
            + side.arm.rest * (image(solved.place[joint("pelvis")]) + hips * side.arm.from_hips)
            + side.arm.show * (image(solved.place[joint("neck_01")]) + chest * side.arm.from_chest);
        let (upper, lower) = (left("upperarm"), left("lowerarm"));
        let bones = [self.length(upper, lower), self.length(lower, left("hand"))];
        let out = side.arm.elbow.to_radians();
        // An elbow lies behind a hand that hangs, below one that reaches forward, and before a raised
        // one: always across the arm and turned out by the same angle.
        let line = facing.inverse() * (wrist - shoulder).normalize_or(Vec3::NEG_Y);
        let across = Vec3::X.cross(line) + Vec3::new(0.0, -0.15, -0.10);
        let free = Vec3::new(out.sin(), 0.0, -out.cos());
        let pole = Vec3::X * out.sin() + across.normalize_or(Vec3::NEG_Z) * out.cos();
        let pole = facing * free.lerp(pole, side.arm.grasp);
        let away = wrist - shoulder;
        let away = away * 1.0.mix(softly(away.length(), bones), side.arm.soft);
        let [first, second, hinge] = reach(away, bones, pole);
        let turn = |bone: Vec3, joint: usize| frame(hinge, bone) * self.frame[joint].inverse();
        self.set(solved, at("upperarm"), turned(turn(first, upper)));
        self.set(solved, at("lowerarm"), turned(turn(second, lower)));

        // The X axis of the hand points out of the palm, and its Z axis to the thumb.
        let hand = &side.hand;
        let palm = Quat::from_rotation_y(hand.pronation.to_radians())
            * Quat::from_rotation_z(-hand.flex.to_radians())
            * Quat::from_rotation_x(hand.tilt.to_radians());
        let wrist = left("hand");
        let mut global = frame(hinge, second) * palm;
        if side.arm.rest > 0.0 {
            // A hand that rests on the hips turns with them. The chest turns the forearm about it.
            let [pelvis, collar] = [joint("pelvis"), upper].map(|index| self.place[index]);
            let front = hips * Vec3::Z;
            let facing = Quat::from_rotation_y(front.x.atan2(front.z));
            let away = hips * (side.arm.from_hips - (collar - pelvis));
            let [_, second, hinge] = reach(away, bones, facing * free);
            global = global.slerp(frame(hinge, second) * palm, side.arm.rest);
        }
        let hand_turn = global * self.frame[wrist].inverse();
        self.set(solved, at("hand"), turned(hand_turn));
        for (finger, (curl, fan)) in ["index", "middle", "ring", "pinky"]
            .into_iter()
            .zip(hand.curl.into_iter().zip([1.0, 0.2, -0.5, -1.2]))
        {
            let mut parent = hand_turn;
            for (part, most) in [("01", 78.0), ("02", 95.0), ("03", 62.0), ("04_leaf", 0.0)] {
                let own = left(&format!("{finger}_{part}"));
                let frame = self.frame[own];
                let bend = Quat::from_rotation_x((most * curl).to_radians());
                let fan = if part == "01" { fan * hand.spread } else { 0.0 };
                let fan = Quat::from_axis_angle(self.frame[wrist] * Vec3::X, fan.to_radians());
                parent *= fan * (frame * bend * frame.inverse());
                self.set(solved, at(&format!("{finger}_{part}")), turned(parent));
            }
        }
        let mut parent = hand_turn;
        for (part, bend, across) in [
            ("01", 18.0, 34.0),
            ("02", 38.0, 0.0),
            ("03", 48.0, 0.0),
            ("04_leaf", 0.0, 0.0),
        ] {
            let own = left(&format!("thumb_{part}"));
            let frame = self.frame[own];
            let bend = Quat::from_rotation_x((bend * hand.thumb).to_radians());
            let over = Quat::from_axis_angle(
                self.frame[wrist] * Vec3::Y,
                (across * hand.across).to_radians(),
            );
            parent *= over * (frame * bend * frame.inverse());
            self.set(solved, at(&format!("thumb_{part}")), turned(parent));
        }
    }

    fn leg(&self, solved: &mut Solved, side: &Side, name: &str) {
        let at = |base: &str| joint(&format!("{base}_{name}"));
        let left = |base: &str| joint(&format!("{base}_l"));
        let image = |point: Vec3| if name == "l" { point } else { mirrored(point) };
        let turned = |turn: Quat| Self::sided(turn, name);
        let foot = &side.foot;
        let (thigh, calf, ankle, ball) = (left("thigh"), left("calf"), left("foot"), left("ball"));
        let yaw = Quat::from_rotation_y(foot.yaw.to_radians());
        let sole = yaw * Quat::from_rotation_x(foot.heel.to_radians());
        // The heel lies behind and below the ankle. The foot stands on its flat sole, or it
        // turns about the ball or the heel, whichever stays on the ground.
        let heel = Vec3::new(self.place[ankle].x, 0.0, self.place[ankle].z - 0.045);
        let stand = Vec3::new(foot.out, foot.up, foot.front - 0.045);
        let pivot = if foot.heel >= 0.0 {
            self.place[ball].with_y(0.0) - heel
        } else {
            Vec3::ZERO
        };
        let place = stand + yaw * pivot + sole * (self.place[ankle] - heel - pivot);

        self.set(solved, at("thigh"), Quat::IDENTITY);
        let hip = image(solved.place[at("thigh")]);
        let bones = [self.length(thigh, calf), self.length(calf, ankle)];
        let front = (foot.yaw + foot.knee).to_radians();
        let pole = Vec3::new(front.sin(), 0.0, front.cos());
        let [first, second, hinge] = reach(place - hip, bones, pole);
        let turn = |bone: Vec3, joint: usize| frame(hinge, bone) * self.frame[joint].inverse();
        self.set(solved, at("thigh"), turned(turn(first, thigh)));
        self.set(solved, at("calf"), turned(turn(second, calf)));
        self.set(solved, at("foot"), turned(sole));
        // The toes stay flat while the heel rises.
        let toes = if foot.heel >= 0.0 { yaw } else { sole };
        self.set(solved, at("ball"), turned(toes));
        self.set(solved, at("ball_leaf"), turned(toes));
    }
}

/// The frame of a bone of a limb: Y along the bone, and X the axis about which its end bends.
fn frame(hinge: Vec3, bone: Vec3) -> Quat {
    let [x, y, z] = [hinge, bone, hinge.cross(bone)].map(|axis| axis.extend(0.0));
    Quat::from_mat4(&Mat4::from_cols(x, y, z, Vec3::ZERO.extend(1.0))).normalize()
}

/// The part of its way that a limb goes when it gets straight slowly: the last of its length takes the more
/// way, the straighter it is.
fn softly(way: f32, [a, b]: [f32; 2]) -> f32 {
    let last = 0.06 * (a + b);
    let more = way - (a + b - last);
    if more <= 0.0 {
        return 1.0;
    }
    (a + b - last * (-more / last).exp()) / way
}

/// The directions of two bones that end at `away`, with the joint between them toward `pole`,
/// and the axis about which that joint bends.
fn reach(away: Vec3, [a, b]: [f32; 2], pole: Vec3) -> [Vec3; 3] {
    let distance = away.length().clamp((a - b).abs() + 1e-3, (a + b) * 0.9995);
    let line = away.normalize_or(Vec3::NEG_Y);
    let hinge = pole.cross(line).normalize_or(Vec3::X);
    let forward = hinge.cross(line);
    let part = |own: f32, other: f32| {
        let cos = (own * own + distance * distance - other * other) / (2.0 * own * distance);
        let cos = cos.clamp(-1.0, 1.0);
        (cos, (1.0 - cos * cos).sqrt())
    };
    let (cos, sin) = part(a, b);
    let first = line * cos - forward * sin;
    let (cos, sin) = part(b, a);
    [first, line * cos + forward * sin, hinge]
}

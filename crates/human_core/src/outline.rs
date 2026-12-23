//! Arms that keep out of the body and its clothes.
//!
//! A clip is made on one body. On a wide one, or in a coat, hanging hands sink into the hips. The
//! outline knows how far the dressed body reaches around the trunk and the thighs, and moves an arm that is
//! inside until it lies on the surface. A clip can rely on it: a hand that is written a little inside the waist rests at the
//! belt of each human.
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
/// Clothes that stand off further than this give way to a hand.
const GIVE: f32 = 0.045;
/// The furthest that a hand moves. A clip that needs more was not made for this body.
const FURTHEST: f32 = 0.20;
/// A vertex belongs to a tube when its joints have this share of it.
const SHARE: f32 = 0.35;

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

/// The joints of a hand with the thickness of the flesh around each one, in meters.
const HAND: [(&str, f32); 7] = [
    ("hand", 0.032),
    ("index_01", 0.017),
    ("middle_01", 0.017),
    ("pinky_01", 0.017),
    ("middle_02", 0.013),
    ("middle_04_leaf", 0.010),
    ("thumb_03", 0.013),
];
/// The end of the sleeve on the way from the elbow to the wrist, and its radius.
const CUFF: (f32, f32) = (0.82, 0.046);
const ELBOW: f32 = 0.048;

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

/// The distances of the surface from the axis of one tube, in the rest pose.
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
    reach: Vec<f32>,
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
    hand: Vec<(usize, f32)>,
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
            tube.close();
            for (reach, cloth) in tube.reach.iter_mut().zip(&clothes.reach) {
                *reach = cloth.clamp(*reach, *reach + GIVE);
            }
            tube.smooth();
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
                reach: vec![0.0; ROWS * SECTORS],
            });
        }
        let arms = ["l", "r"].map(|side| {
            let own = |name: &str| joint(&format!("{name}_{side}"));
            Arm {
                collar: own("clavicle"),
                shoulder: own("upperarm"),
                elbow: own("lowerarm"),
                wrist: own("hand"),
                hand: HAND.map(|(name, radius)| (own(name), radius)).to_vec(),
            }
        });
        Some(Self { tubes, rest, arms })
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
    pub fn clear(&self, locals: &mut [LocalTransform]) {
        if locals.len() < UAL1_JOINT_COUNT {
            return;
        }
        let mut pose: Vec<Frame> = Vec::with_capacity(UAL1_JOINT_COUNT);
        for (index, local) in locals[..UAL1_JOINT_COUNT].iter().enumerate() {
            let own = Frame {
                turn: local.rotation,
                place: local.translation,
            };
            pose.push(match UAL1_JOINT_PARENTS[index] {
                Some(parent) => {
                    let parent = pose[parent as usize];
                    Frame {
                        turn: parent.turn * own.turn,
                        place: parent.place + parent.turn * own.place,
                    }
                }
                None => own,
            });
        }
        for arm in &self.arms {
            let [shoulder, elbow, wrist] =
                [arm.shoulder, arm.elbow, arm.wrist].map(|index| pose[index].place);
            let points: Vec<(Vec3, f32)> = arm
                .hand
                .iter()
                .map(|(index, radius)| (pose[*index].place, *radius))
                .chain([(elbow.lerp(wrist, CUFF.0), CUFF.1)])
                .collect();
            // Move the hand as it is, until the last of its parts is out.
            let mut way = Vec3::ZERO;
            for _ in 0..5 {
                let push = points
                    .iter()
                    .map(|(point, radius)| self.push(*point + way, *radius, &pose))
                    .fold(Vec3::ZERO, longer);
                if push.length_squared() < 1e-8 {
                    break;
                }
                way = (way + push).clamp_length_max(FURTHEST);
            }
            let aside = self.push(elbow, ELBOW, &pose);
            if way == Vec3::ZERO && aside == Vec3::ZERO {
                continue;
            }
            let away = wrist + way - shoulder;
            // The elbow turns about the line from the shoulder to the wrist.
            let line = away.normalize_or_zero();
            let pole = (elbow + longer(aside, way * 0.5) - shoulder).reject_from_normalized(line);
            let hinge = match pole.try_normalize() {
                Some(pole) => pole.cross(line),
                None => pose[arm.shoulder].turn * Vec3::X,
            };
            let bones = [elbow - shoulder, wrist - elbow];
            let lengths = bones.map(Vec3::length);
            let Some([upper, lower]) = bend(
                away,
                lengths,
                bones.map(|bone| bone.normalize_or_zero()),
                hinge,
            ) else {
                continue;
            };
            let upper = upper * pose[arm.shoulder].turn;
            let lower = lower * pose[arm.elbow].turn;
            locals[arm.shoulder].rotation = (pose[arm.collar].turn.inverse() * upper).normalize();
            locals[arm.elbow].rotation = (upper.inverse() * lower).normalize();
            locals[arm.wrist].rotation = (lower.inverse() * pose[arm.wrist].turn).normalize();
        }
    }

    /// How far a ball must move to come out of the outline of a posed body.
    fn push(&self, point: Vec3, radius: f32, pose: &[Frame]) -> Vec3 {
        self.tubes
            .iter()
            .map(|tube| tube.push(point, radius, &self.rest, pose))
            .fold(Vec3::ZERO, longer)
    }
}

fn longer(a: Vec3, b: Vec3) -> Vec3 {
    if b.length_squared() > a.length_squared() {
        b
    } else {
        a
    }
}

impl Tube {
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
            let cell = &mut self.reach[row as usize * SECTORS + sector];
            *cell = cell.max(distance);
        }
    }

    /// Fill the cells without a vertex from their neighbours.
    fn close(&mut self) {
        for _ in 0..SECTORS {
            let old = self.reach.clone();
            for (cell, reach) in self.reach.iter_mut().enumerate() {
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

    fn smooth(&mut self) {
        let old = self.reach.clone();
        for (cell, reach) in self.reach.iter_mut().enumerate() {
            let (row, sector) = (cell / SECTORS, cell % SECTORS);
            let beside = |step: usize| old[row * SECTORS + (sector + step) % SECTORS];
            *reach = 0.5 * *reach + 0.25 * (beside(1) + beside(SECTORS - 1));
        }
    }

    /// The reach at a place between the cells.
    fn at(&self, along: f32, way: Vec2) -> f32 {
        let row = (along * ROWS as f32 - 0.5).clamp(0.0, (ROWS - 1) as f32);
        let sector = Self::sector(way) - 0.5 + SECTORS as f32;
        let (r, s) = (row as usize, sector as usize);
        let mix = |row: usize| {
            let cell = |sector: usize| self.reach[row * SECTORS + sector % SECTORS];
            cell(s) + (cell(s + 1) - cell(s)) * sector.fract()
        };
        let next = (r + 1).min(ROWS - 1);
        mix(r) + (mix(next) - mix(r)) * row.fract()
    }

    fn push(&self, point: Vec3, radius: f32, rest: &[Frame], pose: &[Frame]) -> Vec3 {
        // The place of the point at rest, as each joint of the tube carries it.
        let back = |index: usize| {
            let (rest, pose) = (rest[index], pose[index]);
            rest.place + rest.turn * (pose.turn.inverse() * (point - pose.place))
        };
        let last = self.joints.len() - 1;
        let guess = self.around(back(self.joints[last / 2].0)).0;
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
        let depth = (self.at(along, way) + radius - distance) * (1.0 - (past / 0.12).min(1.0));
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
            reach: vec![0.0; ROWS * SECTORS],
        };
        for step in 0..4000 {
            let angle = step as f32 * 0.37;
            let height = (step % 97) as f32 / 97.0;
            tube.widen(Vec3::new(0.2 * angle.cos(), height, 0.2 * angle.sin()));
        }
        tube.close();
        tube.smooth();
        let rest = Frame {
            turn: Quat::IDENTITY,
            place: Vec3::ZERO,
        };
        (tube, rest)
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
            let push = tube.push(point, 0.03, &[rest], &[pose]);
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
        let push = |point: Vec3| tube.push(point, 0.03, &[rest], &[rest]).length();
        assert_eq!(push(Vec3::new(0.24, 0.5, 0.0)), 0.0);
        let [end, past, far] = [1.0, 1.06, 1.13].map(|y| push(Vec3::new(0.1, y, 0.0)));
        assert!(end > past && past > 0.0 && far == 0.0, "{end} {past} {far}");
    }
}

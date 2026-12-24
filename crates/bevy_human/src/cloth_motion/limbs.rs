//! The parts of the body that moving cloth touches.
//!
//! Each part is a round shape about a bone: a map gives the distance of the surface from the
//! bone for each direction and each place along it, with a rounded end on both sides. The map
//! comes from the body and from the clothes under the moving garment, so cloth lies on the
//! trousers and the boots as they are, and a test costs a few reads. The shader has the same
//! rules as [`Limb::below`].
use bevy::{prelude::*, render::render_resource::ShaderType};
use human_core::rig::{FittedRig, Influence};
use std::f32::consts::{FRAC_PI_2, TAU};

/// The directions around a bone, the rows over a rounded end, and those along the bone.
pub(super) const TURNS: usize = 24;
pub(super) const CAP: usize = 4;
pub(super) const SHAFT: usize = 12;
pub(super) const ROWS: usize = 2 * CAP + SHAFT + 1;
/// The most parts. The shader has the same number.
pub(super) const MOST_LIMBS: usize = 16;
/// The most soft joints of a rig.
pub(super) const MOST_SOFT: usize = 12;
/// The greatest distance in a map for the shader, in meters.
pub(super) const RANGE: f32 = 1.0;

/// A part of the body: the bone at its start and at its end, and other bones that move it.
struct Part {
    from: &'static str,
    to: &'static str,
    also: &'static [&'static str],
    /// Where the part has no bone at its end: how far it goes up, in meters.
    up: f32,
}

const fn part(from: &'static str, to: &'static str, also: &'static [&'static str]) -> Part {
    Part {
        from,
        to,
        also,
        up: 0.0,
    }
}

/// The parts of the body with the joints of UAL1. A joint without a part belongs to the part of
/// the joint above it.
const PARTS: [Part; MOST_LIMBS] = [
    part("pelvis", "spine_02", &["spine_01"]),
    part(
        "spine_02",
        "neck_01",
        &["spine_03", "clavicle_l", "clavicle_r"],
    ),
    part("neck_01", "Head", &[]),
    Part {
        from: "Head",
        to: "",
        also: &[],
        up: 0.1,
    },
    part("upperarm_l", "lowerarm_l", &[]),
    part("lowerarm_l", "hand_l", &[]),
    part("hand_l", "middle_02_l", &[]),
    part("upperarm_r", "lowerarm_r", &[]),
    part("lowerarm_r", "hand_r", &[]),
    part("hand_r", "middle_02_r", &[]),
    part("thigh_l", "calf_l", &[]),
    part("calf_l", "foot_l", &[]),
    part("foot_l", "ball_l", &[]),
    part("thigh_r", "calf_r", &[]),
    part("calf_r", "foot_r", &[]),
    part("foot_r", "ball_r", &[]),
];

/// Bends that show how the skin and the clothes fold at the joints: a long step, and a deep bend.
/// A turn in degrees at the start of a bone: forward, or backward where it is negative.
const BENDS: [&[(&str, f32)]; 2] = [
    &[
        ("thigh_l", 50.0),
        ("calf_l", -70.0),
        ("thigh_r", -20.0),
        ("calf_r", -45.0),
        ("lowerarm_l", 70.0),
        ("lowerarm_r", 70.0),
    ],
    &[
        ("thigh_l", 85.0),
        ("calf_l", -115.0),
        ("thigh_r", 85.0),
        ("calf_r", -115.0),
        ("lowerarm_l", 110.0),
        ("lowerarm_r", 110.0),
    ],
];
/// The most that a map grows for these folds, in meters.
const FOLDS: f32 = 0.02;

/// The skin matrices of all joints in a bend. The joints that shape the skin follow the others.
fn bent(rig: &FittedRig, bend: &[(&str, f32)]) -> Vec<Mat4> {
    let place = |joint: usize| rig.rest_globals[joint].transform_point3(Vec3::ZERO);
    let turned = rig.bones.iter().enumerate().map(|(i, bone)| {
        let mut local = bone.rest_local;
        let child = rig.bones.iter().position(|b| b.parent == Some(i as _));
        if let Some((_, turn)) = bend.iter().find(|(name, _)| *name == bone.name)
            && let Some(child) = child
        {
            let axis = (place(child) - place(i)).cross(Vec3::Z);
            let turn = Quat::from_axis_angle(axis.normalize_or(Vec3::NEG_X), turn.to_radians());
            let above = bone.parent.map(|p| rig.rest_globals[p as usize]);
            let above = above.map_or(Quat::IDENTITY, |m| m.to_scale_rotation_translation().1);
            local.rotation = (above.inverse() * turn * above * local.rotation).normalize();
        }
        local
    });
    let globals = rig.globals(&turned.collect::<Vec<_>>()).into_iter();
    globals
        .zip(&rig.inverse_binds)
        .map(|(global, bind)| global * *bind)
        .collect()
}

/// A surface in the rest pose, with the bone influences of its vertices.
#[derive(Clone, Copy)]
pub(super) struct Skin<'a> {
    pub places: &'a [Vec3],
    pub weights: &'a [Vec<Influence>],
    pub indices: &'a [u32],
}

/// Where a part of the body lies at rest. Its own Y axis goes along the bone.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limb {
    pub joint: u32,
    pub origin: Vec3,
    pub turn: Quat,
    pub length: f32,
}

/// The parts of the body that a rig has.
pub(super) struct Limbs {
    pub list: Vec<Limb>,
    /// The share of each part in the skin of each joint.
    of_joint: Vec<[f32; MOST_LIMBS]>,
    /// The skin matrices of the joints in some bends.
    bends: Vec<Vec<Mat4>>,
    /// The soft joints, and the joint above each of them.
    pub soft: Vec<[u32; 2]>,
}

/// The shares of a joint that has the skin of one part.
fn alone(limb: usize) -> [f32; MOST_LIMBS] {
    std::array::from_fn(|k| if k == limb { 1.0 } else { 0.0 })
}

/// The surface of the parts for one garment: [`TURNS`] by [`ROWS`] distances for each part.
pub(super) struct Shape {
    pub maps: Vec<f32>,
    /// The soft joint that moves the surface at each distance: its place in [`Limbs::soft`], and its
    /// share of the skin.
    pub soft: Vec<(u8, f32)>,
    /// The greatest distance in each map. It is 0 for a part without a surface.
    pub most: Vec<f32>,
}

/// The nearest surface of a part.
#[derive(Clone, Copy, Debug)]
pub(super) struct Below {
    /// How far a place is above the surface, negative inside.
    pub height: f32,
    pub normal: Vec3,
}

impl Limbs {
    pub fn new(rig: &FittedRig) -> Self {
        let joint = |name: &str| rig.bones.iter().position(|bone| bone.name == name);
        let place = |joint: usize| rig.rest_globals[joint].transform_point3(Vec3::ZERO);
        let mut list = Vec::new();
        let mut named = vec![None; rig.bones.len()];
        for part in &PARTS {
            let Some(from) = joint(part.from) else {
                continue;
            };
            let origin = place(from);
            let end = match joint(part.to) {
                Some(to) => place(to),
                None if part.up > 0.0 => origin + Vec3::Y * part.up,
                None => continue,
            };
            let way = end - origin;
            let length = way.length();
            if !length.is_finite() || length < 0.01 {
                continue;
            }
            for name in part.also.iter().chain([&part.from]) {
                if let Some(joint) = joint(name) {
                    named[joint] = Some(list.len());
                }
            }
            list.push(Limb {
                joint: from as u32,
                origin,
                turn: Quat::from_rotation_arc(Vec3::Y, way / length),
                length,
            });
        }
        // A joint without a part goes with the joint above it. A helper lies between the bone above
        // its joint and the one below it, and so does its skin. Both come before it in the list.
        let helpers = rig.helpers();
        let mut of_joint = Vec::<[f32; MOST_LIMBS]>::with_capacity(rig.bones.len());
        for (i, (bone, named)) in rig.bones.iter().zip(&named).enumerate() {
            let above = bone.parent.map(|p| of_joint[p as usize]);
            let above = above.unwrap_or_default();
            let helper = helpers.iter().find(|helper| helper.joint == i);
            of_joint.push(match (named, helper) {
                (Some(limb), _) => alone(*limb),
                (None, Some(helper)) => {
                    let below = of_joint[helper.driver];
                    std::array::from_fn(|k| above[k] + (below[k] - above[k]) * helper.bend())
                }
                _ => above,
            });
        }
        let soft = rig.soft_joints().into_iter().take(MOST_SOFT);
        let soft = soft.filter_map(|soft| Some([soft.joint as u32, rig.bones[soft.joint].parent?]));
        Self {
            list,
            of_joint,
            bends: BENDS.iter().map(|bend| bent(rig, bend)).collect(),
            soft: soft.collect(),
        }
    }

    /// The nearest point on the bones, for the way out of the body.
    pub fn axis(&self, place: Vec3) -> Vec3 {
        let nearest = self.list.iter().map(|limb| {
            let along = (place - limb.origin).dot(limb.turn * Vec3::Y);
            limb.origin + limb.turn * Vec3::Y * along.clamp(0.0, limb.length)
        });
        nearest
            .min_by(|a, b| {
                let far = |p: &Vec3| p.distance_squared(place);
                far(a).total_cmp(&far(b))
            })
            .unwrap_or(Vec3::ZERO)
    }

    /// Find the points of a surface, a centimeter apart, once for each part of the body that they
    /// belong to. They leave no gap in a map. With `bends` also in each bend, where they are only
    /// what lies between two parts: the rest does not change.
    pub fn points(&self, skin: Skin, bends: bool) -> Points {
        let skin = Shares::new(self, skin);
        let all = skin.indices.as_chunks::<3>().0;
        let triangle = |t: &[u32; 3]| t.map(|i| i as usize);
        // Two parts share the skin at a joint. A fold belongs to one of them.
        let whole = all.iter().map(triangle).collect::<Vec<_>>();
        let rest = self.visit(&skin, &whole, skin.places, None, 0.35);
        let folds = whole.iter().filter(|t| t.iter().any(|v| skin.between(*v)));
        let folds = folds.copied().collect::<Vec<_>>();
        let mut used = vec![false; skin.places.len()];
        for vertex in folds.iter().flatten() {
            used[*vertex] = true;
        }
        let bends = self.bends.iter().filter(|_| bends).map(|bend| {
            // The places in the bend, and what brings them to the rest place of each part.
            let places = (used.iter().zip(skin.places)).zip(skin.weights);
            let places = places.map(|((used, place), weights)| {
                if !used {
                    return Vec3::ZERO;
                }
                let sum = weights.iter().map(|w| w.weight).sum::<f32>().max(1e-6);
                let parts = weights.iter();
                let parts =
                    parts.map(|w| bend[w.bone as usize].transform_point3(*place) * w.weight);
                parts.sum::<Vec3>() / sum
            });
            let back = self.list.iter();
            let back = back.map(|limb| bend[limb.joint as usize].inverse());
            let back = back.collect::<Vec<_>>();
            self.visit(&skin, &folds, &places.collect::<Vec<_>>(), Some(&back), 0.5)
        });
        Points {
            bends: bends.collect(),
            rest,
        }
    }

    /// The points of some triangles that have at least this share in a part.
    fn visit(
        &self,
        skin: &Shares,
        triangles: &[[usize; 3]],
        places: &[Vec3],
        back: Option<&[Mat4]>,
        least: f32,
    ) -> Vec<Point> {
        let mut points = Vec::with_capacity(places.len());
        let mut add = |place: Vec3, parts: u16, soft: (u8, f32), share: &dyn Fn(usize) -> f32| {
            let mut left = parts;
            while left != 0 {
                let k = left.trailing_zeros() as usize;
                left &= left - 1;
                if share(k) >= least {
                    let place = back.map_or(place, |back| back[k].transform_point3(place));
                    let at = self.list[k].at(place);
                    let turn = (at.turn + 0.5) as usize % TURNS;
                    let texel = (k * ROWS + (at.row + 0.5) as usize) * TURNS + turn;
                    points.push(Point {
                        texel: texel as u32,
                        turn: at.turn,
                        row: at.row,
                        radius: at.radius,
                        soft,
                    });
                }
            }
        };
        let mut seen = vec![false; places.len()];
        for ids in triangles {
            for v in *ids {
                if !std::mem::replace(&mut seen[v], true) {
                    add(places[v], skin.parts[v], skin.softs[v], &|k| {
                        skin.shares[v][k]
                    });
                }
            }
            let [a, b, c] = ids.map(|i| places[i]);
            let long = a.distance(b).max(b.distance(c)).max(c.distance(a));
            let steps = ((long / 0.01).ceil() as usize).clamp(1, 12);
            if steps == 1 {
                continue;
            }
            let parts = ids.iter().fold(0, |all, v| all | skin.parts[*v]);
            // Two soft joints share no triangle, or nearly none.
            let soft = ids.map(|i| skin.softs[i]);
            let main = soft.iter();
            let main = main.fold(soft[0], |a, b| if b.1 > a.1 { *b } else { a });
            for i in 0..=steps {
                for j in 0..=steps - i {
                    // The corners are vertices.
                    if i == steps || j == steps || i + j == 0 {
                        continue;
                    }
                    let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
                    let w = [1.0 - u - v, u, v];
                    let sum = soft.iter().zip(&w).filter(|(s, _)| s.0 == main.0);
                    let soft = (main.0, sum.map(|(s, w)| s.1 * w).sum::<f32>());
                    let place = a * w[0] + b * w[1] + c * w[2];
                    let share = |k: usize| (0..3).map(|n| skin.shares[ids[n]][k] * w[n]).sum();
                    add(place, parts, soft, &share);
                }
            }
        }
        points
    }

    /// Measure the parts under a garment. `under` are the surfaces of the lower layers, and `over`
    /// those of the upper ones. Boots go over trousers and still stand under the hem of a skirt,
    /// so what an upper layer has inside of the garment at rest counts too.
    pub fn shape(&self, garment: &Points, under: &[&Points], over: &[&Points]) -> Shape {
        let texels = TURNS * ROWS;
        let mut inside = vec![f32::INFINITY; self.list.len() * texels];
        if !over.is_empty() {
            for point in &garment.rest {
                let least = &mut inside[point.texel as usize];
                *least = least.min(point.radius);
            }
        }
        let layers = || {
            let under = under.iter().map(|points| (*points, true));
            under.chain(over.iter().map(|points| (*points, false)))
        };
        let counts = |point: &Point, all: bool| all || point.radius < inside[point.texel as usize];
        let rest = || {
            layers().flat_map(|(points, all)| points.rest.iter().filter(move |p| counts(p, all)))
        };
        let mut maps = vec![0.0f32; self.list.len() * texels];
        let mut soft = vec![(0, 0.0); maps.len()];
        for point in rest() {
            let i = point.texel as usize;
            if point.radius > maps[i] {
                maps[i] = point.radius;
                soft[i] = point.soft;
            }
        }
        for (map, soft) in maps.chunks(texels).zip(soft.chunks_mut(texels)) {
            fill_soft(map, soft);
        }
        maps.chunks_mut(texels).for_each(complete);
        // A bow of laces is narrower than a texel. Raise the four texels around it.
        for point in rest() {
            let map = &mut maps[point.texel as usize / texels * texels..][..texels];
            let (ids, parts) = corners(point.turn, point.row);
            let surface = ids.iter().zip(&parts).map(|(i, w)| map[*i] * w);
            let miss = point.radius - surface.sum::<f32>();
            if miss > NARROW {
                // All directions meet at the two poles.
                let sides = TURNS..(ROWS - 1) * TURNS;
                for i in ids.into_iter().filter(|i| sides.contains(i)) {
                    map[i] += miss;
                }
            }
        }
        // The skin and the clothes fold out of their rest shape where a joint bends.
        let still = maps.clone();
        for bend in 0..self.bends.len() {
            for (points, all) in layers() {
                for point in points.bends[bend].iter().filter(|p| counts(p, all)) {
                    let i = point.texel as usize;
                    maps[i] = maps[i].max(point.radius.min(still[i] + FOLDS));
                }
            }
        }
        maps.chunks_mut(texels).for_each(complete);
        let most = maps.chunks(texels);
        let most = most.map(|map| map.iter().copied().fold(0.0, f32::max));
        let most = most.collect();
        Shape { maps, soft, most }
    }
}

/// A point of a surface, seen from a part of the body that it belongs to.
#[derive(Clone, Copy)]
struct Point {
    /// The nearest texel in the maps of all parts.
    texel: u32,
    turn: f32,
    row: f32,
    radius: f32,
    /// The soft joint that moves it most, and its share.
    soft: (u8, f32),
}

/// The points of one surface at rest and in each bend. All garments that lie near it share them.
pub(super) struct Points {
    rest: Vec<Point>,
    bends: Vec<Vec<Point>>,
}

/// A surface with what its vertices have of the parts of the body.
struct Shares<'a> {
    skin: Skin<'a>,
    /// The share of each part in the weights of a vertex, and the parts with a share as bits.
    shares: Vec<[f32; MOST_LIMBS]>,
    parts: Vec<u16>,
    /// The soft joint that moves a vertex most, and its share.
    softs: Vec<(u8, f32)>,
}

impl<'a> std::ops::Deref for Shares<'a> {
    type Target = Skin<'a>;

    fn deref(&self) -> &Skin<'a> {
        &self.skin
    }
}

impl<'a> Shares<'a> {
    fn new(limbs: &Limbs, skin: Skin<'a>) -> Self {
        let mut soft_of = vec![None; limbs.of_joint.len()];
        for (i, [joint, _]) in (0u8..).zip(&limbs.soft) {
            soft_of[*joint as usize] = Some(i);
        }
        let softs = skin.weights.iter().map(|weights| {
            let all = weights
                .iter()
                .filter_map(|w| Some((soft_of[w.bone as usize]?, w.weight)));
            all.fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
        });
        let shares = skin.weights.iter().map(|weights| {
            let mut shares = [0.0f32; MOST_LIMBS];
            for w in weights {
                let own = limbs.of_joint.get(w.bone as usize).into_iter().flatten();
                for (share, own) in shares.iter_mut().zip(own) {
                    *share += own * w.weight;
                }
            }
            shares
        });
        let shares = shares.collect::<Vec<_>>();
        let parts = shares.iter().map(|shares| {
            let some = shares.iter().take(limbs.list.len()).enumerate();
            let some = some.filter(|(_, share)| **share > 0.0);
            some.fold(0, |parts, (k, _)| parts | 1 << k)
        });
        Self {
            parts: parts.collect(),
            softs: softs.collect(),
            shares,
            skin,
        }
    }

    /// Whether a vertex lies between two parts.
    fn between(&self, vertex: usize) -> bool {
        self.shares[vertex].iter().fold(0.0, |a, b| f32::max(a, *b)) < 0.98
    }
}

/// How far something stands out between the texels before a map takes it in, in meters.
const NARROW: f32 = 0.004;

/// The four texels around a place in a map, and their shares.
fn corners(turn: f32, row: f32) -> ([usize; 4], [f32; 4]) {
    let (t, r) = (turn as usize % TURNS, (row as usize).min(ROWS - 2));
    let (x, y) = (turn - turn.floor(), row - r as f32);
    let next = (t + 1) % TURNS;
    (
        [t, next, t + TURNS, next + TURNS].map(|i| r * TURNS + i),
        [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y],
    )
}

/// Give the texels without a surface the soft joint of a neighbor, with a smaller share.
fn fill_soft(map: &[f32], soft: &mut [(u8, f32)]) {
    let mut known = map.iter().map(|v| *v > 0.0).collect::<Vec<_>>();
    if !known.contains(&true) {
        return;
    }
    while known.contains(&false) {
        let (old, before) = (soft.to_vec(), known.clone());
        for i in (0..map.len()).filter(|i| !before[*i]) {
            let (row, turn) = (i / TURNS, i % TURNS);
            let beside = [turn + 1, turn + TURNS - 1].map(|t| row * TURNS + t % TURNS);
            let above = [row.saturating_sub(1), (row + 1).min(ROWS - 1)].map(|r| r * TURNS + turn);
            let near = beside.into_iter().chain(above).filter(|k| before[*k]);
            if let Some(k) = near.max_by(|a, b| old[*a].1.total_cmp(&old[*b].1)) {
                (soft[i], known[i]) = ((old[k].0, 0.8 * old[k].1), true);
            }
        }
    }
}

/// Fill the texels without a surface from their neighbors, and soften the steps between texels.
fn complete(map: &mut [f32]) {
    let around = |map: &[f32], i: usize| {
        let (row, turn) = (i / TURNS, i % TURNS);
        let beside = [turn + 1, turn + TURNS - 1].map(|t| map[row * TURNS + t % TURNS]);
        let above = [row.saturating_sub(1), (row + 1).min(ROWS - 1)];
        let above = above.map(|r| map[r * TURNS + turn]);
        let known = beside.into_iter().chain(above).filter(|v| *v > 0.0);
        let (sum, count) = known.fold((0.0, 0.0), |(sum, n), v| (sum + v, n + 1.0));
        if count > 0.0 { sum / count } else { 0.0 }
    };
    if map.iter().all(|v| *v == 0.0) {
        return;
    }
    while map.contains(&0.0) {
        let old = map.to_vec();
        for i in 0..map.len() {
            if old[i] == 0.0 {
                map[i] = around(&old, i);
            }
        }
    }
    // Fill the valleys. A fold of the clothes keeps its height: the cloth above must clear it.
    let old = map.to_vec();
    for (i, value) in map.iter_mut().enumerate() {
        *value = old[i].max(0.6 * old[i] + 0.4 * around(&old, i));
    }
    // All directions meet at the two poles.
    for row in [0, ROWS - 1] {
        let ring = &mut map[row * TURNS..][..TURNS];
        let mean = ring.iter().sum::<f32>() / TURNS as f32;
        ring.fill(mean);
    }
}

/// A place in the coordinates of a map.
struct At {
    turn: f32,
    row: f32,
    radius: f32,
    /// The directions away from the bone, around it and along the rows, and the meters of a row.
    out: Vec3,
    around: Vec3,
    along: Vec3,
    step: f32,
}

impl Limb {
    fn at(&self, place: Vec3) -> At {
        let q = self.turn.inverse() * (place - self.origin);
        let foot = q.y.clamp(0.0, self.length);
        let way = q - Vec3::Y * foot;
        let radius = way.length().max(1e-6);
        let flat = Vec3::new(way.x, 0.0, way.z).normalize_or(Vec3::Z);
        let angle = flat.x.atan2(flat.z);
        let rise = way.y / radius;
        let polar = rise.clamp(-1.0, 1.0).asin();
        let row = if way.y < 0.0 {
            CAP as f32 * (1.0 + polar / FRAC_PI_2)
        } else if way.y > 0.0 {
            (CAP + SHAFT) as f32 + CAP as f32 * polar / FRAC_PI_2
        } else {
            CAP as f32 + SHAFT as f32 * foot / self.length
        };
        let (along, step) = if way.y == 0.0 {
            (Vec3::Y, self.length / SHAFT as f32)
        } else {
            let level = (1.0 - rise * rise).max(0.0).sqrt();
            let along = Vec3::Y * level - flat * rise;
            (along, radius * FRAC_PI_2 / CAP as f32)
        };
        At {
            turn: (angle / TAU).rem_euclid(1.0) * TURNS as f32,
            row,
            radius,
            out: way / radius,
            around: Vec3::new(flat.z, 0.0, -flat.x),
            along,
            step,
        }
    }

    /// The surface of this part under a place, or `None` where the place is far from it.
    pub fn below(&self, map: &[f32], most: f32, place: Vec3, reach: f32) -> Option<Below> {
        // Most parts are far away. A sphere about the part leaves them out.
        let middle = self.origin + self.turn * Vec3::Y * (self.length * 0.5);
        let wide = most + reach + self.length * 0.5;
        if most == 0.0 || place.distance_squared(middle) > wide * wide {
            return None;
        }
        let at = self.at(place);
        if at.radius > most + reach {
            return None;
        }
        let (turn, row) = (at.turn as usize % TURNS, (at.row as usize).min(ROWS - 2));
        let (x, y) = (at.turn - at.turn.floor(), at.row - row as f32);
        let texel = |r: usize, t: usize| map[r * TURNS + t % TURNS];
        let [a, b] = [texel(row, turn), texel(row, turn + 1)];
        let [c, d] = [texel(row + 1, turn), texel(row + 1, turn + 1)];
        let (upper, lower) = (a + (b - a) * x, c + (d - c) * x);
        let surface = upper + (lower - upper) * y;
        let beside = (b - a) + ((d - c) - (b - a)) * y;
        let slope_around = beside * TURNS as f32 / (TAU * surface.max(0.01));
        let slope_along = (lower - upper) / at.step;
        let normal = at.out - at.around * slope_around - at.along * slope_along;
        let normal = normal.normalize_or(at.out);
        Some(Below {
            height: (at.radius - surface) * at.out.dot(normal),
            normal: self.turn * normal,
        })
    }
}

impl Shape {
    /// The maps for the shader: a distance with 16 bits, a share with 12 and its soft joint with 4.
    pub fn packed(&self) -> impl Iterator<Item = u32> + '_ {
        let texels = self.maps.iter().zip(&self.soft);
        texels.map(|(radius, (joint, share))| {
            let radius = ((radius / RANGE).clamp(0.0, 1.0) * 65535.0).round() as u32;
            let share = (share.clamp(0.0, 1.0) * 4095.0).round() as u32;
            radius | share << 16 | u32::from(*joint) << 28
        })
    }
}

/// Where a part of the body is in a step.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub(super) struct LimbPose {
    pub origin: Vec3,
    pub length: f32,
    pub turn: Vec4,
}

impl LimbPose {
    /// The pose of a part under the skin matrix of its joint.
    pub fn new(limb: &Limb, matrix: &Mat4) -> Self {
        let turn = super::solver::turn(matrix) * limb.turn;
        Self {
            origin: matrix.transform_point3(limb.origin),
            length: limb.length,
            turn: turn.into(),
        }
    }

    pub fn mix(&self, other: &Self, t: f32) -> Self {
        let turn = Quat::from_vec4(self.turn).lerp(Quat::from_vec4(other.turn), t);
        Self {
            origin: self.origin.lerp(other.origin, t),
            length: self.length,
            turn: turn.into(),
        }
    }

    pub fn turned(mut self, by: Quat) -> Self {
        self.origin = by * self.origin;
        self.turn = (by * Quat::from_vec4(self.turn)).into();
        self
    }

    pub fn moved(mut self, by: Vec3) -> Self {
        self.origin += by;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BONE: Limb = Limb {
        joint: 0,
        origin: Vec3::new(0.2, 1.0, -0.1),
        turn: Quat::from_xyzw(0.0, 0.0, 0.6, 0.8),
        length: 0.4,
    };

    /// A round column around the bone, from one height to another.
    struct Column {
        places: Vec<Vec3>,
        weights: Vec<Vec<Influence>>,
        indices: Vec<u32>,
    }

    impl Column {
        fn new(heights: [f32; 2], width: impl Fn(f32, f32) -> f32) -> Self {
            let (around, along) = (48u32, 40u32);
            let mut places = Vec::new();
            for y in 0..=along {
                let y = heights[0] + (heights[1] - heights[0]) * y as f32 / along as f32;
                for x in 0..around {
                    let angle = x as f32 / around as f32 * TAU;
                    let r = width(angle, y);
                    let place = Vec3::new(angle.sin() * r, y, angle.cos() * r);
                    places.push(BONE.origin + BONE.turn * place);
                }
            }
            let mut indices = Vec::new();
            for y in 0..along {
                for x in 0..around {
                    let (a, b) = (y * around + x, y * around + (x + 1) % around);
                    indices.extend([a, b, b + around, a, b + around, a + around]);
                }
            }
            let influence = Influence {
                bone: 0,
                weight: 1.0,
            };
            Self {
                weights: vec![vec![influence]; places.len()],
                places,
                indices,
            }
        }

        fn skin(&self) -> Skin<'_> {
            Skin {
                places: &self.places,
                weights: &self.weights,
                indices: &self.indices,
            }
        }
    }

    fn shape(garment: &Column, under: &[&Column], over: &[&Column]) -> (Vec<f32>, f32) {
        let limbs = Limbs {
            list: vec![BONE],
            of_joint: vec![alone(0)],
            bends: Vec::new(),
            soft: Vec::new(),
        };
        let points = |all: &[&Column]| all.iter().map(|c| limbs.points(c.skin(), true)).collect();
        let (under, over): (Vec<_>, Vec<_>) = (points(under), points(over));
        let [under, over] = [&under, &over].map(|all| all.iter().collect::<Vec<_>>());
        let shape = limbs.shape(&limbs.points(garment.skin(), false), &under, &over);
        (shape.maps, shape.most[0])
    }

    fn column(width: impl Fn(f32, f32) -> f32) -> (Limb, Vec<f32>, f32) {
        let column = Column::new([0.0, 0.4], width);
        let (maps, most) = shape(&column, &[&column], &[]);
        (BONE, maps, most)
    }

    #[test]
    fn a_map_gives_the_height_over_an_oval_column() {
        let width = |angle: f32, _: f32| 0.1 + 0.02 * (2.0 * angle).cos();
        let (limb, map, most) = column(width);
        assert!((most - 0.12).abs() < 0.004, "{most}");
        for k in 0..200 {
            let (angle, y) = (k as f32 * 0.37, 0.05 + 0.3 * (k as f32 * 0.618).fract());
            let out = Vec3::new(angle.sin(), 0.0, angle.cos());
            for high in [-0.03, 0.0, 0.05] {
                let place = out * (width(angle, 0.0) + high) + Vec3::Y * y;
                let place = limb.origin + limb.turn * place;
                let below = limb.below(&map, most, place, 0.1).unwrap();
                assert!((below.height - high).abs() < 0.009, "{high}: {below:?}");
                assert!(below.normal.dot(limb.turn * out) > 0.85);
            }
        }
        let far = limb.origin + limb.turn * Vec3::new(0.3, 0.2, 0.0);
        assert!(limb.below(&map, most, far, 0.1).is_none());
    }

    #[test]
    fn the_normal_leans_over_a_cone_and_the_ends_are_round() {
        // The column gets 10 cm thinner over 40 cm.
        let (limb, map, most) = column(|_, y| 0.15 - 0.25 * y);
        let place = limb.origin + limb.turn * Vec3::new(0.12, 0.2, 0.0);
        let below = limb.below(&map, most, place, 0.1).unwrap();
        let wanted = limb.turn * Vec3::new(1.0, 0.25, 0.0).normalize();
        assert!(below.normal.dot(wanted) > 0.995, "{}", below.normal);
        // Past the end the surface closes over the bone.
        let over = limb.origin + limb.turn * Vec3::new(0.0, 0.4 + 0.2, 0.0);
        let below = limb.below(&map, most, over, 0.2).unwrap();
        assert!(below.height > 0.05 && below.normal.dot(limb.turn * Vec3::Y) > 0.9);
    }

    #[test]
    fn boots_of_an_upper_layer_count_under_a_skirt_and_a_belt_on_it_does_not() {
        let leg = Column::new([0.0, 0.4], |_, _| 0.08);
        let skirt = Column::new([0.05, 0.4], |_, _| 0.15);
        let boot = Column::new([0.0, 0.2], |_, _| 0.1);
        let belt = Column::new([0.3, 0.36], |_, _| 0.16);
        let (map, most) = shape(&skirt, &[&leg], &[&boot, &belt]);
        for (y, radius) in [(0.02, 0.1), (0.12, 0.1), (0.33, 0.08)] {
            let place = BONE.origin + BONE.turn * Vec3::new(0.12, y, 0.0);
            let below = BONE.below(&map, most, place, 0.1).unwrap();
            assert!(
                (below.height - (0.12 - radius)).abs() < 0.004,
                "{y}: {below:?}"
            );
        }
    }

    #[test]
    fn a_map_holds_the_folds_of_a_bent_knee() {
        // Two bones along Y, and trousers with folds that go over from one to the other.
        let bone = |joint: u32, y: f32| Limb {
            joint,
            origin: Vec3::Y * y,
            turn: Quat::IDENTITY,
            length: 0.4,
        };
        let bend = Mat4::from_translation(Vec3::Y * 0.4)
            * Mat4::from_rotation_x(1.7)
            * Mat4::from_translation(Vec3::Y * -0.4);
        let bends = vec![Mat4::IDENTITY, bend];
        let mut column = Column::new([0.0, 0.8], |_, y| 0.08 + 0.012 * (90.0 * y).sin());
        let turn = BONE.turn.inverse();
        for (place, weights) in column.places.iter_mut().zip(&mut column.weights) {
            *place = turn * (*place - BONE.origin);
            let second = ((place.y - 0.3) / 0.2).clamp(0.0, 1.0);
            *weights = vec![
                Influence {
                    bone: 0,
                    weight: 1.0 - second,
                },
                Influence {
                    bone: 1,
                    weight: second,
                },
            ];
        }
        let out = |bends: Vec<Vec<Mat4>>| {
            let limbs = Limbs {
                list: vec![bone(0, 0.0), bone(1, 0.4)],
                of_joint: vec![alone(0), alone(1)],
                bends,
                soft: Vec::new(),
            };
            let points = limbs.points(column.skin(), true);
            let shape = limbs.shape(&points, &[&points], &[]);
            let maps = shape.maps.chunks(TURNS * ROWS).collect::<Vec<_>>();
            let points = column.places.iter().zip(&column.weights);
            let high = points.map(|(place, w)| {
                let posed = *place * w[0].weight + bend.transform_point3(*place) * w[1].weight;
                let near = [(0, posed), (1, bend.inverse().transform_point3(posed))];
                let near = near
                    .into_iter()
                    .filter_map(|(k, p)| limbs.list[k].below(maps[k], shape.most[k], p, 0.3));
                near.map(|below| below.height).fold(f32::MAX, f32::min)
            });
            high.fold(f32::MIN, f32::max)
        };
        let (before, after) = (out(Vec::new()), out(vec![bends]));
        assert!(before > 0.004 && after < 0.6 * before, "{before} {after}");
    }

    #[test]
    fn a_map_takes_in_a_narrow_ridge() {
        // A seam of 6 mm along the bone, between two texels.
        let at = 0.5 * TAU / TURNS as f32;
        let width = move |angle: f32, _: f32| {
            if (angle - at).abs() < 0.07 {
                0.092
            } else {
                0.08
            }
        };
        let (limb, map, most) = column(width);
        let out = Vec3::new(at.sin(), 0.0, at.cos());
        let place = limb.origin + limb.turn * (out * 0.1 + Vec3::Y * 0.2);
        let below = limb.below(&map, most, place, 0.1).unwrap();
        assert!((below.height - 0.008).abs() < 0.004, "{below:?}");
    }
}

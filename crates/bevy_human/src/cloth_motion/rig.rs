//! The rest data of the moving garments of one dressed body. All actors with the same body in
//! the same clothes share it. Nothing here changes while the cloth moves.
//!
//! The rest shape is a balance: the links between the particles carry the weight of the cloth
//! below them, and a small load at each particle holds what the links cannot, such as the
//! flare of a skirt. So a standing human wears the garment as its maker shaped it, and nothing
//! sags. What the body carries at rest gets no load: a cloak falls when the arms go down.
use super::{
    each,
    limbs::{Below, Limb, Limbs, Shape, Skin},
    sheet::{Cells, LINKS, NONE, PINNED, Sheet, Surface},
};
use bevy::{
    math::{Mat3, UVec2, Vec2, Vec4},
    mesh::{Mesh, VertexAttributeValues},
    prelude::{Mat4, Quat, Vec3},
    render::render_resource::ShaderType,
};
use human_core::{
    AssetId,
    build::GeneratedPart,
    geometry::Bounds,
    rig::{FittedRig, Influence},
};
use std::sync::Arc;

/// Standard gravity, in meters per second squared.
const GRAVITY: f32 = 9.81;
/// The particles of all garments of an actor, and the least and the greatest distance between
/// them in meters.
const PARTICLES: f32 = 2600.0;
const NEAREST: f32 = 0.022;
const FARTHEST: f32 = 0.055;
/// The influences of a vertex. The least ones of a longer list count less than a hair.
pub(super) const INFLUENCES: usize = 8;
/// The words of a tie and of the influences of a particle.
pub(super) const TIE: usize = 11;
pub(super) const SKIN: usize = 6;
/// The narrowest round part of the body that a garment lies on, a bent knee, as its radius in
/// meters. Flat cloth between two particles or two vertices cuts into it.
const ROUND: f32 = 0.045;
/// Cloth that is nearer to the body at rest lies on it, in meters.
const CARRIES: f32 = 0.028;
/// How far a vertex stays above the body, in meters, and how much farther for each moving garment
/// under it.
const CLEAR: f32 = 0.004;
/// The least distance between two moving garments, in meters, and how deep a garment lies under a
/// lower one at rest where it is tucked in.
const LAYER: f32 = 0.003;
const TUCKED: f32 = 0.015;
/// How much longer the way over a common neighbor is than the straight one, at most, for a particle
/// on the same side of a slit. Over the corner of a square it is 1.41.
const ASTRAY: f32 = 1.7;
/// How far a cloth keeps its distance from the garment below, beside a particle of it, as a part
/// of the spacing.
pub(super) const COVERS: f32 = 1.6;

/// A point of the sheet of a garment.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub(super) struct Particle {
    /// The rest place in the space of the root.
    pub place: Vec3,
    /// The spring to the skin, for each unit of mass. It is negative where the skin holds the
    /// particle.
    pub hold: f32,
    /// The force for each unit of mass that keeps the rest shape. It follows the heading of the
    /// anchor.
    pub load: Vec3,
    /// The least distance from the body.
    pub gap: f32,
    /// The frame of the cloth at rest: its last axis is the normal.
    pub frame: Vec4,
    /// The pinned particle that carries this one, and how far the cloth reaches from it.
    pub anchor: u32,
    pub reach: f32,
    pub garment: u32,
    /// 1 for a particle of a strap or a rope: its neighbors do not tell its turn.
    pub chain: u32,
    /// A near particle of up to two garments below, and the least distances from them.
    pub below: UVec2,
    pub apart: Vec2,
}

/// The way from a particle to a neighbor.
#[derive(Clone, Copy, Debug, ShaderType)]
pub(super) struct Link {
    pub way: Vec3,
    pub length: f32,
    /// The neighbor, or [`NONE`] after the last one.
    pub other: u32,
    /// The pull of the link at rest, for each unit of the mass of the particle.
    pub pull: f32,
    /// The part of the neighbor in the two directions of the frame.
    pub across: Vec2,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            way: Vec3::ZERO,
            length: 0.0,
            other: NONE,
            pull: 0.0,
            across: Vec2::ZERO,
        }
    }
}

/// What the particles of a garment have in common.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub(super) struct Fabric {
    pub stretch: f32,
    pub bend: f32,
    /// How much the air slows the cloth, for each meter per second against it.
    pub drag: f32,
    /// The distance between particles.
    pub spacing: f32,
    /// The first value of its maps of the body, and the greatest distance in each of them.
    pub maps: u32,
    pub first: u32,
}

/// Where the values that change lie in a vertex of the mesh, in words of four bytes. The
/// tangent is absent where no map needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VertexWords {
    pub stride: u32,
    pub position: u32,
    pub normal: u32,
    pub tangent: Option<u32>,
}

/// One moving garment.
pub(super) struct Garment {
    pub asset: AssetId,
    /// How each vertex moves: four particles and their shares, then eight joints and theirs, and
    /// the least distance from the body.
    pub ties: Vec<u32>,
}

/// The meshes of the moving garments in one form of a human. The simple form and the complete one
/// share the rig, and so the state of a solver goes on from one to the other. The coarse mesh of
/// the simple form has the first vertices of the fine one.
pub(crate) struct ClothDress {
    pub(super) rig: Arc<ClothRig>,
    pub(super) meshes: Vec<(Mesh, VertexWords)>,
}

/// A garment for [`ClothRig::new`], in the rest pose.
pub(crate) struct Wear<'a> {
    pub part: &'a GeneratedPart,
    /// The triangles of the whole garment, before the masks of other garments.
    pub indices: Vec<u32>,
    /// The place of the garment among the layers: a greater one lies above.
    pub depth: i32,
    /// What a garment that moves has. The others follow the skin.
    pub moving: Option<MovingWear>,
}

pub(crate) struct MovingWear {
    /// How free each render vertex is.
    pub free: Vec<f32>,
    pub fabric: human_core::attachment::Fabric,
}

/// The sizes of the buffers of moving cloth, in bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClothBytes {
    /// The rest data, once for all actors with the same rig.
    pub shared: usize,
    /// The state and the moved vertices of an actor.
    pub actor: usize,
    /// The meshes of an actor.
    pub meshes: usize,
}

/// The rest data of the moving garments of one dressed body.
pub(crate) struct ClothRig {
    pub(super) particles: Vec<Particle>,
    /// [`LINKS`] for each particle.
    pub(super) links: Vec<Link>,
    /// [`SKIN`] words for each particle: its joints and their shares.
    pub(super) skins: Vec<u32>,
    pub(super) fabrics: Vec<Fabric>,
    pub(super) garments: Vec<Garment>,
    pub(super) limbs: Vec<Limb>,
    /// For each garment the greatest distance in the map of each part as the bits of a float, then
    /// the maps ([`Shape::packed`]).
    pub(super) maps: Vec<u32>,
    /// The joints of the soft parts of the body, and the joint above each of them.
    pub(super) soft: Vec<[u32; 2]>,
    pub(super) joints: usize,
    /// The bounds at rest of what each joint can carry or hold.
    boxes: Vec<(u32, Bounds)>,
}

/// A garment on the way to its particles.
struct Draft<'a> {
    part: &'a GeneratedPart,
    moving: &'a MovingWear,
    surface: Surface,
    sheet: Sheet,
    first: u32,
    shape: Shape,
}

impl ClothRig {
    /// `body` is the whole skin. `wears` are all garments; those with cloth move. Gives `None`
    /// where no garment has cloth that can move.
    pub fn new(body: BodySkin, wears: &[Wear], rig: &FittedRig) -> Result<Option<Self>, String> {
        let limbs = Limbs::new(rig);
        let moving = wears.iter().filter(|wear| wear.moving.is_some());
        let mut moving = moving.collect::<Vec<_>>();
        moving.sort_by_key(|wear| wear.depth);
        let area = moving.iter().map(|wear| moving_area(wear)).sum::<f32>();
        // A particle holds a hexagon.
        let spacing = (area / (0.87 * PARTICLES)).sqrt().clamp(NEAREST, FARTHEST);
        // What the garments touch: the body, and the other clothes where they follow the skin. Then
        // each moving garment as a whole.
        let still = wears.iter().map(still_triangles).collect::<Vec<_>>();
        let body = Skin {
            places: body.places,
            weights: body.weights,
            indices: body.indices,
        };
        let mut skins = vec![(body, true)];
        let others = wears.iter().zip(&still);
        skins.extend(others.map(|(wear, still)| (skin_of(wear, still), true)));
        let whole = moving.iter().map(|wear| skin_of(wear, &wear.indices));
        skins.extend(whole.map(|skin| (skin, false)));
        let points = beside(&skins, |(skin, bends)| limbs.points(*skin, *bends));
        let (points, whole) = points.split_at(1 + wears.len());
        let moving = moving.into_iter().zip(whole).collect::<Vec<_>>();
        let drafts = beside(&moving, |(wear, whole)| {
            let moving = wear.moving.as_ref()?;
            let mut surface = Surface::new(&wear.part.geometry, &wear.indices, &moving.free);
            let sheet = Sheet::new(&mut surface, spacing, |place| place - limbs.axis(place));
            if sheet.vertices.is_empty() {
                return None;
            }
            let others = wears.iter().zip(&points[1..]);
            let others = others.filter(|(other, _)| !std::ptr::eq(*other, *wear));
            let (mut under, mut over) = (vec![&points[0]], Vec::new());
            for (other, points) in others {
                let layer = if other.depth < wear.depth {
                    &mut under
                } else {
                    &mut over
                };
                layer.push(points);
            }
            Some(Draft {
                part: wear.part,
                moving,
                surface,
                sheet,
                first: 0,
                shape: limbs.shape(whole, &under, &over),
            })
        });
        let mut drafts = drafts.into_iter().flatten().collect::<Vec<_>>();
        let mut first = 0;
        for draft in &mut drafts {
            draft.first = first;
            first += draft.sheet.vertices.len() as u32;
        }
        if drafts.is_empty() {
            return Ok(None);
        }
        if first > u32::from(u16::MAX) {
            return Err("the garments have too many particles".into());
        }
        let mut result = Self {
            particles: Vec::new(),
            links: Vec::new(),
            skins: Vec::new(),
            fabrics: Vec::new(),
            garments: Vec::new(),
            maps: Vec::new(),
            joints: rig.bones.len(),
            boxes: Vec::new(),
            limbs: limbs.list,
            soft: limbs.soft,
        };
        for draft in &drafts {
            result.weave(draft, spacing)?;
        }
        let below = beside(&drafts, |draft| result.below(draft, &drafts));
        let below = below.into_iter().flatten();
        for (particle, (below, apart)) in result.particles.iter_mut().zip(below) {
            (particle.below, particle.apart) = (below, apart);
        }
        let garments = beside(&drafts, |draft| result.dress(draft, spacing));
        result.garments = garments.into_iter().collect::<Result<_, _>>()?;
        result.boxes = result.boxes(&drafts);
        Ok(Some(result))
    }

    /// Make the particles and the links of a garment.
    fn weave(&mut self, draft: &Draft, spacing: f32) -> Result<(), String> {
        let Draft {
            surface,
            sheet,
            shape,
            moving,
            ..
        } = draft;
        let fabric = moving.fabric;
        let garment = self.fabrics.len() as u32;
        let first = draft.first;
        let place = |i: u32| surface.places[sheet.vertices[i as usize] as usize];
        let count = sheet.vertices.len() as u32;
        let free = |i: u32| surface.free[sheet.vertices[i as usize] as usize];
        let pinned = |i: u32| free(i) <= PINNED;
        let (anchors, reach) = anchors(count, &sheet.links, place, pinned);
        // Where the body is at rest, seen from each particle.
        let below = (0..count)
            .map(|i| self.nearest(shape, place(i), 0.15))
            .collect::<Vec<_>>();
        let mean = sheet.areas.iter().sum::<f32>() / count as f32;
        let mass = |i: u32| sheet.areas[i as usize].max(0.35 * mean);
        let balance = balance(count, sheet, &reach, place, pinned, mass);
        for i in 0..count {
            let k = i as usize;
            let hold = if pinned(i) || anchors[k] == NONE {
                -1.0
            } else {
                400.0 * (1.0 - free(i)).powi(2) / free(i)
            };
            let normal = sheet.normals[k];
            let mut load = balance.loads[k];
            let mut gap = fabric.thickness + cut(spacing);
            if let Some(below) = below[k] {
                gap = gap.min(below.height);
                let held = load.dot(below.normal);
                if held > 0.0 && below.height < CARRIES {
                    // The body carries this part, as far away as it is now. It needs no load, and
                    // it falls when the body moves away.
                    gap = below.height;
                    load -= below.normal * held;
                }
            }
            load = load.clamp_length_max(GRAVITY);
            let ways = sheet.links[k].iter().map(|&j| place(j) - place(i));
            let ways = ways.collect::<Vec<_>>();
            let (across, frame, chain) = frame(&ways, normal);
            for n in 0..LINKS {
                self.links
                    .push(sheet.links[k].get(n).map_or_else(Link::default, |&j| Link {
                        way: ways[n],
                        length: ways[n].length(),
                        other: first + j,
                        pull: balance.pull(i, j) / mass(i),
                        across: across[n],
                    }));
            }
            let vertex = sheet.vertices[k];
            let render = surface.render[vertex as usize] as usize;
            let weights = draft.part.skin_weights.get(render);
            let weights = weights.ok_or("moving cloth needs skin weights")?;
            self.skins.extend(packed_influences(weights)?);
            self.particles.push(Particle {
                place: place(i),
                hold,
                load,
                gap,
                frame: frame.into(),
                anchor: first + if anchors[k] == NONE { i } else { anchors[k] },
                reach: reach[k] * 1.01,
                garment,
                chain: chain.into(),
                below: UVec2::splat(NONE),
                apart: Vec2::ZERO,
            });
        }
        let bend = fabric.bend;
        self.fabrics.push(Fabric {
            stretch: 0.6 + 0.4 * fabric.stretch,
            // Measured for wool and leather, with more stiffness for the folds of a coarse sheet.
            bend: (30.0 + 1500.0 * bend * bend) * (0.04 / spacing).powi(2),
            drag: 0.6 * 1.2 / fabric.mass,
            spacing,
            maps: self.maps.len() as u32,
            first,
        });
        let most = shape.most.iter().copied().chain(std::iter::repeat(0.0));
        self.maps
            .extend(most.take(super::limbs::MOST_LIMBS).map(f32::to_bits));
        self.maps.extend(shape.packed());
        Ok(())
    }

    /// The nearest surface of the body under a place.
    fn nearest(&self, shape: &Shape, place: Vec3, reach: f32) -> Option<Below> {
        let texels = super::limbs::TURNS * super::limbs::ROWS;
        let maps = shape.maps.chunks(texels).zip(&shape.most);
        let all = self.limbs.iter().zip(maps);
        let near = all.filter_map(|(limb, (map, most))| limb.below(map, *most, place, reach));
        near.min_by(|a, b| a.height.total_cmp(&b.height))
    }

    /// The garments below each particle of a garment: a near particle of up to two of them, and the
    /// least distances from them.
    fn below(&self, draft: &Draft, drafts: &[Draft]) -> Vec<(UVec2, Vec2)> {
        let mine = self.particles[draft.first as usize].garment as usize;
        let range = draft.first as usize..draft.first as usize + draft.sheet.vertices.len();
        let below = self.particles[range].iter().map(|particle| {
            let place = particle.place;
            let mut found = Vec::new();
            for other in &drafts[..mine] {
                let range = other.first..other.first + other.sheet.vertices.len() as u32;
                let near = range.min_by(|a, b| {
                    let far = |i: u32| self.particles[i as usize].place.distance_squared(place);
                    far(*a).total_cmp(&far(*b))
                });
                let near = near.expect("a garment has particles");
                let far = self.particles[near as usize].place.distance(place);
                found.push((far, near));
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            // What lies above another garment at rest stays above it, also where the two touch
            // there. A flap that is tucked under it stays where it is.
            let thick = draft.moving.fabric.thickness;
            let over = found.into_iter().filter_map(|(_, near)| {
                let high = self.over(near, place).unwrap_or(thick);
                (high > -TUCKED).then(|| (near, high.clamp(LAYER.min(thick), thick)))
            });
            let (mut below, mut apart) = (UVec2::splat(NONE), Vec2::ZERO);
            for (slot, (near, gap)) in over.take(2).enumerate() {
                (below[slot], apart[slot]) = (near, gap);
            }
            (below, apart)
        });
        below.collect()
    }

    /// How far a place is above the sheet of a garment near one of its particles. The shader has
    /// the same rule.
    fn over(&self, near: u32, place: Vec3) -> Option<f32> {
        let spacing = self.fabrics[self.particles[near as usize].garment as usize].spacing;
        let links = &self.links[near as usize * LINKS..][..LINKS];
        let ring = links.iter().map(|link| link.other).filter(|j| *j != NONE);
        let (mut sum, mut height) = (0.0, 0.0);
        for j in std::iter::once(near).chain(ring) {
            let other = &self.particles[j as usize];
            let normal = Quat::from_vec4(other.frame) * Vec3::Z;
            let way = place - other.place;
            let high = way.dot(normal);
            let beside = (way.length_squared() - high * high) / (COVERS * spacing).powi(2);
            let share = (1.0 - beside).max(0.0).powi(3);
            sum += share;
            height += share * high;
        }
        (sum > 1e-4).then(|| height / sum)
    }

    /// Bind each vertex of a garment to the particles near it.
    fn dress(&self, draft: &Draft, spacing: f32) -> Result<Garment, String> {
        let Draft {
            part,
            surface,
            sheet,
            first,
            shape,
            ..
        } = draft;
        let count = part.geometry.positions.len();
        if part.skin_weights.len() != count {
            return Err("moving cloth needs skin weights".into());
        }
        let place = |i: u32| surface.places[sheet.vertices[i as usize] as usize];
        // The shares of the particles around each vertex of the sheet.
        let shares = (0..surface.places.len())
            .map(|v| {
                let owner = sheet.owner[v];
                if owner == NONE || sheet.on[v] as usize != v {
                    return None;
                }
                let near = around(owner, &sheet.links, place);
                let normal = sheet.normals[owner as usize];
                Some(shares(surface.places[v], normal, &near, spacing, place))
            })
            .collect::<Vec<_>>();
        // A part that rides on the cloth moves as the place under it does.
        let cells = Cells::new(
            0.05,
            (0u32..)
                .zip(surface.places.iter().copied())
                .filter(|(v, _)| shares[*v as usize].is_some()),
        );
        // How near to the body each vertex may come: not as near as it is at rest, where that is
        // less. Neighbors must agree, or the body lifts one and not the other.
        let layer = self.particles[*first as usize].garment as f32;
        let neighbors = surface.neighbors();
        let rest = surface.places.iter().zip(&neighbors).map(|(at, near)| {
            let edges = near
                .iter()
                .map(|w| surface.places[*w as usize].distance(*at));
            let edge = edges.sum::<f32>() / near.len().max(1) as f32;
            let above = CLEAR + LAYER * layer + cut(edge);
            let below = self.nearest(shape, *at, 0.05);
            below.map_or(above, |below| below.height.min(above))
        });
        let rest = rest.collect::<Vec<_>>();
        let mut clear = rest.clone();
        for _ in 0..12 {
            let old = clear.clone();
            for (v, list) in neighbors.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
                let sum = list.iter().map(|w| old[*w as usize]).sum::<f32>();
                clear[v] = rest[v].min(0.5 * old[v] + 0.5 * sum / list.len() as f32);
            }
        }
        let mut ties = Vec::with_capacity(count * TIE);
        for (render, weights) in part.skin_weights.iter().enumerate() {
            let vertex = surface.of_render[render] as usize;
            let free = surface.free[vertex];
            let carrier = sheet.on[vertex] as usize;
            let bound = if free <= PINNED {
                None
            } else {
                shares[carrier].or_else(|| {
                    // The vertex under the part has no particle: take the nearest one that has.
                    let far = |v: &u32| {
                        surface.places[*v as usize].distance_squared(surface.places[vertex])
                    };
                    let near = cells.near(surface.places[vertex]);
                    let near = near.min_by(|a, b| far(a).total_cmp(&far(b)).then(a.cmp(b)));
                    near.and_then(|v| shares[v as usize])
                        .filter(|_| carrier != vertex)
                })
            };
            let (ids, parts) = bound.unwrap_or(([0; 4], [0.0; 4]));
            // The skin has its part near the band that holds the cloth.
            let blend = (free / 0.3).clamp(0.0, 1.0);
            let blend = blend * blend * (3.0 - 2.0 * blend);
            let ids = ids.map(|i| i + first);
            ties.push(ids[0] | ids[1] << 16);
            ties.push(ids[2] | ids[3] << 16);
            ties.extend(signed(&parts.map(|w| w * blend)));
            ties.extend(packed_influences(weights)?);
            // The lining stays under its cloth, and a trim above it, where the body lifts them.
            let high = surface.places[vertex] - surface.places[carrier];
            let high = high.dot(surface.normals[carrier]).clamp(-0.003, 0.004);
            ties.push((clear[vertex] + high).to_bits());
        }
        Ok(Garment {
            asset: part.asset.clone(),
            ties,
        })
    }

    /// The rest bounds of what each joint carries, with the reach of the cloth that it holds.
    fn boxes(&self, drafts: &[Draft]) -> Vec<(u32, Bounds)> {
        let mut reach = vec![0.0f32; self.particles.len()];
        for particle in &self.particles {
            let reach = &mut reach[particle.anchor as usize];
            *reach = reach.max(particle.reach);
        }
        let mut boxes = std::collections::BTreeMap::<u32, Bounds>::new();
        let mut add = |joint: u32, place: Vec3, far: f32| {
            let (min, max) = (place - far, place + far);
            let bounds = boxes.entry(joint).or_insert(Bounds { min, max });
            bounds.min = bounds.min.min(min);
            bounds.max = bounds.max.max(max);
        };
        for (i, particle) in self.particles.iter().enumerate() {
            if particle.hold < 0.0 {
                let word = self.skins[i * SKIN];
                add(word & 0xFF, particle.place, reach[i] + 0.05);
            }
        }
        // The vertices that follow the skin.
        for (garment, draft) in self.garments.iter().zip(drafts) {
            let places = &draft.part.geometry.positions;
            for (tie, place) in garment.ties.chunks(TIE).zip(places) {
                if tie[2] == 0 && tie[3] == 0 {
                    add(tie[4] & 0xFF, *place, 0.05);
                }
            }
        }
        boxes.into_iter().collect()
    }

    /// Where the garments can be for these skin matrices, in their space.
    pub fn bounds(&self, joints: &[Mat4]) -> Option<Bounds> {
        let mut all: Option<Bounds> = None;
        for (joint, rest) in &self.boxes {
            let m = joints.get(*joint as usize)?;
            let center = m.transform_point3((rest.min + rest.max) * 0.5);
            let half = (rest.max - rest.min) * 0.5;
            let half = m.x_axis.truncate().abs() * half.x
                + m.y_axis.truncate().abs() * half.y
                + m.z_axis.truncate().abs() * half.z;
            let (min, max) = (center - half, center + half);
            all = Some(all.map_or(Bounds { min, max }, |b| Bounds {
                min: b.min.min(min),
                max: b.max.max(max),
            }));
        }
        all.filter(|b| b.min.is_finite() && b.max.is_finite())
    }

    /// The joint that carries the rest shape at a start.
    pub(super) fn hips(&self) -> usize {
        self.limbs.first().map_or(0, |limb| limb.joint as usize)
    }

    /// The skin matrix of all joints for a body in its rest pose on hips with this skin matrix.
    pub(super) fn rest(&self, hips: &Mat4) -> Mat4 {
        let at = self.limbs.first().map_or(Vec3::ZERO, |limb| limb.origin);
        let turn = super::solver::turn(hips);
        Mat4::from_rotation_translation(turn, hips.transform_point3(at) - turn * at)
    }

    /// The moving garments, the lower ones first.
    pub fn assets(&self) -> impl Iterator<Item = &AssetId> {
        self.garments.iter().map(|garment| &garment.asset)
    }
}

impl ClothDress {
    /// `mesh` gives the mesh of each garment as the views draw it in this form.
    pub fn new(
        rig: Arc<ClothRig>,
        mesh: impl Fn(&AssetId) -> Option<Mesh>,
    ) -> Result<Self, String> {
        let meshes = rig.garments.iter().map(|garment| {
            let mut mesh = mesh(&garment.asset).ok_or("a moving garment has no mesh")?;
            let count = mesh.count_vertices();
            if count > garment.ties.len() / TIE {
                return Err("the mesh has other vertices than its garment".into());
            }
            // The solver writes the vertices in the space of the root.
            if mesh.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX) {
                let joints = VertexAttributeValues::Uint16x4(vec![[0; 4]; count]);
                mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, joints);
                let weights = vec![[1.0, 0.0, 0.0, 0.0]; count];
                mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
            }
            mesh.set_skinned_mesh_bounds(None);
            let words = vertex_words(&mesh)?;
            Ok((mesh, words))
        });
        let meshes = meshes.collect::<Result<_, String>>()?;
        Ok(Self { rig, meshes })
    }

    /// Where the values lie in the vertices of each garment.
    #[cfg(any(test, feature = "hair-motion"))]
    pub(super) fn words(&self) -> impl Iterator<Item = VertexWords> {
        self.meshes.iter().map(|(_, words)| *words)
    }

    /// The mesh of a moving garment for one actor. The solver writes its vertices in the space of
    /// the root. Where the rest mesh has joints, all vertices follow the first joint alone: give
    /// it a skin with the root as its only joint.
    pub fn mesh(&self, garment: usize) -> Mesh {
        self.meshes[garment].0.clone()
    }

    /// The bytes that this data and the buffers of its actors take.
    pub fn bytes(&self) -> ClothBytes {
        let rig = &self.rig;
        let mut vertices = 0;
        let mut indices = 0;
        for (mesh, _) in &self.meshes {
            vertices += mesh.get_vertex_buffer_size();
            indices += mesh.get_index_buffer_bytes().map_or(0, <[u8]>::len);
        }
        let ties = rig.garments.iter().map(|g| size_of_val(&g.ties[..]));
        let count = rig.particles.len();
        let particle = Particle::min_size().get() as usize
            + LINKS * Link::min_size().get() as usize
            + SKIN * 4;
        let rest = vertices + ties.sum::<usize>() + count * particle + size_of_val(&rig.maps[..]);
        ClothBytes {
            shared: 2 * rest + indices,
            // The goals, the state, two guesses and the shown places and turns.
            actor: vertices + count * (64 + 80 + 32 + 32) + rig.joints * 48,
            meshes: 2 * (vertices + indices),
        }
    }
}

/// Work on some threads. The results have the order of the items.
fn beside<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    each(items, |item| Ok(work(item))).expect("this work cannot fail")
}

/// How deep flat cloth of this width cuts into the narrowest round part of the body.
fn cut(wide: f32) -> f32 {
    wide * wide / (8.0 * ROUND)
}

/// The whole skin of the body in the rest pose.
#[derive(Clone, Copy)]
pub(crate) struct BodySkin<'a> {
    pub places: &'a [Vec3],
    pub weights: &'a [Vec<Influence>],
    pub indices: &'a [u32],
}

fn skin_of<'a>(wear: &'a Wear, indices: &'a [u32]) -> Skin<'a> {
    Skin {
        places: &wear.part.geometry.positions,
        weights: &wear.part.skin_weights,
        indices,
    }
}

/// The area of the cloth of a garment that moves, in square meters.
fn moving_area(wear: &Wear) -> f32 {
    let places = &wear.part.geometry.positions;
    let free = |i: &u32| {
        let moving = wear.moving.as_ref();
        moving.is_some_and(|moving| moving.free[*i as usize] > PINNED)
    };
    let triangles = wear.indices.as_chunks::<3>().0.iter();
    let triangles = triangles.filter(|t| t.iter().any(free));
    let areas = triangles.map(|t| {
        let [a, b, c] = t.map(|i| places[i as usize]);
        (b - a).cross(c - a).length() * 0.5
    });
    areas.sum()
}

/// The triangles of a garment that follow the skin.
fn still_triangles(wear: &Wear) -> Vec<u32> {
    let Some(moving) = &wear.moving else {
        return wear.indices.clone();
    };
    let still = |i: &u32| moving.free[*i as usize] <= PINNED;
    let triangles = wear.indices.as_chunks::<3>().0.iter();
    triangles
        .filter(|t| t.iter().all(still))
        .flatten()
        .copied()
        .collect()
}

/// The pinned particle that holds each particle, and the way along the cloth to it.
fn anchors(
    count: u32,
    links: &[Vec<u32>],
    place: impl Fn(u32) -> Vec3,
    pinned: impl Fn(u32) -> bool,
) -> (Vec<u32>, Vec<f32>) {
    let mut reach = vec![f32::INFINITY; count as usize];
    let mut anchor = vec![NONE; count as usize];
    let mut open = std::collections::BTreeSet::new();
    let order = |way: f32| way.to_bits();
    for i in (0..count).filter(|i| pinned(*i)) {
        reach[i as usize] = 0.0;
        anchor[i as usize] = i;
        open.insert((order(0.0), i));
    }
    while let Some((way, i)) = open.pop_first() {
        let way = f32::from_bits(way);
        if way > reach[i as usize] {
            continue;
        }
        // Neighbors of neighbors make the ways straight.
        for &j in &links[i as usize] {
            for &k in links[j as usize].iter().chain([&j]) {
                let next = way + place(i).distance(place(k));
                if next < reach[k as usize] {
                    reach[k as usize] = next;
                    anchor[k as usize] = anchor[i as usize];
                    open.insert((order(next), k));
                }
            }
        }
    }
    for reach in &mut reach {
        if !reach.is_finite() {
            *reach = 0.0;
        }
    }
    (anchor, reach)
}

/// The forces that keep a sheet at rest.
struct Balance {
    pulls: std::collections::HashMap<(u32, u32), f32>,
    /// What the links do not carry, for each unit of mass.
    loads: Vec<Vec3>,
}

impl Balance {
    fn pull(&self, a: u32, b: u32) -> f32 {
        let pull = self.pulls.get(&(a.min(b), a.max(b)));
        pull.copied().unwrap_or(0.0)
    }
}

/// Hang each particle on its neighbors nearer to the band that holds the cloth. It begins at
/// the hem, so a link also carries what hangs below it.
fn balance(
    count: u32,
    sheet: &Sheet,
    reach: &[f32],
    place: impl Fn(u32) -> Vec3,
    pinned: impl Fn(u32) -> bool,
    mass: impl Fn(u32) -> f32,
) -> Balance {
    let mut order = (0..count).filter(|i| !pinned(*i)).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        let far = |i: u32| reach[i as usize];
        far(b).total_cmp(&far(a)).then(a.cmp(&b))
    });
    let mut force = (0..count)
        .map(|i| Vec3::NEG_Y * GRAVITY * mass(i))
        .collect::<Vec<_>>();
    let mut result = Balance {
        pulls: std::collections::HashMap::new(),
        loads: vec![Vec3::ZERO; count as usize],
    };
    for i in order {
        let above = sheet.links[i as usize].iter().copied();
        let above = above.filter(|j| reach[*j as usize] < reach[i as usize]);
        let ways = above
            .map(|j| (j, (place(j) - place(i)).normalize_or_zero()))
            .collect::<Vec<_>>();
        // Links only pull. Spread the pull evenly.
        let mut pulls = vec![0.0f32; ways.len()];
        let mut rest = force[i as usize];
        for _ in 0..16 {
            for (pull, (_, way)) in pulls.iter_mut().zip(&ways) {
                let next = (*pull - way.dot(rest) / 1.05 - 0.05 * *pull).max(0.0);
                rest += *way * (next - *pull);
                *pull = next;
            }
        }
        for (pull, (j, way)) in pulls.into_iter().zip(ways) {
            force[j as usize] -= way * pull;
            result.pulls.insert((i.min(j), i.max(j)), pull);
        }
        result.loads[i as usize] = -rest / mass(i);
    }
    result
}

/// The frame of a particle: the part that each neighbor has in its two directions, and the turn
/// at rest. Also whether the neighbors lie in a line, where they tell only one direction.
fn frame(ways: &[Vec3], normal: Vec3) -> (Vec<Vec2>, Quat, bool) {
    let first = ways.first().copied().unwrap_or(Vec3::X);
    let x = first.reject_from(normal);
    let x = x.normalize_or(normal.any_orthonormal_vector());
    let y = normal.cross(x);
    let flat = ways
        .iter()
        .map(|way| {
            (
                Vec2::new(way.dot(x), way.dot(y)),
                1.0 / way.length_squared().max(1e-8),
            )
        })
        .collect::<Vec<_>>();
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for (at, share) in &flat {
        xx += at.x * at.x * share;
        xy += at.x * at.y * share;
        yy += at.y * at.y * share;
    }
    let det = xx * yy - xy * xy;
    let chain = det < 0.03 * (xx + yy).powi(2);
    let across = if chain {
        // Along the line. The signs of the ways make both neighbors count.
        let sum = flat.iter().map(|(at, share)| at.length_squared() * share);
        let sum = sum.sum::<f32>().max(1e-8);
        let along = ways.iter().fold(Vec3::ZERO, |sum, way| {
            sum + if way.dot(first) < 0.0 { -*way } else { *way }
        });
        let along = along.normalize_or(first.normalize_or(Vec3::X));
        let across = ways
            .iter()
            .map(|way| Vec2::new(way.dot(along) / way.length_squared().max(1e-8) / sum, 0.0));
        across.collect::<Vec<_>>()
    } else {
        let across = flat.iter().map(|(at, share)| {
            let x = (yy * at.x - xy * at.y) * share / det;
            let y = (xx * at.y - xy * at.x) * share / det;
            Vec2::new(x, y)
        });
        across.collect()
    };
    let mut axes = [Vec3::ZERO; 2];
    for (way, part) in ways.iter().zip(&across) {
        axes[0] += *way * part.x;
        axes[1] += *way * part.y;
    }
    if chain {
        axes[1] = normal.cross(axes[0].normalize_or(x));
    }
    (across, turn_of(axes, chain), chain)
}

/// The turn whose first two axes are nearest to these. For a chain the first axis is exact. The
/// shader has the same rule.
fn turn_of([a, b]: [Vec3; 2], chain: bool) -> Quat {
    let normal = a.cross(b).normalize_or(Vec3::Z);
    let x = if chain { a } else { a + b.cross(normal) };
    let x = x.reject_from_normalized(normal);
    let x = x.normalize_or(normal.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, normal.cross(x), normal)).normalize()
}

/// The particles near one of them along the cloth: its neighbors and theirs. The two edges of a slit
/// lie side by side at rest, and so do the layers of a fold, but the way from one to the other goes
/// around the end of the slit. A vertex that hung on both would close the slit again.
fn around(center: u32, links: &[Vec<u32>], place: impl Fn(u32) -> Vec3) -> Vec<u32> {
    let way = |a: u32, b: u32| place(a).distance(place(b));
    let first = &links[center as usize];
    let mut near = vec![center];
    near.extend(first);
    for &a in first {
        let second = links[a as usize].iter().copied();
        near.extend(second.filter(|&b| way(center, a) + way(a, b) < ASTRAY * way(center, b)));
    }
    near.sort_unstable();
    near.dedup();
    near
}

/// The four particles that carry a place on the cloth, and their shares. The shares put the place
/// where it is in the plane of the cloth, also when the cloth stretches. A share fades to nothing
/// before another particle takes its place, so neighbors never differ much.
fn shares(
    at: Vec3,
    normal: Vec3,
    near: &[u32],
    spacing: f32,
    place: impl Fn(u32) -> Vec3,
) -> ([u32; 4], [f32; 4]) {
    let wide = (1.75 * spacing).powi(2);
    let mut found = near
        .iter()
        .map(|&i| {
            let far = place(i).distance_squared(at) / wide;
            ((1.0 - far).max(0.0).powi(2), i)
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let last = found.get(4).map_or(0.0, |f| f.0);
    let (mut ids, mut parts) = ([0; 4], [0.0; 4]);
    for (slot, (share, i)) in found.iter().take(4).enumerate() {
        ids[slot] = *i;
        parts[slot] = share - last;
    }
    let sum = parts.iter().sum::<f32>();
    if sum <= 1e-6 {
        return (ids, [1.0, 0.0, 0.0, 0.0]);
    }
    let parts = parts.map(|w| w / sum);
    // The ways to the particles in the plane, in spacings.
    let x = normal.any_orthonormal_vector();
    let y = normal.cross(x);
    let ways = ids.map(|i| {
        let way = (place(i) - at) / spacing;
        Vec3::new(1.0, way.dot(x), way.dot(y))
    });
    // At an edge the particles do not surround the place. Exact shares would throw it about there,
    // so they give way, and the rest of the way to the place turns with the cloth.
    for slack in [1e-4, 0.003, 0.01, 0.03, 0.1, 0.3, 1.0] {
        let mut m = Mat3::from_diagonal(Vec3::new(0.0, slack, slack));
        for (way, part) in ways.iter().zip(&parts) {
            m += Mat3::from_cols(*way * way.x, *way * way.y, *way * way.z) * *part;
        }
        let to = m.inverse() * Vec3::X;
        let exact: [f32; 4] = std::array::from_fn(|i| parts[i] * ways[i].dot(to));
        let sum = exact.iter().sum::<f32>();
        if sum.is_finite() && sum > 0.5 && exact.iter().all(|w| *w > -0.08 * sum) {
            return (ids, exact.map(|w| w / sum));
        }
    }
    (ids, parts)
}

/// Shares from 0 to 1 with 16 bits, two in a word.
fn unorm<const N: usize>(values: &[f32; N]) -> Vec<u32> {
    let bits = |v: f32| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u32;
    values
        .chunks(2)
        .map(|pair| bits(pair[0]) | bits(pair[1]) << 16)
        .collect()
}

/// Shares from -2 to 2 with 16 bits, two in a word.
fn signed(values: &[f32; 4]) -> [u32; 2] {
    let bits = |v: f32| {
        let v = (v * 0.5).clamp(-1.0, 1.0) * 32767.0;
        u32::from((v.round() as i16).cast_unsigned())
    };
    [0, 2].map(|i| bits(values[i]) | bits(values[i + 1]) << 16)
}

/// The joints of a vertex with 8 bits, and their shares with 16.
fn packed_influences(weights: &[Influence]) -> Result<[u32; SKIN], String> {
    let mut list = weights.to_vec();
    list.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.bone.cmp(&b.bone)));
    list.truncate(INFLUENCES);
    let sum = list.iter().map(|w| w.weight).sum::<f32>();
    if sum <= 0.0 || list.iter().any(|w| w.bone > 255) {
        return Err("moving cloth needs skin weights for at most 256 joints".into());
    }
    let mut joints = [0u32; INFLUENCES];
    let mut shares = [0.0; INFLUENCES];
    for (i, w) in list.iter().enumerate() {
        joints[i] = w.bone;
        shares[i] = w.weight / sum;
    }
    let word = |j: &[u32]| j[0] | j[1] << 8 | j[2] << 16 | j[3] << 24;
    let shares = unorm(&shares);
    Ok([
        word(&joints[..4]),
        word(&joints[4..]),
        shares[0],
        shares[1],
        shares[2],
        shares[3],
    ])
}

fn vertex_words(mesh: &Mesh) -> Result<VertexWords, String> {
    let (mut position, mut normal, mut tangent) = (None, None, None);
    let mut stride = 0;
    // The buffer holds the attributes in this order.
    for (attribute, _) in mesh.attributes() {
        for (known, place) in [
            (Mesh::ATTRIBUTE_POSITION, &mut position),
            (Mesh::ATTRIBUTE_NORMAL, &mut normal),
            (Mesh::ATTRIBUTE_TANGENT, &mut tangent),
        ] {
            if attribute.id == known.id && attribute.format == known.format {
                *place = Some(stride);
            }
        }
        stride += (attribute.format.size() / 4) as u32;
    }
    match (position, normal) {
        (Some(position), Some(normal)) => Ok(VertexWords {
            stride,
            position,
            normal,
            tangent,
        }),
        _ => Err("moving cloth needs positions and normals".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vertex_beside_a_slit_hangs_on_its_own_side() {
        // The edges 0 and 1 of a slit lie side by side. Only 2 above its end joins them, and 3 and 4
        // go on along the first edge and beside it.
        let places = [
            Vec3::ZERO,
            Vec3::X * 0.0015,
            Vec3::Y * 0.03,
            Vec3::NEG_X * 0.03,
            Vec3::new(-0.03, 0.03, 0.0),
        ];
        let links = [vec![2, 3], vec![2], vec![0, 1, 4], vec![0, 4], vec![2, 3]];
        let near = around(0, &links, |i| places[i as usize]);
        assert_eq!(near, [0, 2, 3, 4]);
        let place = |i: u32| places[i as usize];
        let (ids, parts) = shares(places[0], Vec3::Z, &near, 0.03, place);
        assert_eq!(ids[0], 0);
        assert!(parts[0] > 0.6, "{parts:?}");
    }
}

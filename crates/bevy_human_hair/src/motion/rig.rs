//! The rest data of moving hair: chains of nodes along the guides, what binds each vertex
//! to them, and the body and the garments that they touch. All actors with the same hair on
//! the same dressed body share it. Nothing here changes while the hair moves.
//!
//! A chain follows the smoothed path of one guide, or the axis of a braid. Its first two
//! nodes stay with the skin of the head, and so does every vertex before them. The vertices
//! past them keep their place beside the chain, so the rest pose comes back exactly.
use super::groom::{self, Groom};
use crate::{
    HairBuild, HairGuide, HairLayer, HairSurface, ScalpLandmarks, Style, contact::Contact, error,
    strips::smooth,
};
use bevy::{
    math::{Mat3, UVec4, Vec4},
    mesh::{Mesh, VertexAttributeValues},
    render::render_resource::ShaderType,
};
use human_core::{
    ErrorCode, HumanResult, Mat4, Quat, Vec3,
    geometry::{Bounds, RenderGeometry},
    rig::Influence,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The most nodes of a chain. The shader has arrays of this length.
pub(super) const MOST_NODES: usize = 20;
/// The nodes at the start of a chain that move with the head.
const HELD: usize = 2;
/// The least length of free hair that moves on its own, and of the hair before it, in meters.
const SHORTEST: f32 = 0.012;
const EARLIEST: f32 = 0.008;
/// The height that the path of hanging hair loses along a unit of its length.
const FALLS: f32 = -0.35;
/// Standard gravity, in meters per second squared.
pub(super) const GRAVITY: f32 = 9.81;

/// The most points of the body and the garments that the hair tests, and the least distance
/// between them, in meters.
const MOST_SAMPLES: usize = 768;
const SAMPLE_CELL: f32 = 0.022;
/// The number of neighbors in a group of these points. `solver.wesl` has the same number.
const GROUP: usize = 16;
/// The distance that the underside of a lock keeps from the body and from a garment, and the
/// most that it can lie under the middle of its lock, in meters.
const CLEAR: f32 = 0.003;
const THICKEST: f32 = 0.02;
/// How deep the skin under a garment lies, in meters.
const COVER: f32 = 0.03;
/// The part of the height of hair above the head that nothing presses flat.
const FIRM: f32 = 0.6;
/// The distance to the places beside a node that tell its least height above the head, in meters.
/// The map of the head has edges, for example at the neck. Hair that rests at the foot of one with
/// no room would count as deep inside the head as soon as it trembles.
const BESIDE: f32 = 0.001;
/// How near two locks lie that keep their distance, in meters.
const NEAR: f32 = 0.032;

/// A chain that no vertex binding names: the vertex moves with its anchors.
const NO_CHAIN: u32 = u32::MAX;

/// A surface of the dressed body that hair can touch, in the rest pose.
#[derive(Clone, Copy, Debug)]
pub struct HairObstacle<'a> {
    pub geometry: &'a RenderGeometry,
    /// The bone influences of each vertex.
    pub weights: &'a [Vec<Influence>],
}

/// The dressed body that the hair moves on.
#[derive(Clone, Copy, Debug)]
pub struct HairBody<'a> {
    pub landmarks: ScalpLandmarks,
    /// For each joint of the rig, whether it moves with the head: the joint of the head
    /// itself and all joints below it.
    pub head: &'a [bool],
    /// The skin first, then the garments.
    pub surfaces: &'a [HairObstacle<'a>],
}

/// A chain of nodes along a guide or along the axis of a braid.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub(super) struct Chain {
    /// The rest place of the node where the hair becomes free.
    pub origin: Vec3,
    pub first: u32,
    pub count: u32,
    /// The list of influences that carries the chain.
    pub anchor: u32,
    /// As [`Groom`] has them.
    pub drag: f32,
    pub damping: f32,
    pub bend: f32,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub(super) struct Node {
    /// The rest place, from the origin of the chain.
    pub place: Vec3,
    /// The distance to the next node.
    pub length: f32,
    /// The force on the node for each unit of its mass that holds the rest shape together
    /// with the tension of the chain.
    pub load: Vec3,
    /// 0 where the shape turns with the head, 1 where the hair hangs and only its heading
    /// follows the head.
    pub level: f32,
    /// The spring to the skinned place.
    pub hold: f32,
    /// The least height above the head, and the least distance from the body.
    pub height: f32,
    pub gap: f32,
    /// The part of a correction that the node takes: 0 for a held node.
    pub give: f32,
    /// Nodes of other chains near this one, or [`NO_CHAIN`], and their rest distances. The
    /// distance is negative for a node of another lock, which may move away.
    pub near: UVec4,
    pub far: Vec4,
    pub chain: u32,
}

/// How a vertex moves: with a mix of two anchors, or beside the chain between two nodes.
#[derive(Clone, Copy, Debug, ShaderType)]
pub(super) struct Binding {
    /// The first anchor, or the node before the vertex.
    pub from: u32,
    /// The second anchor, or the number of nodes that follow the first one in its chain.
    pub to: u32,
    /// The share of the second.
    pub share: f32,
    pub chain: u32,
    /// From the curve through the nodes to the vertex, at rest.
    pub offset: Vec3,
}

/// A point of the body or of a garment.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub place: Vec3,
    pub normal: Vec3,
    pub weights: [Influence; 4],
    /// The surface in [`HairBody::surfaces`], and one of its vertices.
    pub surface: u32,
    pub vertex: u32,
}

/// Where the values that change lie in a vertex of the mesh, in words of four bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VertexWords {
    pub stride: u32,
    pub position: u32,
    pub normal: u32,
    pub tangent: u32,
}

/// The sizes of the buffers of moving hair, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HairBytes {
    /// The rest data in the renderer and in the main memory, once for all actors with the
    /// same [`HairRig`].
    pub shared: usize,
    /// The state and the moved vertices of each actor.
    pub actor: usize,
    /// The mesh of each actor, [`HairRig::mesh`], in the renderer and in the main memory.
    pub mesh: usize,
}

/// The rest data of the moving hair of one build on one dressed body.
pub struct HairRig {
    mesh: Mesh,
    pub(super) words: VertexWords,
    pub(super) anchors: Vec<Vec<Influence>>,
    pub(super) chains: Vec<Chain>,
    pub(super) nodes: Vec<Node>,
    pub(super) bindings: Vec<Binding>,
    pub(super) samples: Vec<Sample>,
    /// How far a point of the body reaches along its surface.
    pub(super) reach: f32,
    /// The map of the head and where it lies.
    pub(super) contact: Contact,
    pub(super) head: u32,
    /// The rest bounds of what each anchor carries, with the reach of its free hair.
    boxes: Vec<(u32, Bounds)>,
}

impl HairRig {
    /// `mesh` is the rest mesh of `surface`, the full surface of the build, with the values
    /// that the hair material reads.
    pub fn new(
        (build, surface): (&HairBuild, &HairSurface),
        style: Style,
        mesh: &Mesh,
        body: HairBody<'_>,
    ) -> HumanResult<Self> {
        let words = vertex_words(mesh)?;
        let count = build.vertices();
        if [surface.geometry.positions.len(), mesh.count_vertices()] != [count; 2] {
            return Err(invalid("the mesh has other vertices than its hair"));
        }
        let skin = body
            .surfaces
            .first()
            .ok_or_else(|| invalid("moving hair needs a body"))?;
        let contact = Contact::new(body.landmarks, skin.geometry)?;
        let mut builder = Builder {
            build,
            surface,
            contact: &contact,
            anchors: Vec::new(),
            chains: Vec::new(),
            locks: Vec::new(),
            nodes: Vec::new(),
        };
        let bindings = builder.bind(style)?;
        let top = build.guides.iter().map(|g| (g.knots[0].y, &g.weights));
        let top = top.max_by(|a, b| a.0.total_cmp(&b.0));
        let head = top.map_or(0, |(_, weights)| builder.anchor(weights));
        let Builder {
            anchors,
            chains,
            locks,
            mut nodes,
            ..
        } = builder;
        let (samples, reach) = samples(body, &contact, &chains, &nodes);
        let mut around = vec![Vec::new(); nodes.len()];
        for binding in bindings.iter().filter(|b| b.chain != NO_CHAIN) {
            let node = binding.from + u32::from(binding.share > 0.5);
            around[node as usize].push(binding.offset);
        }
        for chain in &chains {
            let range = chain.first as usize..(chain.first + chain.count) as usize;
            rest_on(
                chain.origin,
                &mut nodes[range.clone()],
                &around[range],
                |at| nearest(&samples, reach, at),
            );
        }
        link(&chains, &locks, &mut nodes);
        let mut mesh = mesh.clone();
        if mesh.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX) {
            // The same vertex layout draws with the pipeline of the skinned hair, which the
            // renderer has already.
            let joints = VertexAttributeValues::Uint16x4(vec![[0; 4]; count]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, joints);
            let weights = vec![[1.0, 0.0, 0.0, 0.0]; count];
            mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
        }
        mesh.set_skinned_mesh_bounds(None);
        let boxes = boxes(&surface.geometry.positions, &bindings, &chains, &nodes);
        Ok(Self {
            mesh,
            words,
            head,
            anchors,
            chains,
            nodes,
            bindings,
            samples,
            reach,
            contact,
            boxes,
        })
    }

    /// A mesh for the moving hair of one actor. The solver writes its vertices in the space
    /// of the root, after skinning. Where the rest mesh has joints, so has this one, but all
    /// its vertices follow the first joint alone: give it a skin with the root as its only
    /// joint and the identity as the inverse bind pose. The main world keeps the rest pose:
    /// only the GPU has the moved vertices.
    pub fn mesh(&self) -> Mesh {
        self.mesh.clone()
    }

    /// The vertices of the mesh as its buffer holds them.
    pub(super) fn rest(&self) -> Vec<u8> {
        self.mesh.create_packed_vertex_buffer_data()
    }

    /// The number of chains, and of the nodes in them.
    pub fn size(&self) -> (usize, usize) {
        (self.chains.len(), self.nodes.len())
    }

    /// The bytes that this data and the buffers of its actors take.
    pub fn bytes(&self) -> HairBytes {
        let vertices = self.bindings.len() * self.words.stride as usize * 4;
        let bindings = self.bindings.len() * Binding::min_size().get() as usize;
        // The nodes, and the state of a start.
        let nodes = self.nodes.len() * (Node::min_size().get() as usize + 48);
        let skull = size_of_val(self.contact.skull().0);
        let indices = self.mesh.get_index_buffer_bytes().map_or(0, <[u8]>::len);
        // The state, the links and the shown place of each node. The points of the body now
        // and before.
        let state = self.nodes.len() * (48 + 16 + 32) + self.samples.len() * 32 * 3;
        // The renderer and the main memory both have the rest data.
        HairBytes {
            shared: 2 * (vertices + bindings + nodes + skull) + indices,
            actor: vertices + state,
            mesh: 2 * (vertices + indices),
        }
    }

    /// Where the hair can be for these skin matrices, in their space. It holds every shape
    /// that the free hair can take.
    pub fn bounds(&self, joints: &[Mat4]) -> Option<Bounds> {
        let mut all: Option<Bounds> = None;
        for (anchor, rest) in &self.boxes {
            let m = skin_matrix(&self.anchors[*anchor as usize], joints)?;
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
}

fn invalid(message: &str) -> human_core::HumanError {
    error(ErrorCode::HumanGeometry, message)
}

/// The weighted sum of the matrices of the joints of an anchor.
pub(super) fn skin_matrix(weights: &[Influence], joints: &[Mat4]) -> Option<Mat4> {
    if weights.is_empty() {
        return Some(Mat4::IDENTITY);
    }
    let mut sum = Mat4::ZERO;
    for influence in weights {
        sum += *joints.get(influence.bone as usize)? * influence.weight;
    }
    Some(sum)
}

fn vertex_words(mesh: &Mesh) -> HumanResult<VertexWords> {
    let mut words = VertexWords {
        stride: 0,
        position: u32::MAX,
        normal: u32::MAX,
        tangent: u32::MAX,
    };
    // The buffer holds the attributes in this order.
    for (attribute, _) in mesh.attributes() {
        for (known, place) in [
            (Mesh::ATTRIBUTE_POSITION, &mut words.position),
            (Mesh::ATTRIBUTE_NORMAL, &mut words.normal),
            (Mesh::ATTRIBUTE_TANGENT, &mut words.tangent),
        ] {
            if attribute.id == known.id && attribute.format == known.format {
                *place = words.stride;
            }
        }
        words.stride += (attribute.format.size() / 4) as u32;
    }
    if [words.position, words.normal, words.tangent].contains(&u32::MAX) {
        return Err(invalid("moving hair needs positions, normals and tangents"));
    }
    Ok(words)
}

/// The middle of a strip as the builder drew it: a point for each distance from the root.
#[derive(Default)]
struct Line {
    arcs: Vec<f32>,
    points: Vec<Vec3>,
}

impl Line {
    fn new(mut samples: Vec<(f32, Vec3)>) -> Self {
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        samples.dedup_by(|a, b| a.0 - b.0 < 1e-6);
        let (arcs, points) = samples.into_iter().unzip();
        Self { arcs, points }
    }

    fn polyline(points: &[Vec3]) -> Self {
        let mut arcs = vec![0.0f32];
        for pair in points.windows(2) {
            arcs.push(arcs[arcs.len() - 1] + pair[0].distance(pair[1]));
        }
        Self {
            arcs,
            points: points.to_vec(),
        }
    }

    fn length(&self) -> f32 {
        self.arcs.last().copied().unwrap_or(0.0)
    }

    fn at(&self, arc: f32) -> Vec3 {
        let k = self.arcs.partition_point(|&a| a <= arc);
        let k = k.clamp(1, self.arcs.len() - 1);
        let (a, b) = (self.arcs[k - 1], self.arcs[k]);
        let t = ((arc - a) / (b - a)).clamp(0.0, 1.0);
        self.points[k - 1].lerp(self.points[k], t)
    }

    /// The mean of the line around a point, over `wide` to each side where it is that long.
    fn mean(&self, arc: f32, wide: f32) -> Vec3 {
        const STEPS: i32 = 12;
        let wide = wide.min(arc).min(self.length() - arc).max(0.0);
        (-STEPS..=STEPS)
            .map(|k| self.at(arc + wide * k as f32 / STEPS as f32))
            .sum::<Vec3>()
            / (2 * STEPS + 1) as f32
    }

    /// The distance along the line of its point nearest to `p`.
    fn nearest(&self, p: Vec3) -> f32 {
        let mut best = (f32::INFINITY, 0.0);
        for (k, pair) in self.points.windows(2).enumerate() {
            let way = pair[1] - pair[0];
            let t = (p - pair[0]).dot(way) / way.length_squared().max(1e-12);
            let t = t.clamp(0.0, 1.0);
            let far = p.distance_squared(pair[0] + way * t);
            if far < best.0 {
                let (a, b) = (self.arcs[k], self.arcs[k + 1]);
                best = (far, a + (b - a) * t);
            }
        }
        best.1
    }
}

/// Where the hair of a chain begins to move, and how its distances map to nodes.
#[derive(Clone, Copy)]
struct Span {
    chain: u32,
    first: u32,
    count: u32,
    start: f32,
    step: f32,
}

struct Builder<'a> {
    build: &'a HairBuild,
    surface: &'a HairSurface,
    contact: &'a Contact,
    anchors: Vec<Vec<Influence>>,
    chains: Vec<Chain>,
    /// What each chain belongs to: a lock, or the bundle of a tie.
    locks: Vec<(bool, u32)>,
    nodes: Vec<Node>,
}

impl Builder<'_> {
    fn anchor(&mut self, weights: &[Influence]) -> u32 {
        let known = self.anchors.iter().position(|a| a == weights);
        known.unwrap_or_else(|| {
            self.anchors.push(weights.to_vec());
            self.anchors.len() - 1
        }) as u32
    }

    /// Make the chains and bind every vertex of the hair.
    fn bind(&mut self, style: Style) -> HumanResult<Vec<Binding>> {
        let build = self.build;
        let bed = build.strips.iter().filter(|s| s.layer == HairLayer::Roots);
        let bed = bed.map(|s| s.guide).collect::<HashSet<_>>();
        let (bound, whole) = groom::bound(style);
        // The chain of each braid, by the ID of its bundle.
        let mut braids = BTreeMap::new();
        for bundle in build.bundles.iter().filter(|_| whole) {
            let line = Line::polyline(&bundle.knots);
            let anchor = self.anchor(&bundle.weights);
            let radii = Line {
                points: bundle.radii.iter().map(|r| Vec3::X * *r).collect(),
                arcs: line.arcs.clone(),
            };
            let radius = |arc| radii.at(arc).x;
            let start = self.release(&line, 0.0, bound);
            let span = self.chain(&line, start, anchor, bound, radius);
            if let Some(span) = span {
                self.locks.push((true, bundle.id));
                braids.insert(bundle.id, (line, span));
            }
        }
        let mut strands = HashMap::with_capacity(build.guides.len());
        for guide in &build.guides {
            let line = Line::new(guide.curve.iter().map(|&(p, arc)| (arc, p)).collect());
            if line.points.len() < 2 {
                continue;
            }
            let own = self.anchor(&guide.weights);
            let tie = guide.bundle.and_then(|id| {
                let bundle = build.bundles.iter().find(|b| b.id == id)?;
                Some((bundle, line.nearest(guide.knots[bundle.tie as usize])))
            });
            let (anchor, start, groom) = match tie {
                Some((bundle, arc)) => {
                    let start = self.release(&line, arc, bound);
                    (self.anchor(&bundle.weights), start, bound)
                }
                None => {
                    let groom = groom::loose(style);
                    (own, self.release(&line, 0.0, groom), groom)
                }
            };
            let braid = guide.bundle.and_then(|id| braids.get(&id));
            let span = if braid.is_some() || bed.contains(&guide.id) {
                None
            } else {
                self.chain(&line, start, anchor, groom, |_| 0.0)
            };
            if span.is_some() {
                let lock = guide.bundle.map(|id| (true, id));
                self.locks.push(lock.unwrap_or((false, guide.lock)));
            }
            let tie = tie.map(|(_, arc)| arc);
            strands.insert(
                guide.id,
                Strand {
                    guide,
                    own,
                    anchor,
                    tie,
                    span,
                },
            );
        }
        let surface = self.surface;
        let mut bindings = Vec::with_capacity(build.vertices());
        for (k, row) in build.rows().enumerate() {
            let known = &build.strips[row.strip];
            for i in [2 * k, 2 * k + 1] {
                let at = surface.geometry.positions[i];
                let Some(strand) = strands.get(&known.guide) else {
                    bindings.push(self.wound(known.guide, at, row.point, &braids)?);
                    continue;
                };
                let past = strand.tie.is_some_and(|tie| row.arc >= tie);
                let braid = strand.guide.bundle.and_then(|id| braids.get(&id));
                let braid = braid.filter(|_| past).and_then(|(line, span)| {
                    let along = line.nearest(row.point);
                    (along > span.start).then_some((*span, along))
                });
                bindings.push(match (braid, strand.span) {
                    (Some((span, along)), _) => self.beside(span, along, at),
                    (_, Some(span)) if row.arc > span.start => self.beside(span, row.arc, at),
                    _ => {
                        let [from, to] = [strand.own, strand.anchor];
                        let [a, b] = [from, to].map(|a| &self.anchors[a as usize][..]);
                        let weights = surface.skin_weights.get(i);
                        let weights =
                            weights.ok_or_else(|| invalid("moving hair needs skin weights"))?;
                        Binding::held(from, to, share(a, b, weights))
                    }
                });
            }
        }
        Ok(bindings)
    }

    /// The hair around a tie follows the braid, or stays with the bundle.
    fn wound(
        &mut self,
        id: u32,
        at: Vec3,
        middle: Vec3,
        braids: &BTreeMap<u32, (Line, Span)>,
    ) -> HumanResult<Binding> {
        if let Some((line, span)) = braids.get(&id) {
            // The whole lock turns with the axis at its knot.
            let along = line.nearest(middle);
            if along > span.start {
                return Ok(self.beside(*span, along, at));
            }
        }
        let bundle = self.build.bundles.iter().find(|b| b.id == id);
        let bundle = bundle.ok_or_else(|| invalid("a hair vertex names no guide"))?;
        let anchor = self.anchor(&bundle.weights);
        Ok(Binding::held(anchor, anchor, 0.0))
    }

    /// The distance along a line at which the hair hangs: the first place past `from` that is
    /// low enough on the head and where the path falls. Hair that rises from its root or its
    /// tie, or that lies on the head, keeps its shape.
    fn release(&self, line: &Line, from: f32, groom: Groom) -> f32 {
        let latest = from + groom.still * (line.length() - from);
        let mut arc = from.max(EARLIEST);
        while arc < latest {
            let v = line.at(arc) - self.contact.center;
            let [a, b] = [arc - 0.01, arc + 0.01].map(|arc| line.mean(arc, groom.smooth));
            if v.y < groom.dome * v.length() && b.y - a.y < FALLS * a.distance(b) {
                return arc;
            }
            arc += 0.004;
        }
        latest.max(EARLIEST)
    }

    /// Lay a chain along a line, free from `start` on. `radius` tells how far the hair
    /// reaches around the line. Hair that is too short, or under the skin, stays with the
    /// head.
    fn chain(
        &mut self,
        line: &Line,
        start: f32,
        anchor: u32,
        groom: Groom,
        radius: impl Fn(f32) -> f32,
    ) -> Option<Span> {
        let free = line.length() - start;
        // The path of a coil is longer than the coil.
        let mean = |arc: f32| line.mean(arc, groom.smooth);
        let long = (0..12)
            .map(|k| [k, k + 1].map(|k| mean(start + free * k as f32 / 12.0)))
            .map(|[a, b]| a.distance(b))
            .sum::<f32>();
        if free <= 0.0 || long < SHORTEST {
            return None;
        }
        let segments = (long / groom.spacing).round() as usize;
        let segments = segments.clamp(2, MOST_NODES - HELD);
        let step = free / segments as f32;
        let mut points = vec![Vec3::ZERO];
        points.extend((0..=segments).map(|k| mean(start + step * k as f32)));
        points[0] = if start > 0.3 * step {
            mean((start - step).max(0.0))
        } else {
            points[1] * 2.0 - points[2]
        };
        // Hair that lies under the skin has no room to move.
        let under = |p: &Vec3| self.contact.height(*p).is_some_and(|h| h < -CLEAR);
        if points[HELD..].iter().any(under) {
            return None;
        }
        let origin = points[1];
        let chain = self.chains.len() as u32;
        let first = self.nodes.len() as u32;
        self.chains.push(Chain {
            origin,
            first,
            count: points.len() as u32,
            anchor,
            drag: groom.drag,
            damping: groom.damping,
            bend: groom.bend,
        });
        let way = |k: usize| (points[k + 1] - points[k]).normalize_or(Vec3::NEG_Y);
        for (k, &p) in points.iter().enumerate() {
            let last = points.len() - 1;
            // The tension of a segment carries the nodes below it. What it leaves over at a
            // node is the force that keeps the rest shape.
            let below = |k: usize| (last + 1 - k) as f32;
            let mut load = way(k.max(1) - 1) * below(k);
            if k < last {
                load -= way(k) * below(k + 1);
            }
            let arc = start + step * (k.max(1) - 1) as f32;
            let away = (k.max(1) - 1) as f32 * long / segments as f32;
            let near = (-away / groom.fade).exp();
            let height = self.contact.least(p, BESIDE) - radius(arc);
            self.nodes.push(Node {
                place: p - origin,
                length: points.get(k + 1).map_or(0.0, |q| p.distance(*q)),
                load: load * GRAVITY,
                level: smooth(0.0, 0.1, away),
                hold: groom.hold[1] + (groom.hold[0] - groom.hold[1]) * near,
                height: volume(height) + radius(arc),
                gap: CLEAR,
                give: if k < HELD { 0.0 } else { groom.give },
                near: UVec4::splat(NO_CHAIN),
                far: Vec4::ZERO,
                chain,
            });
        }
        Some(Span {
            chain,
            first,
            count: points.len() as u32,
            start,
            step,
        })
    }

    /// Bind a vertex beside its chain at a distance along the line of the chain.
    fn beside(&self, span: Span, arc: f32, at: Vec3) -> Binding {
        let u = 1.0 + ((arc - span.start) / span.step).max(0.0);
        let k = (u as u32).min(span.count - 2);
        let share = (u - k as f32).min(1.0);
        let nodes = &self.nodes[span.first as usize..(span.first + span.count) as usize];
        let origin = self.chains[span.chain as usize].origin;
        let after = span.count - 1 - k;
        let curve = curve(|i| nodes[i].place, k as usize, share, after as usize);
        Binding {
            from: span.first + k,
            to: after,
            share,
            chain: span.chain,
            offset: at - origin - curve,
        }
    }
}

/// The least height above the head for hair that rests at a height. Hair on the head keeps a
/// part of its height, so that nothing presses a lock flat. The head does not carry the hair
/// that hangs far from it.
fn volume(height: f32) -> f32 {
    let firm = FIRM * (1.0 - smooth(0.03, 0.05, height));
    height.min(0.004) + firm * (height - 0.004).max(0.0)
}

/// The point of the curve through the nodes of a chain, `share` of the way from node `k` to
/// the next one. `after` nodes follow node `k`. The shader does the same.
pub(super) fn curve(node: impl Fn(usize) -> Vec3, k: usize, share: f32, after: usize) -> Vec3 {
    let (a, b) = (node(k), node(k + 1));
    let from = (b - node(k - 1)) * 0.5;
    let to = if after > 1 {
        (node(k + 2) - a) * 0.5
    } else {
        b - a
    };
    let t = share;
    let s = 1.0 - t;
    a * ((1.0 + 2.0 * t) * s * s)
        + b * (t * t * (3.0 - 2.0 * t))
        + from * (t * s * s)
        + to * (-t * t * s)
}

impl Binding {
    fn held(from: u32, to: u32, share: f32) -> Self {
        Self {
            from,
            to,
            share,
            chain: NO_CHAIN,
            offset: Vec3::ZERO,
        }
    }
}

/// What carries the vertices of a guide.
struct Strand<'a> {
    guide: &'a HairGuide,
    /// The anchors of its root and of its chain.
    own: u32,
    anchor: u32,
    /// The distance of its tie from its root.
    tie: Option<f32>,
    span: Option<Span>,
}

/// The share of `to` in a mix of two lists of influences.
fn share(from: &[Influence], to: &[Influence], mix: &[Influence]) -> f32 {
    let of = |list: &[Influence], bone: u32| {
        let known = list.iter().find(|w| w.bone == bone);
        known.map_or(0.0, |w| w.weight)
    };
    let (mut part, mut all) = (0.0, 0.0);
    for Influence { bone, .. } in from.iter().chain(to) {
        let way = of(to, *bone) - of(from, *bone);
        part += (of(mix, *bone) - of(from, *bone)) * way;
        all += way * way;
    }
    if all > 1e-9 {
        (part / all).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Points of the body and of the garments near the hair, evenly spread. The map of the head
/// covers the head itself.
fn samples(
    body: HairBody<'_>,
    contact: &Contact,
    chains: &[Chain],
    nodes: &[Node],
) -> (Vec<Sample>, f32) {
    // How far the free hair of each chain reaches from its origin.
    let reach = chains
        .iter()
        .map(|c| {
            let nodes = &nodes[c.first as usize..(c.first + c.count) as usize];
            let long = nodes[1..].iter().map(|n| n.length).sum::<f32>();
            (c.origin, long + 0.03)
        })
        .collect::<Vec<_>>();
    let mut points = Vec::new();
    for (surface, obstacle) in body.surfaces.iter().enumerate() {
        let geometry = obstacle.geometry;
        if obstacle.weights.len() != geometry.positions.len() {
            continue;
        }
        let used = geometry.indices.iter().copied().collect::<HashSet<_>>();
        let mut used = used.into_iter().collect::<Vec<_>>();
        used.sort_unstable();
        for vertex in used {
            let place = geometry.positions[vertex as usize];
            let weights = &obstacle.weights[vertex as usize];
            let with_head = weights
                .iter()
                .filter(|w| body.head.get(w.bone as usize) == Some(&true))
                .map(|w| w.weight)
                .sum::<f32>();
            // The map of the head covers the face, the jaw and the ears, and hides what lies
            // under them. No hair comes to rest on a side that faces down.
            let height = contact.height(place);
            let normal = geometry.normals[vertex as usize];
            let near = |(o, r): &(Vec3, f32)| place.distance_squared(*o) < r * r;
            if with_head > 0.5 && height.is_some()
                || height.is_some_and(|h| h < -0.003)
                || normal.y < -0.5
                || !reach.iter().any(near)
            {
                continue;
            }
            points.push(Sample {
                place,
                normal,
                weights: strongest(weights),
                surface: surface as u32,
                vertex,
            });
        }
    }
    uncover(&mut points);
    let mut cell = SAMPLE_CELL;
    loop {
        let chosen = spread(&points, cell);
        if chosen.len() <= MOST_SAMPLES {
            return (grouped(chosen), 1.6 * cell);
        }
        cell *= 1.1;
    }
}

/// Sort points into groups of [`GROUP`] neighbors, with the most central point of each group
/// first. A node that is far from the first point skips the group.
fn grouped(mut points: Vec<Sample>) -> Vec<Sample> {
    fn split(points: &mut [Sample]) {
        let places = || points.iter().map(|p| p.place);
        if points.len() <= GROUP {
            let middle = places().sum::<Vec3>() / points.len().max(1) as f32;
            let far = |k: usize| points[k].place.distance_squared(middle);
            let first = (0..points.len()).min_by(|&a, &b| far(a).total_cmp(&far(b)));
            if let Some(first) = first {
                points.swap(0, first);
            }
            return;
        }
        let low = places().fold(Vec3::MAX, Vec3::min);
        let high = places().fold(Vec3::MIN, Vec3::max);
        let axis = (high - low).max_position();
        // Only the last group can have fewer points.
        let half = points.len().div_ceil(GROUP) / 2 * GROUP;
        points.select_nth_unstable_by(half, |a, b| a.place[axis].total_cmp(&b.place[axis]));
        let (left, right) = points.split_at_mut(half);
        split(left);
        split(right);
    }
    split(&mut points);
    points
}

/// One point for each cell of a grid: the one nearest to the middle of the points in it, with
/// their mean normal.
fn spread(points: &[Sample], cell: f32) -> Vec<Sample> {
    let mut cells = BTreeMap::<[i32; 3], Vec<usize>>::new();
    for (i, p) in points.iter().enumerate() {
        let key = (p.place / cell).floor().to_array().map(|v| v as i32);
        cells.entry(key).or_default().push(i);
    }
    let mut chosen = Vec::with_capacity(cells.len());
    for list in cells.into_values() {
        let sum =
            |value: fn(&Sample) -> Vec3| list.iter().map(|&i| value(&points[i])).sum::<Vec3>();
        let normal = sum(|p| p.normal);
        // The two sides of a hem or of a collar meet here. Neither tells where outside is.
        if normal.length() < 0.35 * list.len() as f32 {
            continue;
        }
        let middle = sum(|p| p.place) / list.len() as f32;
        let nearest = list.iter().copied().min_by(|&a, &b| {
            let far = |i: usize| points[i].place.distance_squared(middle);
            far(a).total_cmp(&far(b))
        });
        let mut sample = points[nearest.expect("a cell has points")];
        sample.normal = normal.normalize();
        chosen.push(sample);
    }
    chosen
}

fn strongest(weights: &[Influence]) -> [Influence; 4] {
    let mut sorted = weights.to_vec();
    sorted.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    sorted.resize(
        4,
        Influence {
            bone: 0,
            weight: 0.0,
        },
    );
    let sum = sorted.iter().map(|w| w.weight).sum::<f32>().max(1e-6);
    std::array::from_fn(|i| Influence {
        weight: sorted[i].weight / sum,
        ..sorted[i]
    })
}

/// Remove the points of the skin that a garment covers. Hair lies on the garment.
fn uncover(points: &mut Vec<Sample>) {
    let cell = |p: Vec3| (p / COVER).floor().to_array().map(|v| v as i32);
    let mut cells = HashMap::<[i32; 3], Vec<Vec3>>::new();
    for point in points.iter().filter(|p| p.surface > 0) {
        cells
            .entry(cell(point.place))
            .or_default()
            .push(point.place);
    }
    points.retain(|point| {
        if point.surface > 0 {
            return true;
        }
        let [x, y, z] = cell(point.place);
        let near = (0..27).map(|k| [x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1]);
        !near.filter_map(|key| cells.get(&key)).flatten().any(|p| {
            let way = *p - point.place;
            let above = way.dot(point.normal);
            (-0.004..COVER).contains(&above)
                && way.length_squared() - above * above < (0.5 * COVER).powi(2)
        })
    });
}

/// Set the distances that the nodes of a chain keep from the body and from the garments.
///
/// The style is fitted to the bare body. Hair that rests nearer to the skin than its thickness
/// keeps its rest distance. Hair that rests inside a garment comes out of it where its free
/// length allows this; short hair under a collar stays there.
fn rest_on(
    origin: Vec3,
    nodes: &mut [Node],
    around: &[Vec<Vec3>],
    below: impl Fn(Vec3) -> Option<Below>,
) {
    let mut away = 0.0;
    let mut out = true;
    let mut least = Vec::with_capacity(nodes.len());
    for (k, (node, hair)) in nodes.iter_mut().zip(around).enumerate() {
        let at = origin + node.place;
        let near = below(at);
        node.gap = CLEAR + underside(hair, near.map(|b| b.normal));
        // The least height of the places around the node, as the surface has edges.
        let ways = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z].into_iter();
        let height = ways
            .flat_map(|way| [way, -way])
            .filter_map(|way| below(at + way * 0.008))
            .map(|b| b.height)
            .fold(f32::INFINITY, f32::min);
        least.push(height);
        if near.is_some_and(|b| b.surface == 0) {
            node.gap = node.gap.min(height);
        }
        out &= k < HELD || node.gap - height < 0.5 * away;
        if k > 0 {
            away += node.length;
        }
    }
    if !out {
        for (node, height) in nodes.iter_mut().zip(least) {
            node.gap = node.gap.min(height);
        }
    }
}

/// How far the hair around a node reaches below it: toward the surface near it, or on any
/// side where the hair hangs free at rest.
fn underside(hair: &[Vec3], normal: Option<Vec3>) -> f32 {
    let mut below = hair
        .iter()
        .map(|offset| normal.map_or_else(|| 0.7 * offset.length(), |n| -offset.dot(n)))
        .collect::<Vec<_>>();
    if below.is_empty() {
        return 0.0;
    }
    // A few stray hairs do not lift their lock.
    let most = below.len() * 9 / 10;
    let (_, below, _) = below.select_nth_unstable_by(most, f32::total_cmp);
    below.clamp(0.0, THICKEST)
}

/// How far above and below its plane a point of the body acts, and its size in the weights of
/// the planes, in meters. The shader has the same.
pub(super) const ABOVE: f32 = 0.06;
pub(super) const BELOW: f32 = 0.05;
pub(super) const SOFT: f32 = 0.006;

/// The surface through the points of the body near a place.
#[derive(Clone, Copy)]
struct Below {
    /// The height of the place above the surface, negative inside.
    height: f32,
    normal: Vec3,
    /// The surface with the greatest part in it.
    surface: u32,
}

/// The surface near a place: the mean of the planes of the points beside it, by the nearness of
/// each. `None` where the surface does not reach.
fn nearest(samples: &[Sample], reach: f32, at: Vec3) -> Option<Below> {
    let (mut sum, mut all, mut normal) = (0.0f32, 0.0f32, Vec3::ZERO);
    let mut most = (0.0f32, 0);
    for sample in samples {
        let way = at - sample.place;
        let above = way.dot(sample.normal);
        let far = way.length_squared();
        let beside = (far - above * above) / (reach * reach);
        if beside < 1.0 && above < ABOVE && above > -BELOW {
            let share = (1.0 - beside).powi(2) / (far / (SOFT * SOFT) + 1.0).powi(4);
            sum += above * share;
            all += share;
            normal += sample.normal * share;
            if share > most.0 {
                most = (share, sample.surface);
            }
        }
    }
    (all > 0.0).then(|| Below {
        height: sum / all,
        normal: normal.normalize_or_zero(),
        surface: most.1,
    })
}

/// Let nodes of neighboring chains know each other, up to four for each node and always both
/// ways.
fn link(chains: &[Chain], locks: &[(bool, u32)], nodes: &mut [Node]) {
    let mut cells = HashMap::<[i32; 3], Vec<usize>>::new();
    let place = |n: &Node| chains[n.chain as usize].origin + n.place;
    let cell = |p: Vec3| (p / NEAR).floor().to_array().map(|v| v as i32);
    let free = (0..nodes.len()).filter(|&i| nodes[i].give > 0.0);
    for i in free.clone() {
        cells.entry(cell(place(&nodes[i]))).or_default().push(i);
    }
    let mut pairs = Vec::new();
    for i in free {
        let p = place(&nodes[i]);
        let [x, y, z] = cell(p);
        for k in 0..27 {
            let near = [x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1];
            for &j in cells.get(&near).into_iter().flatten() {
                let far = p.distance(place(&nodes[j]));
                if j > i && nodes[j].chain != nodes[i].chain && far < NEAR {
                    pairs.push((far, i, j));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut met = HashSet::new();
    let mut used = vec![0usize; nodes.len()];
    for (far, i, j) in pairs {
        let (a, b) = (nodes[i].chain, nodes[j].chain);
        // One link for each node and chain: the nearest.
        if used[i] == 4 || used[j] == 4 || met.contains(&(i, b)) || met.contains(&(j, a)) {
            continue;
        }
        met.extend([(i, b), (j, a)]);
        let far = if locks[a as usize] == locks[b as usize] {
            far
        } else {
            -far
        };
        for (from, to) in [(i, j), (j, i)] {
            nodes[from].near[used[from]] = to as u32;
            nodes[from].far[used[from]] = far;
            used[from] += 1;
        }
    }
}

/// The rest bounds of what each anchor carries, with every place that its free hair reaches.
fn boxes(
    positions: &[Vec3],
    bindings: &[Binding],
    chains: &[Chain],
    nodes: &[Node],
) -> Vec<(u32, Bounds)> {
    let mut boxes = BTreeMap::<u32, Bounds>::new();
    let mut add = |anchor: u32, p: Vec3, far: f32| {
        let (min, max) = (p - far, p + far);
        let b = boxes.entry(anchor).or_insert(Bounds { min, max });
        b.min = b.min.min(min);
        b.max = b.max.max(max);
    };
    let mut wide = vec![0.0f32; chains.len()];
    for (binding, &p) in bindings.iter().zip(positions) {
        if binding.chain == NO_CHAIN {
            add(binding.from, p, 0.0);
            add(binding.to, p, 0.0);
        } else {
            let wide = &mut wide[binding.chain as usize];
            *wide = wide.max(binding.offset.length());
        }
    }
    for (chain, wide) in chains.iter().zip(wide) {
        let nodes = &nodes[chain.first as usize..(chain.first + chain.count) as usize];
        let long = nodes[1..].iter().map(|n| n.length).sum::<f32>();
        // A chain stretches a little before it is short again.
        add(chain.anchor, chain.origin, 1.05 * long + wide);
    }
    boxes.into_iter().collect()
}

/// The turn of a skin matrix, without its scale and shear.
pub(super) fn turn(m: &Mat4) -> Quat {
    let x = m.x_axis.truncate().normalize_or(Vec3::X);
    let y = m.y_axis.truncate().reject_from_normalized(x);
    let y = y.normalize_or(x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(vertex: u32, place: Vec3) -> Sample {
        Sample {
            place,
            normal: Vec3::Y,
            weights: [Influence {
                bone: 0,
                weight: 0.25,
            }; 4],
            surface: 0,
            vertex,
        }
    }

    #[test]
    fn neighbors_share_a_group_with_its_middle_first() {
        for count in [0, 1, 15, 16, 17, 100, 517] {
            // A bent sheet, like a shoulder.
            let points = (0..count).map(|i| {
                let (x, z) = ((i % 23) as f32 * 0.02, (i / 23) as f32 * 0.02);
                point(i, Vec3::new(x, -x * x, z))
            });
            let sorted = grouped(points.collect());
            let mut all = sorted.iter().map(|p| p.vertex).collect::<Vec<_>>();
            all.sort_unstable();
            assert_eq!(all, (0..count).collect::<Vec<_>>());
            // The first rows alone are too long for compact groups.
            for group in sorted.chunks(GROUP).filter(|_| count >= 100) {
                let widest = |from: &Sample| {
                    let far = group.iter().map(|p| p.place.distance(from.place));
                    far.fold(0.0, f32::max)
                };
                // Sixteen points of a grid of 2 cm lie within a few steps of their middle.
                assert!(widest(&group[0]) < 0.11, "{count}: {}", widest(&group[0]));
            }
        }
    }

    #[test]
    fn the_shader_has_the_same_groups() {
        let shader = include_str!("solver.wesl");
        assert!(shader.contains(&format!("const GROUP: u32 = {GROUP}u;")));
    }
}

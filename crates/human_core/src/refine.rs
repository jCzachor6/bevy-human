//! A finer surface over the polygons of a mesh.
//!
//! The logical mesh of a body or a garment stays as it is: targets, landmarks, painted
//! regions, fits, weights and masks all work on its vertices. The drawn surface is made from it
//! as late as possible. It is the Catmull–Clark surface of the polygons, and each of its
//! vertices is at the exact limit position with the exact limit normal, so a coarse level lies on
//! the same smooth surface as a fine one.
//!
//! A Catmull–Clark surface lies inside its polygons: fingers get thin and lips part. The
//! control points are therefore first moved out until the surface meets the logical vertices
//! again. What is built on the logical mesh then still sits on the drawn surface.
//!
//! The stencils depend only on the topology. They are made once per mesh and level; a build
//! only applies them.
use crate::{
    ErrorCode, HumanError, HumanResult, Vec2, Vec3,
    geometry::{BaseModel, Corner, RenderGeometry},
    rig::{Influence, merge_weights},
};
use glam::Vec4;
use std::{
    collections::HashMap,
    f64::consts::PI,
    sync::{Arc, OnceLock},
};

/// The finest level: two steps, or 32 triangles for each quad.
pub const MAX_SUBDIVISION: u8 = 2;
/// How often the control points move by the rest of their error. More steps follow the
/// logical vertices closer, and fewer keep the surface calmer between them. Six bring the
/// eyelids of `hm08` within a tenth of a millimetre.
pub(crate) const SETTLE: usize = 6;
/// Influences below this share do not move a vertex visibly.
const LEAST_INFLUENCE: f32 = 0.004;
const NONE: u32 = u32::MAX;

fn error(message: &str) -> HumanError {
    HumanError::new(ErrorCode::HumanGeometry, "/geometry/subdivision", message)
}

/// The polygons of a mesh that a finer surface can cover, with the stencils of each level.
/// Copies share the stencils.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subdivision(Arc<Polygons>);

#[derive(Debug, Default)]
struct Polygons {
    logical: usize,
    uvs: Vec<Vec2>,
    faces: Vec<Vec<Corner>>,
    levels: [OnceLock<Arc<Refinement>>; MAX_SUBDIVISION as usize],
}

impl PartialEq for Polygons {
    /// The stencils follow from the polygons.
    fn eq(&self, other: &Self) -> bool {
        let key = |corner: &Corner| (corner.logical_vertex, corner.uv);
        self.logical == other.logical
            && self.uvs == other.uvs
            && self.faces.len() == other.faces.len()
            && self
                .faces
                .iter()
                .zip(&other.faces)
                .all(|(a, b)| a.iter().map(key).eq(b.iter().map(key)))
    }
}

impl Subdivision {
    /// The polygons of the drawn groups of a mesh. An empty list of groups draws all of them.
    pub fn new(mesh: &BaseModel, groups: &[String]) -> Self {
        Self(Arc::new(Polygons {
            logical: mesh.logical_positions.len(),
            uvs: mesh.uvs.clone(),
            faces: mesh
                .polygons
                .iter()
                .filter(|polygon| groups.is_empty() || groups.contains(&polygon.group))
                .map(|polygon| polygon.corners.clone())
                .collect(),
            levels: Default::default(),
        }))
    }

    /// The stencils of a level from 1 to [`MAX_SUBDIVISION`]. The level 0 has none: the
    /// triangles of the mesh are the surface. So are those of a mesh without polygons.
    pub fn level(&self, level: u8) -> HumanResult<Option<Arc<Refinement>>> {
        if level == 0 || self.0.faces.is_empty() {
            return Ok(None);
        }
        let slot = self
            .0
            .levels
            .get(usize::from(level) - 1)
            .ok_or_else(|| error("a surface has the levels 0, 1 and 2"))?;
        if let Some(made) = slot.get() {
            return Ok(Some(made.clone()));
        }
        let made = Arc::new(Refinement::new(&self.0, level)?);
        Ok(Some(slot.get_or_init(|| made).clone()))
    }
}

/// A row of a sparse matrix: the entries in the order in which the topology gives them.
type Row<const N: usize> = Vec<(u32, [f64; N])>;

fn add<const N: usize>(row: &mut Row<N>, vertex: u32, weight: [f64; N]) {
    match row.iter_mut().find(|(known, _)| *known == vertex) {
        Some((_, sum)) => sum.iter_mut().zip(weight).for_each(|(a, b)| *a += b),
        None => row.push((vertex, weight)),
    }
}

/// The same combination of the rows of a step before.
fn after<const N: usize>(row: &Row<N>, step: &[Row<1>]) -> Row<N> {
    let mut out = Row::with_capacity(16);
    for (vertex, weight) in row {
        for (source, [share]) in &step[*vertex as usize] {
            add(&mut out, *source, weight.map(|w| w * share));
        }
    }
    out
}

/// Sparse rows with shared weights. Nearly all vertices of a mesh have the neighbourhood of a
/// regular grid, so a few hundred lists of weights serve a hundred thousand rows.
#[derive(Clone, Debug)]
struct Stencils<const N: usize> {
    /// The end of the entries of each row, and its list of weights.
    rows: Vec<(u32, u32)>,
    vertices: Vec<u32>,
    /// The start of each list in `weights`.
    lists: Vec<u32>,
    weights: Vec<[f32; N]>,
}

impl<const N: usize> Stencils<N> {
    fn new(rows: &[Row<N>]) -> Self {
        let mut out = Self {
            rows: Vec::with_capacity(rows.len()),
            vertices: Vec::new(),
            lists: Vec::new(),
            weights: Vec::new(),
        };
        let mut known: HashMap<Vec<[u32; N]>, u32> = HashMap::new();
        for row in rows {
            let weights: Vec<[f32; N]> = row.iter().map(|(_, w)| w.map(|v| v as f32)).collect();
            let key = weights.iter().map(|w| w.map(f32::to_bits)).collect();
            let list = *known.entry(key).or_insert_with(|| {
                out.lists.push(out.weights.len() as u32);
                out.weights.extend(&weights);
                out.lists.len() as u32 - 1
            });
            out.vertices.extend(row.iter().map(|(vertex, _)| vertex));
            out.rows.push((out.vertices.len() as u32, list));
        }
        out
    }

    /// The vertices of each row beside their weights.
    fn iter(&self) -> impl Iterator<Item = (&[u32], &[[f32; N]])> {
        let mut start = 0;
        self.rows.iter().map(move |&(end, list)| {
            let vertices = &self.vertices[start..end as usize];
            start = end as usize;
            let at = self.lists[list as usize] as usize;
            (vertices, &self.weights[at..at + vertices.len()])
        })
    }
}

impl Stencils<1> {
    /// Points as weighted means. The sums run over the distances from the first vertex, which
    /// keeps the small steps of a face exact at the height of a head.
    fn points(&self, points: &[Vec4]) -> Vec<Vec4> {
        self.iter()
            .map(|(vertices, weights)| {
                let origin = points[vertices[0] as usize];
                let mut sum = Vec4::ZERO;
                for (&vertex, [weight]) in vertices.iter().zip(weights) {
                    sum += (points[vertex as usize] - origin) * *weight;
                }
                origin + sum
            })
            .collect()
    }
}

/// A polygon mesh between two steps. The corners of face `f` are `starts[f]..starts[f + 1]`.
struct Mesh {
    vertices: usize,
    uvs: Vec<Vec2>,
    starts: Vec<usize>,
    /// The vertex and the texture coordinate of each corner.
    corners: Vec<[u32; 2]>,
}

/// The faces around a vertex in order. Sector `i` lies between the edges `i` and `i + 1`.
enum Ring {
    /// Corners of a closed fan.
    Inner(Vec<usize>),
    /// Corners of an open fan, from one border edge to the other.
    Border(Vec<usize>),
    /// Several fans, or faces that disagree about their front.
    Sharp,
}

struct Edges {
    ends: Vec<[u32; 2]>,
    /// The faces of an edge. A border edge has one, and so has an edge of more than two faces.
    faces: Vec<[u32; 2]>,
    /// The edge from each corner to the next one.
    of_corner: Vec<u32>,
}

impl Mesh {
    fn face(&self, face: usize) -> &[[u32; 2]] {
        &self.corners[self.starts[face]..self.starts[face + 1]]
    }

    fn faces(&self) -> usize {
        self.starts.len() - 1
    }

    fn edges(&self) -> Edges {
        let mut known: HashMap<[u32; 2], u32> = HashMap::with_capacity(self.corners.len());
        let mut out = Edges {
            ends: Vec::new(),
            faces: Vec::new(),
            of_corner: Vec::with_capacity(self.corners.len()),
        };
        let mut crowded = Vec::new();
        for face in 0..self.faces() {
            let corners = self.face(face);
            for (index, [a, _]) in corners.iter().enumerate() {
                let [b, _] = corners[(index + 1) % corners.len()];
                let key = [*a.min(&b), *a.max(&b)];
                let edge = *known.entry(key).or_insert_with(|| {
                    out.ends.push(key);
                    out.faces.push([NONE; 2]);
                    out.ends.len() as u32 - 1
                });
                match &mut out.faces[edge as usize] {
                    [first @ NONE, _] => *first = face as u32,
                    [_, second @ NONE] => *second = face as u32,
                    _ => crowded.push(edge),
                }
                out.of_corner.push(edge);
            }
        }
        for edge in crowded {
            out.faces[edge as usize][1] = NONE;
        }
        out
    }

    /// The corner before and the corner after a corner in its face.
    fn beside(&self, face_of: &[u32], corner: usize) -> [usize; 2] {
        let face = face_of[corner] as usize;
        let (start, end) = (self.starts[face], self.starts[face + 1]);
        let count = end - start;
        let at = corner - start;
        [start + (at + count - 1) % count, start + (at + 1) % count]
    }

    fn face_of(&self) -> Vec<u32> {
        (0..self.faces())
            .flat_map(|face| std::iter::repeat_n(face as u32, self.face(face).len()))
            .collect()
    }

    /// Walk around each vertex. A face with its front to the viewer has its corners against the
    /// clock, so its sector goes from the edge to the next corner to the edge from the corner
    /// before.
    fn rings(&self, edges: &Edges, face_of: &[u32]) -> Vec<Ring> {
        let mut of_vertex = vec![Vec::new(); self.vertices];
        for (corner, [vertex, _]) in self.corners.iter().enumerate() {
            of_vertex[*vertex as usize].push(corner);
        }
        let into = |corner: usize| edges.of_corner[self.beside(face_of, corner)[0]];
        let open = |edge: u32| edges.faces[edge as usize][1] == NONE;
        of_vertex
            .into_iter()
            .map(|corners| {
                let borders = corners
                    .iter()
                    .filter(|c| open(edges.of_corner[**c]))
                    .count();
                let start = match borders {
                    0 => corners.first(),
                    1 => corners.iter().find(|c| open(edges.of_corner[**c])),
                    _ => None,
                };
                let Some(&start) = start else {
                    return Ring::Sharp;
                };
                let mut fan = vec![start];
                while fan.len() < corners.len() {
                    let edge = into(fan[fan.len() - 1]);
                    let next = corners.iter().find(|c| edges.of_corner[**c] == edge);
                    match next {
                        Some(next) if !open(edge) && !fan.contains(next) => fan.push(*next),
                        _ => return Ring::Sharp,
                    }
                }
                let last = into(fan[fan.len() - 1]);
                if borders == 1 && open(last) {
                    Ring::Border(fan)
                } else if borders == 0 && last == edges.of_corner[start] {
                    Ring::Inner(fan)
                } else {
                    Ring::Sharp
                }
            })
            .collect()
    }

    /// One Catmull–Clark step: the finer mesh, and each of its vertices as a mean of the
    /// vertices of this one. The new vertices are first those of this mesh, then one for
    /// each edge, then one for each face.
    fn step(&self) -> (Mesh, Vec<Row<1>>) {
        let edges = self.edges();
        let face_of = self.face_of();
        let rings = self.rings(&edges, &face_of);
        let count = |face: usize| self.face(face).len() as f64;
        let mut rows = Vec::with_capacity(self.vertices + edges.ends.len() + self.faces());
        for (vertex, ring) in rings.iter().enumerate() {
            let own = vertex as u32;
            let mut row = Row::<1>::with_capacity(9);
            match ring {
                Ring::Inner(fan) => {
                    let n = fan.len() as f64;
                    add(&mut row, own, [(n - 2.0) / n]);
                    for &corner in fan {
                        let next = self.corners[self.beside(&face_of, corner)[1]][0];
                        add(&mut row, next, [1.0 / (n * n)]);
                        let face = face_of[corner] as usize;
                        for [other, _] in self.face(face) {
                            add(&mut row, *other, [1.0 / (n * n * count(face))]);
                        }
                    }
                }
                Ring::Border(fan) if fan.len() > 1 => {
                    let first = self.beside(&face_of, fan[0])[1];
                    let last = self.beside(&face_of, fan[fan.len() - 1])[0];
                    row.push((own, [0.75]));
                    row.push((self.corners[first][0], [0.125]));
                    row.push((self.corners[last][0], [0.125]));
                }
                // The corner of a sheet stays a corner.
                _ => row.push((own, [1.0])),
            }
            rows.push(row);
        }
        for (ends, faces) in edges.ends.iter().zip(&edges.faces) {
            let mut row = Row::<1>::with_capacity(6);
            let sharp = faces[1] == NONE;
            for end in ends {
                row.push((*end, [if sharp { 0.5 } else { 0.25 }]));
            }
            for face in faces.iter().filter(|_| !sharp) {
                for [other, _] in self.face(*face as usize) {
                    add(&mut row, *other, [0.25 / count(*face as usize)]);
                }
            }
            rows.push(row);
        }
        rows.extend((0..self.faces()).map(|face| {
            let share = 1.0 / count(face);
            self.face(face).iter().map(|c| (c[0], [share])).collect()
        }));

        // Texture coordinates stay on the straight lines of the painted layout.
        let mut uvs = self.uvs.clone();
        let mut halves: HashMap<[u32; 2], u32> = HashMap::new();
        let mut half = |a: u32, b: u32, uvs: &mut Vec<Vec2>| {
            *halves.entry([a.min(b), a.max(b)]).or_insert_with(|| {
                uvs.push((self.uvs[a as usize] + self.uvs[b as usize]) * 0.5);
                uvs.len() as u32 - 1
            })
        };
        let mut starts = vec![0];
        let mut corners = Vec::with_capacity(self.corners.len() * 4);
        let edge_vertex = |corner: usize| self.vertices as u32 + edges.of_corner[corner];
        for face in 0..self.faces() {
            let own = self.face(face);
            let middle = (self.vertices + edges.ends.len() + face) as u32;
            let sum = own.iter().map(|c| self.uvs[c[1] as usize]).sum::<Vec2>();
            uvs.push(sum / own.len() as f32);
            let center = [middle, uvs.len() as u32 - 1];
            let halves: Vec<[u32; 2]> = (0..own.len())
                .map(|i| {
                    let (a, b) = (own[i][1], own[(i + 1) % own.len()][1]);
                    [edge_vertex(self.starts[face] + i), half(a, b, &mut uvs)]
                })
                .collect();
            for (i, corner) in own.iter().enumerate() {
                let before = halves[(i + own.len() - 1) % own.len()];
                corners.extend([*corner, halves[i], center, before]);
                starts.push(corners.len());
            }
        }
        let mesh = Mesh {
            vertices: rows.len(),
            uvs,
            starts,
            corners,
        };
        (mesh, rows)
    }

    /// The limit of each vertex of a mesh of quads: its position, and two tangents whose cross
    /// product points out of the front of the surface. A vertex without a smooth neighbourhood
    /// has no tangents.
    fn limits(&self) -> Vec<Row<3>> {
        let edges = self.edges();
        let face_of = self.face_of();
        let vertex = |corner: usize| self.corners[corner][0];
        // The vertex at the first edge of a sector, and the one across its quad.
        let sector = |corner: usize| {
            let [_, next] = self.beside(&face_of, corner);
            let [_, across] = self.beside(&face_of, next);
            (vertex(next), vertex(across))
        };
        self.rings(&edges, &face_of)
            .iter()
            .enumerate()
            .map(|(own, ring)| {
                let own = own as u32;
                let mut row = Row::<3>::with_capacity(9);
                match ring {
                    Ring::Inner(fan) => {
                        let n = fan.len() as f64;
                        let part = 1.0 / (n * (n + 5.0));
                        let turn = |i: usize| (2.0 * PI * i as f64 / n).cos();
                        let reach = 1.0 + turn(1) + (PI / n).cos() * (2.0 * (9.0 + turn(1))).sqrt();
                        add(&mut row, own, [n * n * part, 0.0, 0.0]);
                        for (i, &corner) in fan.iter().enumerate() {
                            // The second tangent is the first one, a sector further.
                            let (a, b) = (turn(i), turn(i + fan.len() - 1));
                            let c = turn(i + 1);
                            let (edge, across) = sector(corner);
                            add(&mut row, edge, [4.0 * part, reach * a, reach * b]);
                            add(&mut row, across, [part, a + c, b + a]);
                        }
                    }
                    Ring::Border(fan) if fan.len() > 1 => {
                        let k = fan.len() as f64;
                        let angle = PI / k;
                        let (sin, cos) = angle.sin_cos();
                        let part = 1.0 / (k * (3.0 + cos));
                        let r = (cos + 1.0) / sin;
                        let rim = -r * (1.0 + 2.0 * cos) * part;
                        let bend = |i: usize| (angle * i as f64).sin();
                        add(
                            &mut row,
                            own,
                            [4.0 / 6.0, 0.0, 4.0 * r * (cos - 1.0) * part],
                        );
                        for (i, &corner) in fan.iter().enumerate() {
                            let (edge, across) = sector(corner);
                            let weight = if i == 0 {
                                [1.0 / 6.0, 0.5, rim]
                            } else {
                                [0.0, 0.0, 4.0 * bend(i) * part]
                            };
                            add(&mut row, edge, weight);
                            add(&mut row, across, [0.0, 0.0, (bend(i) + bend(i + 1)) * part]);
                        }
                        let last = vertex(self.beside(&face_of, fan[fan.len() - 1])[0]);
                        add(&mut row, last, [1.0 / 6.0, -0.5, rim]);
                    }
                    Ring::Border(fan) => {
                        let [before, next] = self.beside(&face_of, fan[0]).map(vertex);
                        add(&mut row, own, [1.0, -1.0, -1.0]);
                        add(&mut row, next, [0.0, 1.0, 0.0]);
                        add(&mut row, before, [0.0, 0.0, 1.0]);
                    }
                    Ring::Sharp => row.push((own, [1.0, 0.0, 0.0])),
                }
                row
            })
            .collect()
    }
}

/// The topology and the stencils of one level of a mesh.
#[derive(Clone, Debug)]
pub struct Refinement {
    /// The number of logical vertices, drawn or not.
    logical: usize,
    /// The drawn logical vertices. The first rows of each stencil belong to them.
    sources: Vec<u32>,
    /// The limit position of each drawn logical vertex.
    settle: Stencils<1>,
    /// The steps before the last one.
    steps: Vec<Stencils<1>>,
    limit: Stencils<3>,
    /// The drawn logical vertices around each row, as a point on a flat polygon has them.
    flat: Stencils<1>,
    /// The row of each render vertex.
    rows: Vec<u32>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    /// The one or two triangles of each polygon on its own corners.
    coarse: Vec<u32>,
    polygons: Vec<Face>,
}

/// The logical corners of a polygon, and the ends of its triangles in `indices` and `coarse`.
#[derive(Clone, Copy, Debug)]
struct Face {
    corners: [u32; 4],
    fine: u32,
    coarse: u32,
}

impl Refinement {
    fn new(source: &Polygons, level: u8) -> HumanResult<Self> {
        let faces = &source.faces;
        let valid = |c: &Corner| {
            (c.logical_vertex as usize) < source.logical && (c.uv as usize) < source.uvs.len()
        };
        let twice = |face: &[Corner]| {
            (1..face.len()).any(|i| {
                face[..i]
                    .iter()
                    .any(|c| c.logical_vertex == face[i].logical_vertex)
            })
        };
        if faces
            .iter()
            .any(|face| !(3..=4).contains(&face.len()) || !face.iter().all(valid) || twice(face))
        {
            return Err(error("the mesh has a polygon that cannot be refined"));
        }
        // Number only the vertices that a polygon uses.
        let mut own = vec![NONE; source.logical];
        for corner in faces.iter().flatten() {
            own[corner.logical_vertex as usize] = 0;
        }
        let sources: Vec<u32> = (0..source.logical as u32)
            .filter(|vertex| own[*vertex as usize] == 0)
            .collect();
        for (index, vertex) in sources.iter().enumerate() {
            own[*vertex as usize] = index as u32;
        }
        let mut starts = vec![0];
        let mut corners = Vec::new();
        for face in faces {
            corners.extend(face.iter().map(|c| [own[c.logical_vertex as usize], c.uv]));
            starts.push(corners.len());
        }
        let mut mesh = Mesh {
            vertices: sources.len(),
            uvs: source.uvs.clone(),
            starts,
            corners,
        };
        let mut steps = Vec::new();
        let mut flat: Vec<Row<1>> = (0..sources.len() as u32)
            .map(|vertex| vec![(vertex, [1.0])])
            .collect();
        let mut settle = Vec::new();
        for done in 0..level {
            let (finer, rows) = mesh.step();
            flat = Self::flat(&mesh, &flat);
            if done == 0 {
                settle = finer.limits()[..sources.len()]
                    .iter()
                    .map(|row| {
                        let place: Row<1> = row.iter().map(|(v, w)| (*v, [w[0]])).collect();
                        after(&place, &rows)
                    })
                    .collect();
            }
            steps.push(rows);
            mesh = finer;
        }
        let last = steps.pop().expect("a level has a step");
        let limit: Vec<_> = mesh.limits().iter().map(|row| after(row, &last)).collect();

        // One render vertex for each pair of a vertex and a texture coordinate. The logical
        // vertices come first, so the coarse triangles use the start of the buffers.
        let mut pairs = mesh.corners.clone();
        pairs.sort_unstable();
        pairs.dedup();
        let render = |corner: &[u32; 2]| pairs.binary_search(corner).expect("a pair") as u32;
        let (mut indices, mut coarse) = (Vec::new(), Vec::new());
        let mut polygons = Vec::with_capacity(faces.len());
        let mut quad = 0;
        for face in faces {
            for _ in 0..face.len() << (2 * (level - 1)) {
                let [a, b, c, d] = [0, 1, 2, 3].map(|i| render(&mesh.face(quad)[i]));
                indices.extend([a, b, c, a, c, d]);
                quad += 1;
            }
            let corner = |i: usize| render(&[own[face[i].logical_vertex as usize], face[i].uv]);
            for i in 1..face.len() - 1 {
                coarse.extend([corner(0), corner(i), corner(i + 1)]);
            }
            polygons.push(Face {
                corners: [0, 1, 2, 3].map(|i| face[i.min(face.len() - 1)].logical_vertex),
                fine: indices.len() as u32,
                coarse: coarse.len() as u32,
            });
        }
        Ok(Self {
            logical: source.logical,
            sources,
            settle: Stencils::new(&settle),
            steps: steps.iter().map(|rows| Stencils::new(rows)).collect(),
            limit: Stencils::new(&limit),
            flat: Stencils::new(&flat),
            uvs: pairs.iter().map(|[_, uv]| mesh.uvs[*uv as usize]).collect(),
            rows: pairs.iter().map(|[row, _]| *row).collect(),
            indices,
            coarse,
            polygons,
        })
    }

    /// The straight means of a step, for values that must stay exact at the logical vertices.
    fn flat(mesh: &Mesh, before: &[Row<1>]) -> Vec<Row<1>> {
        let mut rows = before.to_vec();
        for [a, b] in mesh.edges().ends {
            let row: Row<1> = vec![(a, [0.5]), (b, [0.5])];
            rows.push(after(&row, before));
        }
        for face in 0..mesh.faces() {
            let own = mesh.face(face);
            let share = [1.0 / own.len() as f64];
            let row: Row<1> = own.iter().map(|c| (c[0], share)).collect();
            rows.push(after(&row, before));
        }
        rows
    }

    fn vertices(&self) -> usize {
        self.limit.rows.len()
    }

    /// The number of vertex IDs of the finer surface: all logical vertices, drawn or not, and
    /// the vertices between them.
    pub fn logical_vertices(&self) -> usize {
        self.logical + self.vertices() - self.sources.len()
    }

    /// The vertex of each render vertex. The logical vertices keep their IDs, and the vertices
    /// between them follow after the last logical vertex.
    pub fn render_to_logical(&self) -> Vec<u32> {
        let first = self.sources.len() as u32;
        self.rows
            .iter()
            .map(|row| match self.sources.get(*row as usize) {
                Some(vertex) => *vertex,
                None => self.logical as u32 + row - first,
            })
            .collect()
    }

    fn check(&self, count: usize) -> HumanResult<()> {
        if count != self.logical {
            return Err(error("the values do not match the logical vertices"));
        }
        Ok(())
    }

    /// The smooth surface through the fitted logical vertices.
    pub fn surface(&self, positions: &[Vec3]) -> HumanResult<RenderGeometry> {
        self.check(positions.len())?;
        let own: Vec<Vec4> = self
            .sources
            .iter()
            .map(|vertex| positions[*vertex as usize].extend(0.0))
            .collect();
        let mut control = own.clone();
        for _ in 0..SETTLE {
            let reached = self.settle.points(&control);
            for ((point, wanted), reached) in control.iter_mut().zip(&own).zip(reached) {
                *point += *wanted - reached;
            }
        }
        for step in &self.steps {
            control = step.points(&control);
        }
        let mut places = Vec::with_capacity(self.vertices());
        let mut normals = Vec::with_capacity(self.vertices());
        for (vertices, weights) in self.limit.iter() {
            let origin = control[vertices[0] as usize];
            let mut sums = [Vec4::ZERO; 3];
            for (&vertex, weight) in vertices.iter().zip(weights) {
                let away = control[vertex as usize] - origin;
                for (sum, weight) in sums.iter_mut().zip(weight) {
                    *sum += away * *weight;
                }
            }
            places.push((origin + sums[0]).truncate());
            let across = sums[1].truncate().cross(sums[2].truncate());
            normals.push(across.normalize_or_zero());
        }
        let at = |values: &[Vec3]| self.rows.iter().map(|row| values[*row as usize]).collect();
        let mut geometry = RenderGeometry {
            positions: at(&places),
            normals: Vec::new(),
            uvs: self.uvs.clone(),
            indices: self.indices.clone(),
            coarse: self.coarse.clone(),
            render_to_logical: self.render_to_logical(),
        };
        if normals.contains(&Vec3::ZERO) {
            self.fill(&geometry, &mut normals);
        }
        geometry.normals = at(&normals);
        let finite = |values: &[Vec3]| values.iter().all(|v| v.is_finite());
        if !finite(&geometry.positions) || !finite(&geometry.normals) {
            return Err(error("the refined surface must be finite"));
        }
        Ok(geometry)
    }

    /// Give the vertices without tangents the mean normal of their triangles.
    fn fill(&self, geometry: &RenderGeometry, normals: &mut [Vec3]) {
        let mut sums = vec![Vec3::ZERO; normals.len()];
        for triangle in geometry.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| geometry.positions[i as usize]);
            let normal = (b - a).cross(c - a);
            for index in triangle {
                sums[self.rows[*index as usize] as usize] += normal;
            }
        }
        for (normal, sum) in normals.iter_mut().zip(sums) {
            if *normal == Vec3::ZERO {
                *normal = sum.normalize_or(Vec3::Y);
            }
        }
    }

    /// Values of the logical vertices at the render vertices, straight along each edge. A
    /// vertex without a value is left out: the second result is the share of the others.
    pub(crate) fn between(&self, values: &[Option<Vec3>]) -> Vec<(Vec3, f32)> {
        let rows: Vec<_> = self
            .flat
            .iter()
            .map(|(vertices, weights)| {
                let mut sum = (Vec3::ZERO, 0.0);
                for (vertex, [weight]) in vertices.iter().zip(weights) {
                    if let Some(value) = values[self.sources[*vertex as usize] as usize] {
                        sum = (sum.0 + value * *weight, sum.1 + weight);
                    }
                }
                sum
            })
            .collect();
        self.rows.iter().map(|row| rows[*row as usize]).collect()
    }

    /// The triangles of the whole surface. A mask takes some of them out of a drawn surface.
    pub fn triangles(&self) -> &[u32] {
        &self.indices
    }

    /// A value of each logical vertex at the render vertices, straight along each edge.
    pub fn values(&self, logical: &[f32]) -> HumanResult<Vec<f32>> {
        self.check(logical.len())?;
        let own = |vertex: u32| logical[self.sources[vertex as usize] as usize];
        let rows: Vec<f32> = self
            .flat
            .iter()
            .map(|(vertices, weights)| {
                let parts = vertices.iter().zip(weights);
                parts.map(|(vertex, [weight])| own(*vertex) * weight).sum()
            })
            .collect();
        Ok(self.rows.iter().map(|row| rows[*row as usize]).collect())
    }

    /// The bone influences of each render vertex. They are as smooth as the surface, so a bent
    /// limb shows no edges of its polygons. Around a vertex of `exact` they are straight means:
    /// the influences of the eyelids meet at the contact line, and a smooth mean would open it.
    pub fn influences(
        &self,
        logical: &[Vec<Influence>],
        exact: impl Fn(u32) -> bool,
    ) -> HumanResult<Vec<Vec<Influence>>> {
        self.check(logical.len())?;
        let source = |vertex: u32| self.sources[vertex as usize];
        let mut own: Vec<Vec<Influence>> = self
            .sources
            .iter()
            .map(|vertex| logical[*vertex as usize].clone())
            .collect();
        for step in &self.steps {
            own = step
                .iter()
                .enumerate()
                .map(|(row, (vertices, weights))| {
                    let lists = vertices.iter().zip(weights);
                    mean(row, lists.map(|(v, [w])| (own[*v as usize].as_slice(), *w)))
                })
                .collect::<HumanResult<_>>()?;
        }
        let rows = self
            .limit
            .iter()
            .zip(self.flat.iter())
            .enumerate()
            .map(|(row, ((vertices, weights), (corners, shares)))| {
                if corners.iter().any(|vertex| exact(source(*vertex))) {
                    let lists = corners.iter().zip(shares);
                    let list = |v: u32| logical[source(v) as usize].as_slice();
                    return mean(row, lists.map(|(v, [w])| (list(*v), *w)));
                }
                let lists = vertices.iter().zip(weights);
                mean(row, lists.map(|(v, w)| (own[*v as usize].as_slice(), w[0])))
            })
            .collect::<HumanResult<Vec<_>>>()?;
        Ok(self
            .rows
            .iter()
            .map(|row| rows[*row as usize].clone())
            .collect())
    }

    /// Hide each polygon whose logical corners are all masked. The result has the hidden fine
    /// triangles. The surface must still have all of its triangles.
    pub fn mask(&self, geometry: &mut RenderGeometry, masked: &[bool]) -> HumanResult<Vec<u32>> {
        self.check(masked.len())?;
        let whole = (self.indices.len(), self.coarse.len());
        if (geometry.indices.len(), geometry.coarse.len()) != whole {
            return Err(error("a mask needs the whole surface"));
        }
        let (mut hidden, mut fine, mut coarse) = (Vec::new(), Vec::new(), Vec::new());
        let mut from = (0, 0);
        for face in &self.polygons {
            let to = (face.fine as usize, face.coarse as usize);
            let triangles = &geometry.indices[from.0..to.0];
            if face.corners.iter().all(|vertex| masked[*vertex as usize]) {
                hidden.extend(triangles);
            } else {
                fine.extend(triangles);
                coarse.extend(&geometry.coarse[from.1..to.1]);
            }
            from = to;
        }
        geometry.indices = fine;
        geometry.coarse = coarse;
        Ok(hidden)
    }
}

/// The point of the smooth surface over a point of a flat triangle. The surface has the given
/// normals at the vertices and rises between them: half of the mean distance to the tangent
/// planes, which is exact for a surface of constant curvature.
pub fn between(
    vertices: [usize; 3],
    shares: [f32; 3],
    positions: &[Vec3],
    normals: &[Vec3],
) -> Vec3 {
    let corners = vertices.into_iter().zip(shares);
    let flat: Vec3 = corners.clone().map(|(i, share)| positions[i] * share).sum();
    let rise: Vec3 = corners
        .map(|(i, share)| normals[i] * ((positions[i] - flat).dot(normals[i]) * share))
        .sum();
    flat + rise * 0.5
}

/// A weighted mean of influence lists, without shares that nobody sees.
fn mean<'a>(
    row: usize,
    lists: impl Iterator<Item = (&'a [Influence], f32)>,
) -> HumanResult<Vec<Influence>> {
    let mut sum: Vec<Influence> = Vec::with_capacity(8);
    for (list, share) in lists {
        for influence in list {
            let weight = influence.weight * share;
            match sum.iter_mut().find(|known| known.bone == influence.bone) {
                Some(known) => known.weight += weight,
                None => sum.push(Influence {
                    bone: influence.bone,
                    weight,
                }),
            }
        }
    }
    sum.retain(|influence| influence.weight >= LEAST_INFLUENCE);
    merge_weights(sum, row)
}

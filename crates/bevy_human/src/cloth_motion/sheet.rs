//! The coarse sheet of a garment: particles spread evenly over the cloth, and links between
//! neighbors.
//!
//! The particles are vertices of the garment. They stand a few centimeters apart, measured
//! along the cloth, so the two sides of a slit stay apart. Each vertex belongs to its nearest
//! particle, and two particles are neighbors where their vertices meet. A strap or a rope
//! becomes a chain.
//!
//! Only one side of thick cloth gets particles. The lining, and small parts that lie on the
//! cloth, ride on the vertices next to them.
use human_core::{Vec3, geometry::RenderGeometry};
use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BinaryHeap, HashMap, VecDeque},
};

/// No particle, or no vertex.
pub(super) const NONE: u32 = u32::MAX;
/// The most neighbors of a particle. The shader has the same number.
pub(super) const LINKS: usize = 8;
/// A vertex with a smaller weight stays on the skin.
pub(super) const PINNED: f32 = 0.01;
/// The greatest distance between the two sides of thick cloth, in meters.
const THICK: f32 = 0.014;
/// How far a small part lies above the cloth that carries it, in meters.
const RIDES: f32 = 0.012;

/// The surface of a garment without its masks, with one vertex for each place.
pub(super) struct Surface {
    pub places: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    pub free: Vec<f32>,
    /// A render vertex of each vertex, for its skin weights.
    pub render: Vec<u32>,
    /// The vertex of each render vertex.
    pub of_render: Vec<u32>,
}

impl Surface {
    /// `indices` are the triangles of the whole garment: a mask of another garment must not cut
    /// the cloth from the band that holds it. `free` has a value for each render vertex.
    pub fn new(geometry: &RenderGeometry, indices: &[u32], free: &[f32]) -> Self {
        // Vertices at one place are one vertex, also where the garment has a seam.
        let mut known = HashMap::<[i32; 3], u32>::with_capacity(geometry.positions.len());
        let mut surface = Self {
            places: Vec::new(),
            normals: Vec::new(),
            triangles: Vec::with_capacity(indices.len() / 3),
            free: Vec::new(),
            render: Vec::new(),
            of_render: Vec::with_capacity(geometry.positions.len()),
        };
        for (i, &place) in geometry.positions.iter().enumerate() {
            let key = (place * 20_000.0).round().to_array().map(|v| v as i32);
            let vertex = *known.entry(key).or_insert_with(|| {
                surface.places.push(place);
                surface.free.push(free[i]);
                surface.render.push(i as u32);
                surface.places.len() as u32 - 1
            });
            surface.of_render.push(vertex);
        }
        surface.normals = vec![Vec3::ZERO; surface.places.len()];
        for triangle in indices.as_chunks::<3>().0 {
            let ids = triangle.map(|i| surface.of_render[i as usize]);
            let [a, b, c] = ids;
            if a == b || b == c || c == a {
                continue;
            }
            let normal = surface.area(ids);
            for i in ids {
                surface.normals[i as usize] += normal;
            }
            surface.triangles.push(ids);
        }
        for normal in &mut surface.normals {
            *normal = normal.normalize_or_zero();
        }
        surface
    }

    /// The normal of a triangle with the length of its area.
    fn area(&self, triangle: [u32; 3]) -> Vec3 {
        let [a, b, c] = triangle.map(|i| self.places[i as usize]);
        (b - a).cross(c - a) * 0.5
    }

    /// The neighbors of each vertex.
    pub fn neighbors(&self) -> Vec<Vec<u32>> {
        let mut neighbors = vec![Vec::new(); self.places.len()];
        for t in &self.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                neighbors[a as usize].push(b);
                neighbors[b as usize].push(a);
            }
        }
        for list in &mut neighbors {
            list.sort_unstable();
            list.dedup();
        }
        neighbors
    }

    /// The area of the cloth that moves, in square meters.
    pub fn moving_area(&self) -> f32 {
        let moves = |t: &&[u32; 3]| t.iter().any(|i| self.free[*i as usize] > PINNED);
        let moving = self.triangles.iter().filter(moves);
        moving.map(|t| self.area(*t).length()).sum()
    }
}

/// Points in cells of one size, to find the ones near a place.
pub(super) struct Cells {
    size: f32,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Cells {
    pub fn new(size: f32, points: impl Iterator<Item = (u32, Vec3)>) -> Self {
        let mut cells = HashMap::<_, Vec<u32>>::new();
        for (i, place) in points {
            cells.entry(Self::key(size, place)).or_default().push(i);
        }
        Self { size, cells }
    }

    fn key(size: f32, place: Vec3) -> [i32; 3] {
        (place / size).floor().to_array().map(|v| v as i32)
    }

    /// The points of the cell of a place and of the cells around it.
    pub fn near(&self, place: Vec3) -> impl Iterator<Item = u32> + '_ {
        let [x, y, z] = Self::key(self.size, place);
        (0..27)
            .map(move |k| [x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1])
            .filter_map(|key| self.cells.get(&key))
            .flatten()
            .copied()
    }
}

/// A distance in a heap, the smallest first when it is reversed.
#[derive(Clone, Copy, PartialEq)]
struct Far(f32);

impl Eq for Far {}
impl PartialOrd for Far {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Far {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// The particles of a garment and what belongs to them.
pub(super) struct Sheet {
    /// The vertex of the surface at each particle.
    pub vertices: Vec<u32>,
    /// The nearest particle of each vertex of the surface, or [`NONE`] where the garment
    /// follows the skin.
    pub owner: Vec<u32>,
    /// The vertex on the sheet that each vertex rides on: itself for the sheet.
    pub on: Vec<u32>,
    /// The neighbors of each particle.
    pub links: Vec<Vec<u32>>,
    /// The area and the mean normal of the cloth around each particle.
    pub areas: Vec<f32>,
    pub normals: Vec<Vec3>,
}

impl Sheet {
    /// `outward` gives the way out of the body at a place.
    ///
    /// A piece that nothing holds rides on the cloth beside it when it is small, as a loop does on
    /// a strap. Others hang from their highest points.
    pub fn new(surface: &mut Surface, spacing: f32, outward: impl Fn(Vec3) -> Vec3) -> Self {
        let count = surface.places.len();
        let neighbors = surface.neighbors();
        let (mut on, sure) = carriers(surface, &neighbors, outward);
        hold_loose(surface, &neighbors, &mut on);
        follow(surface, &neighbors, &mut on, &sure);
        let surface = &*surface;
        let sheet = |v: u32| on[v as usize] == v;
        // The moving cloth, and a band of the cloth that holds it.
        let mut region = vec![false; count];
        let moving = (0..count as u32).filter(|&v| sheet(v) && surface.free[v as usize] > PINNED);
        let moving = moving.collect::<Vec<_>>();
        let mut band = vec![f32::INFINITY; count];
        spread(
            surface,
            &neighbors,
            &moving,
            1.6 * spacing,
            &mut band,
            sheet,
        );
        for v in 0..count {
            region[v] = band[v] < f32::INFINITY;
        }
        let (vertices, owner) = sample(surface, &neighbors, &region, spacing);
        let mut sheet = Self {
            links: vec![Vec::new(); vertices.len()],
            areas: vec![0.0; vertices.len()],
            normals: vec![Vec3::ZERO; vertices.len()],
            vertices,
            owner,
            on,
        };
        sheet.connect(surface, &neighbors);
        for t in &surface.triangles {
            let area = surface.area(*t);
            for &v in t {
                let particle = sheet.owner[v as usize];
                if particle != NONE {
                    sheet.areas[particle as usize] += area.length() / 3.0;
                    sheet.normals[particle as usize] += area;
                }
            }
        }
        for (normal, &v) in sheet.normals.iter_mut().zip(&sheet.vertices) {
            *normal = normal.normalize_or(surface.normals[v as usize]);
        }
        sheet
    }

    /// Two particles are neighbors where an edge goes from the cloth of one to that of the
    /// other.
    fn connect(&mut self, surface: &Surface, neighbors: &[Vec<u32>]) {
        let mut pairs = BTreeMap::<(u32, u32), f32>::new();
        for (v, list) in neighbors.iter().enumerate() {
            for &w in list {
                let (a, b) = (self.owner[v], self.owner[w as usize]);
                if a != NONE && b != NONE && a < b {
                    let [p, q] = [a, b].map(|i| surface.places[self.vertices[i as usize] as usize]);
                    pairs.insert((a, b), p.distance(q));
                }
            }
        }
        // The shortest links first: a particle with too many neighbors loses the farthest.
        let mut pairs = pairs.into_iter().collect::<Vec<_>>();
        pairs.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        for ((a, b), _) in pairs {
            let full = |i: u32| self.links[i as usize].len() == LINKS;
            if !full(a) && !full(b) {
                self.links[a as usize].push(b);
                self.links[b as usize].push(a);
            }
        }
    }
}

/// Take the shortest ways along the cloth from some vertices to all others within a limit.
fn spread(
    surface: &Surface,
    neighbors: &[Vec<u32>],
    from: &[u32],
    limit: f32,
    far: &mut [f32],
    inside: impl Fn(u32) -> bool,
) {
    let mut heap = BinaryHeap::new();
    for &v in from {
        far[v as usize] = 0.0;
        heap.push(Reverse((Far(0.0), v)));
    }
    while let Some(Reverse((Far(way), v))) = heap.pop() {
        if way > far[v as usize] {
            continue;
        }
        for &w in neighbors[v as usize].iter().filter(|w| inside(**w)) {
            let step = surface.places[v as usize].distance(surface.places[w as usize]);
            let next = way + step;
            if next < far[w as usize] && next <= limit {
                far[w as usize] = next;
                heap.push(Reverse((Far(next), w)));
            }
        }
    }
}

/// The greatest size of a loose piece that rides on the cloth beside it, how far away this cloth
/// is at most, and how much of the top holds another loose piece, in meters.
const SMALL: f32 = 0.12;
const BESIDE: f32 = 0.04;
const TOP: f32 = 0.008;

/// Hold each piece that moves and that no vertex holds.
fn hold_loose(surface: &mut Surface, neighbors: &[Vec<u32>], on: &mut [u32]) {
    let mut seen = vec![false; on.len()];
    let mut loose = Vec::new();
    let mut held = Vec::new();
    for first in 0..on.len() {
        if seen[first] || neighbors[first].is_empty() {
            continue;
        }
        let mut piece = vec![first as u32];
        seen[first] = true;
        let mut next = 0;
        while next < piece.len() {
            for &w in &neighbors[piece[next] as usize] {
                if !seen[w as usize] {
                    seen[w as usize] = true;
                    piece.push(w);
                }
            }
            next += 1;
        }
        if piece.iter().any(|v| surface.free[*v as usize] <= PINNED) {
            held.extend(piece.into_iter().filter(|v| on[*v as usize] == *v));
        } else if piece.iter().any(|v| on[*v as usize] == *v) {
            loose.push(piece);
        }
    }
    let held = held.into_iter().map(|v| (v, surface.places[v as usize]));
    let held = Cells::new(BESIDE, held);
    for piece in loose {
        let place = |v: &u32| surface.places[*v as usize];
        let low = piece.iter().map(place).fold(Vec3::INFINITY, Vec3::min);
        let high = piece.iter().map(place).fold(Vec3::NEG_INFINITY, Vec3::max);
        let small = low.distance(high) < SMALL;
        let beside = piece.iter().filter(|_| small).flat_map(|v| {
            let near = held.near(place(v));
            near.map(|w| (place(&w).distance_squared(place(v)), w))
        });
        let order = |a: &(f32, u32), b: &(f32, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let nearest = beside.min_by(order);
        if let Some((_, w)) = nearest.filter(|(far, _)| *far < BESIDE * BESIDE) {
            // Each vertex rides on the place next to it, so that the piece bends with the cloth.
            for v in piece {
                let near = held.near(place(&v));
                let near = near.map(|w| (place(&w).distance_squared(place(&v)), w));
                let w = near.min_by(order).map_or(w, |(_, w)| w);
                on[v as usize] = w;
                surface.free[v as usize] = surface.free[w as usize];
            }
            continue;
        }
        for v in piece {
            if surface.places[v as usize].y > high.y - TOP {
                surface.free[v as usize] = 0.0;
            }
        }
    }
}

/// Let neighbors ride on neighboring places. In a fold several layers of the cloth lie closer
/// together than the two sides of one, so the nearest place alone can be on another layer, and the
/// parts tear when the fold opens. From the rim, where riding vertices meet the sheet, each one
/// walks along the cloth to its nearest place, and begins at the place of its neighbor.
fn follow(surface: &Surface, neighbors: &[Vec<u32>], on: &mut [u32], sure: &[bool]) {
    let count = on.len() as u32;
    let rides = (0..on.len()).map(|v| on[v] as usize != v && !neighbors[v].is_empty());
    let rides = rides.collect::<Vec<_>>();
    let far = |v: u32, w: u32| {
        let [v, w] = [v, w].map(|i| surface.places[i as usize]);
        v.distance_squared(w)
    };
    let walk = |v: u32, mut place: u32| {
        loop {
            // Two rings, so that a wrinkle does not stop the walk.
            let ring = |w: u32| std::iter::once(w).chain(neighbors[w as usize].iter().copied());
            let around = ring(place).flat_map(ring).filter(|w| !rides[*w as usize]);
            let next = around.min_by(|a, b| far(v, *a).total_cmp(&far(v, *b)).then(a.cmp(b)));
            match next {
                Some(next) if far(v, next) < far(v, place) => place = next,
                _ => return place,
            }
        }
    };
    // A part without a rim begins where it lies closest to cloth that is surely its own.
    let starts = (0..count).filter(|v| rides[*v as usize]).map(|v| {
        let near = Far(far(v, on[v as usize]));
        (!sure[v as usize], near, v)
    });
    let mut starts = starts.collect::<Vec<_>>();
    starts.sort_unstable();
    let rim = |v: &u32| {
        let list = &neighbors[*v as usize];
        !rides[*v as usize] && list.iter().any(|w| rides[*w as usize])
    };
    let rim = (0..count).filter(rim).collect::<VecDeque<_>>();
    let mut known = rides.iter().map(|rides| !rides).collect::<Vec<_>>();
    let mut fill = |mut open: VecDeque<u32>| {
        while let Some(u) = open.pop_front() {
            known[u as usize] = true;
            for &v in &neighbors[u as usize] {
                if !known[v as usize] {
                    known[v as usize] = true;
                    on[v as usize] = walk(v, on[u as usize]);
                    open.push_back(v);
                }
            }
        }
    };
    fill(rim);
    for (_, _, v) in starts {
        fill([v].into());
    }
}

/// Choose particles in a region: always the vertex that is farthest from all particles so far,
/// until no vertex is farther than the spacing. Also gives the nearest particle of each vertex.
fn sample(
    surface: &Surface,
    neighbors: &[Vec<u32>],
    region: &[bool],
    spacing: f32,
) -> (Vec<u32>, Vec<u32>) {
    let count = region.len();
    let mut far = vec![f32::INFINITY; count];
    let mut owner = vec![NONE; count];
    let mut chosen = Vec::new();
    // An entry is old when a nearer particle came after it.
    let mut heap = (0..count)
        .filter(|&v| region[v])
        .map(|v| (Far(f32::INFINITY), Reverse(v as u32)))
        .collect::<BinaryHeap<_>>();
    let mut open = BinaryHeap::new();
    while let Some((Far(way), Reverse(first))) = heap.pop() {
        if way < spacing {
            break;
        }
        if way > far[first as usize] {
            continue;
        }
        let particle = chosen.len() as u32;
        chosen.push(first);
        far[first as usize] = 0.0;
        owner[first as usize] = particle;
        open.push(Reverse((Far(0.0), first)));
        while let Some(Reverse((Far(way), v))) = open.pop() {
            if way > far[v as usize] {
                continue;
            }
            for &w in neighbors[v as usize]
                .iter()
                .filter(|w| region[**w as usize])
            {
                let step = surface.places[v as usize].distance(surface.places[w as usize]);
                let next = way + step;
                if next < far[w as usize] {
                    far[w as usize] = next;
                    owner[w as usize] = particle;
                    open.push(Reverse((Far(next), w)));
                    heap.push((Far(next), Reverse(w)));
                }
            }
        }
    }
    (chosen, owner)
}

/// Which vertices are the lining: the inner side of thick cloth. A side is all vertices that hang
/// together and face the same way, and it is the lining as a whole. The way out of the body is
/// clear for most of it, but not where a cloak hangs between an arm and the back.
fn linings(surface: &Surface, neighbors: &[Vec<u32>], outward: impl Fn(Vec3) -> Vec3) -> Vec<bool> {
    let count = surface.places.len();
    let all = Cells::new(THICK, (0u32..).zip(surface.places.iter().copied()));
    // The vertex on the other side of the cloth.
    let across = (0..count).map(|v| {
        let (place, normal) = (surface.places[v], surface.normals[v]);
        let beside = |w: u32| {
            let way = surface.places[w as usize] - place;
            let behind = -way.dot(normal);
            let beside = (way + normal * behind).length();
            let faces = surface.normals[w as usize].dot(normal) < -0.5;
            (faces && (0.0004..THICK).contains(&behind) && beside < THICK).then_some((beside, w))
        };
        let nearest = all.near(place).filter_map(beside);
        nearest
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map_or(NONE, |(_, w)| w)
    });
    let across = across.collect::<Vec<_>>();
    let mut side = vec![NONE; count];
    let mut sides = Vec::<Vec<u32>>::new();
    for first in 0..count {
        if side[first] != NONE || across[first] == NONE {
            continue;
        }
        let name = sides.len() as u32;
        let mut list = vec![first as u32];
        side[first] = name;
        let mut next = 0;
        while next < list.len() {
            let v = list[next] as usize;
            for &w in &neighbors[v] {
                let same = surface.normals[v].dot(surface.normals[w as usize]) > 0.3;
                if same && side[w as usize] == NONE && across[w as usize] != NONE {
                    side[w as usize] = name;
                    list.push(w);
                }
            }
            next += 1;
        }
        sides.push(list);
    }
    // How far each side faces out of the body, from -1 to 1.
    let faces = |list: &Vec<u32>| {
        let out = list.iter().map(|v| {
            let v = *v as usize;
            let out = outward(surface.places[v]).normalize_or_zero();
            surface.normals[v].dot(out)
        });
        out.sum::<f32>() / list.len() as f32
    };
    let out = sides.iter().map(faces).collect::<Vec<_>>();
    let inner = sides.iter().enumerate().map(|(name, list)| {
        // The side behind most of this one.
        let mut behind = BTreeMap::<u32, usize>::new();
        for v in list {
            // The vertex behind can have none behind itself, as at an edge.
            let other = side[across[*v as usize] as usize];
            if other != NONE {
                *behind.entry(other).or_default() += 1;
            }
        }
        let other = behind
            .into_iter()
            .max_by_key(|(name, count)| (*count, Reverse(*name)));
        other.is_some_and(|(other, _)| {
            let other = other as usize;
            other != name && (out[name], other) < (out[other], name)
        })
    });
    let inner = inner.collect::<Vec<_>>();
    side.iter()
        .map(|side| *side != NONE && inner[*side as usize])
        .collect()
}

/// The vertex that carries each vertex: itself on the sheet, a vertex of the outer side for the
/// lining of thick cloth, and a vertex of the cloth under a small part. Also whether this is
/// surely its own cloth, and not a layer of a fold that lies near.
fn carriers(
    surface: &Surface,
    neighbors: &[Vec<u32>],
    outward: impl Fn(Vec3) -> Vec3,
) -> (Vec<u32>, Vec<bool>) {
    let count = surface.places.len();
    let mut on = (0..count as u32).collect::<Vec<_>>();
    let lining = linings(surface, neighbors, outward);
    // The connected pieces, without the lining, from the largest to the smallest.
    let mut piece = vec![NONE; count];
    let mut pieces = Vec::<Vec<u32>>::new();
    for first in 0..count {
        if piece[first] != NONE || lining[first] || neighbors[first].is_empty() {
            continue;
        }
        let name = pieces.len() as u32;
        let mut list = vec![first as u32];
        piece[first] = name;
        let mut next = 0;
        while next < list.len() {
            for &w in &neighbors[list[next] as usize] {
                if piece[w as usize] == NONE && !lining[w as usize] {
                    piece[w as usize] = name;
                    list.push(w);
                }
            }
            next += 1;
        }
        pieces.push(list);
    }
    let mut areas = vec![0.0f32; pieces.len()];
    for t in &surface.triangles {
        let name = piece[t[0] as usize];
        if name != NONE {
            areas[name as usize] += surface.area(*t).length();
        }
    }
    let mut order = (0..pieces.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]).then(a.cmp(&b)));
    // The triangles of the sheets so far, in cells: a coarse mesh has few vertices.
    let mut sheets = Triangles::default();
    let mut of_piece = vec![Vec::new(); pieces.len()];
    for t in &surface.triangles {
        let name = piece[t[0] as usize];
        if name != NONE && t.iter().all(|v| piece[*v as usize] == name) {
            of_piece[name as usize].push(*t);
        }
    }
    for name in order {
        let list = &pieces[name];
        let found = list
            .iter()
            .map(|&v| sheets.nearest(surface, surface.places[v as usize], RIDES, |_, _| true))
            .collect::<Vec<_>>();
        let lies = found.iter().filter(|v| **v != NONE).count();
        if 10 * lies >= 6 * list.len() {
            // All of the part rides on one place of the cloth where it reaches past it.
            let some = found.iter().copied().find(|v| *v != NONE).unwrap_or(NONE);
            for (&v, &carrier) in list.iter().zip(&found) {
                on[v as usize] = if carrier == NONE { some } else { carrier };
            }
        } else {
            for t in &of_piece[name] {
                sheets.add(surface, *t);
            }
        }
    }
    let mut sure = vec![true; count];
    // Then the lining, on the cloth right behind it, which faces the other way. In a fold another
    // layer can be nearer to a vertex than its own other side. Very thick cloth has only the
    // nearest vertex.
    let sides = Cells::new(
        2.0 * THICK,
        (0u32..)
            .zip(surface.places.iter().copied())
            .filter(|(v, _)| !lining[*v as usize]),
    );
    for v in (0..count).filter(|&v| lining[v]) {
        let (place, normal) = (surface.places[v], surface.normals[v]);
        let behind = sheets.nearest(surface, place, RIDES, |triangle, way| {
            way.dot(normal) < 0.0 && surface.area(triangle).dot(normal) < 0.0
        });
        let far = |w: &u32| surface.places[*w as usize].distance_squared(place);
        let nearest = || {
            sides.near(place).min_by(|a, b| {
                let order = far(a).total_cmp(&far(b));
                order.then(a.cmp(b))
            })
        };
        if let Some(w) = (behind != NONE).then_some(behind).or_else(nearest) {
            on[v] = on[w as usize];
        }
        sure[v] = behind != NONE;
    }
    (on, sure)
}

/// Triangles in cells, to find the cloth under a point.
#[derive(Default)]
struct Triangles {
    list: Vec<[u32; 3]>,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Triangles {
    const SIZE: f32 = 0.03;

    fn add(&mut self, surface: &Surface, triangle: [u32; 3]) {
        let places = triangle.map(|v| surface.places[v as usize]);
        let low = places[0].min(places[1]).min(places[2]) - RIDES;
        let high = places[0].max(places[1]).max(places[2]) + RIDES;
        let [low, high] = [low, high].map(|p| Cells::key(Self::SIZE, p));
        let name = self.list.len() as u32;
        self.list.push(triangle);
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    self.cells.entry([x, y, z]).or_default().push(name);
                }
            }
        }
    }

    /// The nearest corner of the nearest triangle that fits, or [`NONE`] when none is within the
    /// limit. A triangle comes with the way to it.
    fn nearest(
        &self,
        surface: &Surface,
        place: Vec3,
        limit: f32,
        fits: impl Fn([u32; 3], Vec3) -> bool,
    ) -> u32 {
        let mut best = (limit * limit, NONE);
        let list = self.cells.get(&Cells::key(Self::SIZE, place));
        for &name in list.into_iter().flatten() {
            let triangle = self.list[name as usize];
            let corners = triangle.map(|v| surface.places[v as usize]);
            let way = closest(place, corners) - place;
            let far = way.length_squared();
            if far < best.0 && fits(triangle, way) {
                let corner = (0..3).min_by(|&a, &b| {
                    let [a, b] = [a, b].map(|k: usize| corners[k].distance_squared(place));
                    a.total_cmp(&b)
                });
                best = (far, triangle[corner.unwrap_or(0)]);
            }
        }
        best.1
    }
}

/// The point of a triangle that is nearest to a place.
fn closest(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return b + (c - b) * ((d4 - d3) / (d4 - d3 + d5 - d6));
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-20 {
        return a;
    }
    a + ab * (vb / sum) + ac * (vc / sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::Vec2;

    /// A flat sheet of `wide` by `high` squares of one centimeter that hangs from its upper edge.
    pub(crate) fn panel(wide: u32, high: u32, at: Vec3, geometry: &mut RenderGeometry) {
        let first = geometry.positions.len() as u32;
        for y in 0..=high {
            for x in 0..=wide {
                geometry
                    .positions
                    .push(at + Vec3::new(x as f32, -(y as f32), 0.0) * 0.01);
                geometry.normals.push(Vec3::Z);
                geometry.uvs.push(Vec2::ZERO);
                geometry.render_to_logical.push(first + y * (wide + 1) + x);
            }
        }
        for y in 0..high {
            for x in 0..wide {
                let a = first + y * (wide + 1) + x;
                let (b, c, d) = (a + 1, a + wide + 2, a + wide + 1);
                geometry.indices.extend([a, d, c, a, c, b]);
            }
        }
    }

    /// The other side of a panel: its triangles from this index on face backward.
    fn turn(geometry: &mut RenderGeometry, from: usize) {
        for t in geometry.indices[from..].as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
    }

    fn free_below(geometry: &RenderGeometry, y: f32) -> Vec<f32> {
        let places = geometry.positions.iter();
        places.map(|p| if p.y < y { 1.0 } else { 0.0 }).collect()
    }

    fn sheet(geometry: &RenderGeometry, free: &[f32], spacing: f32) -> (Surface, Sheet) {
        let mut surface = Surface::new(geometry, &geometry.indices, free);
        let sheet = Sheet::new(&mut surface, spacing, |p| Vec3::new(0.0, 0.0, p.z + 1.0));
        (surface, sheet)
    }

    #[test]
    fn particles_stand_evenly_and_know_their_neighbors() {
        let mut geometry = RenderGeometry::default();
        panel(40, 60, Vec3::ZERO, &mut geometry);
        let free = free_below(&geometry, -0.045);
        let (surface, sheet) = sheet(&geometry, &free, 0.04);
        let place = |i: usize| surface.places[sheet.vertices[i] as usize];
        let count = sheet.vertices.len();
        // Particles 4 cm apart on 0.24 square meters, and a band that holds them.
        assert!((120..260).contains(&count), "{count}");
        for a in 0..count {
            for b in 0..a {
                assert!(place(a).distance(place(b)) > 0.027, "{a} {b}");
            }
            let links = sheet.links[a].len();
            assert!((2..=LINKS).contains(&links), "{links}");
            for &b in &sheet.links[a] {
                assert!(sheet.links[b as usize].contains(&(a as u32)));
                assert!(place(a).distance(place(b as usize)) < 0.1);
            }
        }
        let area = sheet.areas.iter().sum::<f32>();
        assert!((0.22..0.245).contains(&area), "{area}");
        let pinned = sheet
            .vertices
            .iter()
            .filter(|v| surface.free[**v as usize] == 0.0);
        assert!(pinned.count() > 4);
    }

    #[test]
    fn the_sides_of_a_slit_stay_apart() {
        // Two panels of one garment hang side by side, with a slit of one millimeter.
        let mut geometry = RenderGeometry::default();
        panel(10, 30, Vec3::ZERO, &mut geometry);
        panel(10, 30, Vec3::new(0.101, 0.0, 0.0), &mut geometry);
        let free = free_below(&geometry, -0.005);
        let (surface, sheet) = sheet(&geometry, &free, 0.03);
        for (a, links) in sheet.links.iter().enumerate() {
            let left = |i: usize| surface.places[sheet.vertices[i] as usize].x < 0.1005;
            assert!(links.iter().all(|b| left(a) == left(*b as usize)));
        }
    }

    #[test]
    fn lining_and_trims_ride_on_the_cloth_and_a_strap_moves_on_its_own() {
        let mut geometry = RenderGeometry::default();
        panel(20, 40, Vec3::ZERO, &mut geometry);
        let cloth = geometry.positions.len();
        // The lining, 5 mm behind, faces the body.
        panel(20, 40, Vec3::new(0.0, 0.0, -0.005), &mut geometry);
        let lined = geometry.positions.len();
        let start = geometry.indices.len() / 2;
        turn(&mut geometry, start);
        // A trim on the cloth, and a strap beside it.
        panel(3, 40, Vec3::new(0.05, 0.0, 0.003), &mut geometry);
        let trimmed = geometry.positions.len();
        panel(2, 40, Vec3::new(0.4, 0.0, 0.0), &mut geometry);
        let free = free_below(&geometry, -0.025);
        let (surface, sheet) = sheet(&geometry, &free, 0.04);
        assert_eq!(surface.places.len(), geometry.positions.len());
        for v in cloth..trimmed {
            assert!((sheet.on[v] as usize) < cloth, "{v}: {}", sheet.on[v]);
            let far = surface.places[v].distance(surface.places[sheet.on[v] as usize]);
            assert!(far < 0.012, "{far}");
        }
        assert!(lined < trimmed);
        let strap = |i: &u32| *i as usize >= trimmed;
        assert!(
            !sheet
                .vertices
                .iter()
                .any(|v| (cloth..trimmed).contains(&(*v as usize)))
        );
        // The strap is a chain.
        let chain = (0..sheet.vertices.len()).filter(|&i| strap(&sheet.vertices[i]));
        let chain = chain.collect::<Vec<_>>();
        assert!(chain.len() > 8, "{}", chain.len());
        assert!(chain.iter().all(|&i| sheet.links[i].len() <= 3));
    }

    #[test]
    fn the_lining_is_one_whole_side() {
        let mut geometry = RenderGeometry::default();
        panel(40, 40, Vec3::ZERO, &mut geometry);
        let cloth = geometry.positions.len();
        panel(40, 40, Vec3::new(0.0, 0.0, -0.005), &mut geometry);
        let start = geometry.indices.len() / 2;
        turn(&mut geometry, start);
        // The lining ends before the cloth does.
        for place in &mut geometry.positions[cloth..] {
            place.y = place.y.max(-0.37);
        }
        let free = free_below(&geometry, -0.025);
        let mut surface = Surface::new(&geometry, &geometry.indices, &free);
        // Beside an arm the nearest limb is on the wrong side of the cloth.
        let outward = |p: Vec3| if p.x < 0.12 { -Vec3::Z } else { Vec3::Z };
        let sheet = Sheet::new(&mut surface, 0.04, outward);
        assert!(sheet.vertices.iter().all(|v| (*v as usize) < cloth));
        // All of it hangs together.
        let mut seen = vec![0];
        let mut next = 0;
        while next < seen.len() {
            for &b in &sheet.links[seen[next]] {
                if !seen.contains(&(b as usize)) {
                    seen.push(b as usize);
                }
            }
            next += 1;
        }
        assert_eq!(seen.len(), sheet.vertices.len());
    }

    #[test]
    fn the_lining_of_a_fold_rides_on_its_own_cloth() {
        // Two layers of lined cloth, 9 mm apart: the lining of the first is nearer to the second.
        let mut geometry = RenderGeometry::default();
        for z in [0.0, 0.009] {
            let cloth = geometry.indices.len();
            panel(20, 20, Vec3::new(0.0, 0.0, z), &mut geometry);
            let half = geometry.indices.len();
            // The vertices of the lining lie between those of the cloth.
            panel(20, 20, Vec3::new(0.005, 0.005, z - 0.005), &mut geometry);
            turn(&mut geometry, half);
            assert!(cloth < half);
        }
        // One garment: a strip joins the layers at the top.
        let count = geometry.positions.len() as u32 / 4;
        geometry
            .indices
            .extend([0, 1, 2 * count, 1, 2 * count + 1, 2 * count]);
        let free = free_below(&geometry, -0.025);
        let mut surface = Surface::new(&geometry, &geometry.indices, &free);
        let sheet = Sheet::new(&mut surface, 0.04, |_| Vec3::Z);
        // The strip has both layers in reach of its ends.
        let layer = |v: usize| v / (2 * count as usize);
        for v in (0..surface.places.len()).filter(|v| surface.places[*v].y < -0.01) {
            let on = sheet.on[v] as usize;
            assert_eq!(layer(on), layer(v), "{v} rides on {on}");
        }
    }

    #[test]
    fn neighbors_ride_on_neighbors_where_a_fold_lies_on_the_cloth() {
        // Cloth with a rim and a lining that joins it at the lower edge. A second garment part lies
        // 1 mm behind the lining, nearer than the cloth itself, which is 6 mm in front of it.
        let mut geometry = RenderGeometry::default();
        panel(20, 30, Vec3::ZERO, &mut geometry);
        let cloth = geometry.positions.len() as u32;
        let half = geometry.indices.len();
        panel(20, 30, Vec3::new(0.003, 0.003, -0.006), &mut geometry);
        turn(&mut geometry, half);
        for x in 0..20 {
            let (a, b) = (30 * 21 + x, cloth + 30 * 21 + x);
            geometry.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
        let lined = geometry.positions.len();
        panel(20, 30, Vec3::new(0.0, 0.0, -0.007), &mut geometry);
        let free = free_below(&geometry, -0.025);
        let (_, sheet) = sheet(&geometry, &free, 0.04);
        let lining = &sheet.on[cloth as usize..lined];
        assert_eq!(lining.iter().filter(|on| **on >= cloth).count(), 0);
    }

    #[test]
    fn a_loose_piece_hangs_from_its_top() {
        let mut geometry = RenderGeometry::default();
        panel(10, 10, Vec3::ZERO, &mut geometry);
        panel(10, 10, Vec3::new(0.5, 0.0, 0.0), &mut geometry);
        let mut free = free_below(&geometry, -0.005);
        // Nothing holds the second piece.
        let second = geometry.positions.len() / 2;
        free[second..].fill(0.9);
        let (surface, sheet) = sheet(&geometry, &free, 0.03);
        let place = |v: &u32| surface.places[*v as usize];
        let loose = sheet.vertices.iter().filter(|v| place(v).x > 0.4);
        let loose = loose.collect::<Vec<_>>();
        assert!(loose.len() > 8, "{}", loose.len());
        let held = |v: &&&u32| surface.free[***v as usize] == 0.0;
        assert!(loose.iter().filter(held).count() > 1);
        assert!(loose.iter().filter(held).all(|v| place(v).y > -0.008));
        assert!(sheet.owner[second..].iter().all(|owner| *owner != NONE));
    }

    #[test]
    fn a_small_loose_piece_rides_on_the_cloth_beside_it() {
        let mut geometry = RenderGeometry::default();
        panel(3, 40, Vec3::ZERO, &mut geometry);
        let strap = geometry.positions.len();
        // A loop, 2 cm in front of the strap.
        panel(3, 5, Vec3::new(0.0, -0.2, 0.02), &mut geometry);
        let mut free = free_below(&geometry, -0.005);
        free[strap..].fill(0.9);
        let (surface, sheet) = sheet(&geometry, &free, 0.03);
        assert!(sheet.vertices.iter().all(|v| (*v as usize) < strap));
        for v in strap..geometry.positions.len() {
            let on = sheet.on[v] as usize;
            assert!(on < strap && surface.places[on].distance(surface.places[v]) < 0.08);
            assert!(surface.free[v] > PINNED);
        }
    }
}

//! The detail levels of a hair.
//!
//! A lower level has fewer strips, and each is wider and has fewer rows. Strips that lie
//! together become one strip with the outline of all of them. The order in which they join
//! is the same for every level: a level only goes further, so its locks are a part of the
//! locks of the level before it, and they stay in place. The strips of a lock in a tail or a
//! braid join each other and no other lock, so the crossings of a braid stay. A coil becomes
//! a curl on its axis. Where the strips that are left lie apart, the least of them go.
//!
//! The strips keep the layout of the full hair: rows of two vertices, from the root to the
//! tip over one whole tile of the fiber atlas. So the hair material draws every level.
use crate::{
    FiberImages, HairBuild, HairKind, HairLayer, HairStrip, HairSurface,
    layout::{FIRST_AXIS, tile},
    ribbons::forward,
    strips::{START, smooth},
};
use human_core::{
    Vec2, Vec3,
    lod::{DetailLevel as Level, ReducedSurface},
};
use std::collections::{BTreeMap, BTreeSet};

/// Another version gives other levels from the same hair.
pub const REDUCTION_VERSION: u32 = 1;

/// The most triangles of a whole hair or beard at each detail level.
pub const fn budgets(kind: HairKind) -> [usize; 4] {
    match kind {
        HairKind::Scalp => [55_000, 18_000, 5_000, 900],
        HairKind::Beard => [20_000, 7_000, 1_800, 300],
    }
}

/// The points of a strip that tell how near two strips are.
const SAMPLES: usize = 8;
/// The most rows of a strip.
const MOST_ROWS: usize = 48;
/// The farthest apart that two strips can lie at one place of their length and still join, in
/// meters.
const FARTHEST: f32 = 0.05;

/// How a level draws a strip.
struct Rule {
    /// The distance between the rows that a joined strip takes from its members, and how far
    /// the strip may then leave them, in meters.
    spacing: f32,
    error: f32,
    /// How much wider than its members a joined strip is.
    cover: f32,
    /// The part of the tile that a joined strip shows. The ends of the fibers thin out.
    reach: f32,
}

impl Rule {
    fn of(level: Level) -> Self {
        let [spacing, error, cover, reach] = match level {
            Level::L0 | Level::L1 => [0.012, 0.0015, 1.0, 1.0],
            Level::L2 => [0.018, 0.004, 1.12, 0.92],
            Level::L3 => [0.05, 0.012, 1.3, 0.72],
        };
        Self {
            spacing,
            error,
            cover,
            reach,
        }
    }
}

/// A cross section of a strip.
#[derive(Clone, Copy, Debug)]
struct Row {
    center: Vec3,
    /// From the center to the second edge.
    half: Vec3,
    normal: Vec3,
    /// The distance from the root over the length of the strip.
    along: f32,
    /// A vertex of the row, for its influences.
    vertex: u32,
}

/// A strip of the full hair.
struct Strip {
    lock: u32,
    /// The strips of one group can join.
    group: (bool, u32),
    tile: u32,
    rows: Vec<Row>,
    length: f32,
    area: f32,
}

impl Strip {
    /// The cross section at a share of the length.
    fn at(&self, along: f32) -> Row {
        let k = self.rows.partition_point(|r| r.along <= along);
        let k = k.clamp(1, self.rows.len() - 1);
        let (a, b) = (self.rows[k - 1], self.rows[k]);
        let t = ((along - a.along) / (b.along - a.along).max(1e-6)).clamp(0.0, 1.0);
        // The edges of a strip can change sides between two rows.
        let other = if a.half.dot(b.half) < 0.0 {
            -b.half
        } else {
            b.half
        };
        Row {
            center: a.center.lerp(b.center, t),
            half: a.half.lerp(other, t),
            normal: a.normal.lerp(b.normal, t).normalize_or(a.normal),
            along,
            vertex: if t < 0.5 { a.vertex } else { b.vertex },
        }
    }
}

/// Take the strips of a hair apart. Single strands are less than a pixel at every lower level.
fn strips(build: &HairBuild, surface: &HairSurface, atlas: &FiberImages) -> Vec<Strip> {
    let bundles = build.guides.iter().filter_map(|g| Some((g.id, g.bundle?)));
    let bundles = bundles.collect::<BTreeMap<_, _>>();
    let mut first = 0;
    let mut strips = Vec::new();
    for known in &build.strips {
        let rows = first..first + known.rows as usize;
        first = rows.end;
        if known.layer != HairLayer::Strands {
            strips.extend(strip(known, surface, rows, atlas, &bundles));
        }
    }
    strips
}

fn strip(
    known: &HairStrip,
    surface: &HairSurface,
    range: std::ops::Range<usize>,
    atlas: &FiberImages,
    bundles: &BTreeMap<u32, u32>,
) -> Option<Strip> {
    let g = &surface.geometry;
    let mut rows: Vec<Row> = Vec::with_capacity(range.len());
    let mut length = 0.0;
    let mut area = 0.0;
    for row in range.clone() {
        let [a, b] = [2 * row, 2 * row + 1];
        let half = (g.positions[b] - g.positions[a]) * 0.5;
        let center = g.positions[a] + half;
        if let Some(last) = rows.last() {
            let step = last.center.distance(center);
            length += step;
            area += step * (last.half.length() + half.length());
        }
        rows.push(Row {
            center,
            half,
            normal: (g.normals[a] + g.normals[b]).normalize_or(Vec3::Z),
            along: length,
            vertex: a as u32,
        });
    }
    if rows.len() < 2 || length < 1e-4 {
        return None;
    }
    rows.iter_mut().for_each(|row| row.along /= length);
    let vertices = 2 * range.start..2 * range.end;
    let count = vertices.len() as f32;
    let middle = vertices.map(|i| g.uvs[i]).sum::<Vec2>() / count;
    let tile = atlas.tile_at(middle) as u32;
    let group = if known.guide >= FIRST_AXIS {
        // The band around a tie is no lock.
        (true, u32::MAX)
    } else if bundles.contains_key(&known.guide) {
        (true, known.lock)
    } else {
        (false, u32::from(known.layer == HairLayer::Roots))
    };
    (tile != tile::STRAND).then_some(Strip {
        lock: known.lock,
        group,
        tile,
        rows,
        length,
        area,
    })
}

/// The joined strips of a level.
#[derive(Clone, Debug)]
struct Cluster {
    /// The members, the greatest first.
    strips: Vec<usize>,
    group: (bool, u32),
    area: f32,
    /// The mean of the members at [`SAMPLES`] places, by their area.
    path: [Vec3; SAMPLES],
}

/// Ward's cost of joining two clusters: how far their strips move from their places. Infinite
/// for strips that lie apart, such as the loose hair at the two ears.
fn cost(a: &Cluster, b: &Cluster) -> f32 {
    let far = a.path.iter().zip(&b.path);
    let far = far.map(|(p, q)| p.distance_squared(*q));
    let (sum, most) = far.fold((0.0f32, 0.0f32), |(sum, most), d| (sum + d, most.max(d)));
    if a.group != b.group || most > FARTHEST * FARTHEST {
        return f32::INFINITY;
    }
    a.area * b.area / (a.area + b.area).max(1e-12) * sum
}

/// Joins the nearest strips, one pair at a time.
struct Tree {
    clusters: Vec<Option<Cluster>>,
    /// The nearest later cluster of each cluster, and the cost of joining it.
    next: Vec<(f32, usize)>,
    alive: usize,
}

impl Tree {
    fn new(strips: &[Strip]) -> Self {
        let clusters = strips.iter().enumerate().map(|(i, strip)| {
            Some(Cluster {
                strips: vec![i],
                group: strip.group,
                area: strip.area,
                path: std::array::from_fn(|k| strip.at(k as f32 / (SAMPLES - 1) as f32).center),
            })
        });
        let clusters = clusters.collect::<Vec<_>>();
        let mut tree = Self {
            alive: clusters.len(),
            next: vec![(f32::INFINITY, 0); clusters.len()],
            clusters,
        };
        for i in 0..tree.clusters.len() {
            tree.look(i);
        }
        tree
    }

    fn look(&mut self, i: usize) {
        self.next[i] = (f32::INFINITY, 0);
        let Some(own) = &self.clusters[i] else {
            return;
        };
        let later = self.clusters.iter().enumerate().skip(i + 1);
        let best = later
            .filter_map(|(j, other)| Some((cost(own, other.as_ref()?), j)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        self.next[i] = best.unwrap_or((f32::INFINITY, 0));
    }

    /// Join strips until `count` clusters are left. Where no two of them can join, the least
    /// one goes.
    fn cut(&mut self, count: usize, strips: &[Strip]) {
        while self.alive > count {
            let nearest = self.next.iter().enumerate();
            let nearest = nearest.min_by(|a, b| a.1.0.total_cmp(&b.1.0));
            let Some((i, &(_, j))) = nearest.filter(|(_, (cost, _))| cost.is_finite()) else {
                let live = self.clusters.iter().enumerate();
                let live = live.filter_map(|(i, c)| Some((c.as_ref()?.area, i)));
                let least = live.min_by(|a, b| a.0.total_cmp(&b.0));
                self.clusters[least.expect("a live cluster").1] = None;
                self.alive -= 1;
                continue;
            };
            let [a, b] = [i, j].map(|k| self.clusters[k].take().expect("a live cluster"));
            let area = a.area + b.area;
            let share = b.area / area.max(1e-12);
            let mut members = a.strips;
            members.extend(b.strips);
            members.sort_by(|&x, &y| strips[y].area.total_cmp(&strips[x].area).then(x.cmp(&y)));
            self.clusters[i] = Some(Cluster {
                strips: members,
                group: a.group,
                area,
                path: std::array::from_fn(|k| a.path[k].lerp(b.path[k], share)),
            });
            self.next[j] = (f32::INFINITY, 0);
            self.alive -= 1;
            // Every cluster before the joined one can be nearer to it now, and those that
            // had one of the two as their nearest look again.
            for k in 0..j {
                if k == i || self.next[k].1 == i || self.next[k].1 == j {
                    self.look(k);
                } else if k < i
                    && let (Some(own), Some(joined)) = (&self.clusters[k], &self.clusters[i])
                {
                    let near = self::cost(own, joined);
                    if near < self.next[k].0 {
                        self.next[k] = (near, i);
                    }
                }
            }
        }
    }
}

/// The outline of the members of a cluster, from the root to the tip.
fn join(members: &[&Strip], rule: &Rule) -> Vec<Row> {
    let all = members.iter().map(|m| m.area).sum::<f32>().max(1e-12);
    let mean =
        |value: fn(&Strip) -> f32| members.iter().map(|m| value(m) * m.area).sum::<f32>() / all;
    let length = mean(|m| m.length);
    let count = ((length / rule.spacing).ceil() as usize).clamp(3, MOST_ROWS);
    let mut last = Vec3::ZERO;
    let mut rows = Vec::with_capacity(count + 1);
    for k in 0..=count {
        let along = k as f32 / count as f32;
        let cuts = members.iter().map(|m| (m.at(along), m.area / all));
        let cuts = cuts.collect::<Vec<_>>();
        let center = cuts.iter().map(|(c, w)| c.center * *w).sum::<Vec3>();
        let normal = cuts.iter().map(|(c, w)| c.normal * *w).sum::<Vec3>();
        let normal = normal.normalize_or(cuts[0].0.normal);
        // The members lie side by side in this direction: that of their edges, and that in
        // which their places spread.
        let aim = cuts[0].0.half;
        let side = cuts.iter().map(|(c, w)| {
            let way = c.half * *w;
            let spread = (c.center - center).reject_from_normalized(normal) * *w;
            let [way, spread] = [way, spread].map(|v| if v.dot(aim) < 0.0 { -v } else { v });
            way + spread
        });
        let side = side.sum::<Vec3>().reject_from_normalized(normal);
        let side = side.normalize_or(aim.normalize_or(normal.any_orthonormal_vector()));
        let side = if side.dot(last) < 0.0 { -side } else { side };
        last = side;
        let normal = normal.reject_from_normalized(side).normalize_or(normal);
        let (mut low, mut high) = (0.0f32, 0.0f32);
        let mut out = 0.0f32;
        for (cut, _) in &cuts {
            let way = cut.center - center;
            let (across, half) = (way.dot(side), cut.half.dot(side).abs());
            low = low.min(across - half);
            high = high.max(across + half);
            // The outer hair makes the outline of the head.
            out = out.max(way.dot(normal));
        }
        rows.push(Row {
            center: center + side * ((low + high) * 0.5) + normal * out,
            half: side * ((high - low) * 0.5 * rule.cover),
            normal,
            along,
            vertex: cuts[0].0.vertex,
        });
    }
    rows
}

/// Leave out the rows that a strip does not need: without them it stays within `error`. The
/// strip gets wider by what it leaves out, so a braid keeps its outline.
fn thin(mut rows: Vec<Row>, error: f32) -> Vec<Row> {
    let mut keep = vec![false; rows.len()];
    let last = rows.len() - 1;
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((a, b)) = open.pop() {
        let mut worst = (error, 0);
        let mut left = 0.0f32;
        for k in a + 1..b {
            let t = (rows[k].along - rows[a].along) / (rows[b].along - rows[a].along).max(1e-6);
            let middle = rows[a].center.lerp(rows[b].center, t);
            let way = rows[b].center - rows[a].center;
            let off = (rows[k].center - middle).reject_from(if way.length_squared() > 1e-12 {
                way
            } else {
                Vec3::Y
            });
            left = left.max(off.length());
            let half = rows[a].half.lerp(rows[b].half, t);
            // A strip that turns about its length needs rows too.
            let far = off.length().max(0.6 * (half - rows[k].half).length());
            if far > worst.0 {
                worst = (far, k);
            }
        }
        if worst.1 > 0 {
            keep[worst.1] = true;
            open.extend([(a, worst.1), (worst.1, b)]);
            continue;
        }
        for end in [a, b] {
            let half = &mut rows[end].half;
            *half += half.normalize_or_zero() * (0.35 * left);
        }
    }
    let kept = rows.into_iter().zip(keep);
    kept.filter_map(|(row, keep)| keep.then_some(row)).collect()
}

/// The tile of a joined strip.
fn joined_tile(members: &[&Strip], atlas: &FiberImages, level: Level) -> u32 {
    let mut areas = BTreeMap::<u32, f32>::new();
    for member in members {
        *areas.entry(member.tile).or_default() += member.area;
    }
    let most = areas.iter().max_by(|a, b| a.1.total_cmp(b.1));
    let most = most.map_or(tile::DENSE, |(tile, _)| *tile);
    let count = atlas.tiles().len() as u32;
    let known = |tile: u32| if tile < count { tile } else { tile::DENSE };
    match most {
        tile::COIL => known(tile::CURLS),
        // A few separate hairs of many strips lie close together.
        tile::SPARSE | tile::SPLIT if members.len() > 2 => tile::DENSE,
        tile::BOUND | tile::TUFTS | tile::CURLS if level < Level::L3 => most,
        _ if level == Level::L3 => known(tile::BOUND),
        _ => most,
    }
}

/// Draw the clusters of a level. `None` when they need more than `most` triangles.
fn draw(
    surface: &HairSurface,
    strips: &[Strip],
    tree: &Tree,
    atlas: &FiberImages,
    (level, most): (Level, usize),
) -> Option<ReducedSurface> {
    let rule = Rule::of(level);
    let mut out = ReducedSurface::default();
    let (columns, lines) = atlas.atlas_size();
    for cluster in tree.clusters.iter().flatten() {
        let members = cluster.strips.iter().map(|&i| &strips[i]);
        let members = members.collect::<Vec<_>>();
        let first = members[0];
        let band = cluster.group == (true, u32::MAX);
        let coil = first.tile == tile::COIL && level > Level::L1;
        let single = members.len() == 1 && !coil;
        let (rows, tile) = if single {
            (first.rows.clone(), first.tile)
        } else {
            let tile = joined_tile(&members, atlas, level);
            (join(&members, &rule), tile)
        };
        let rows = thin(rows, rule.error);
        let g = &mut out.geometry;
        let base = g.positions.len();
        let [x, y, w, h] = atlas.tiles()[tile as usize];
        let reach = if single { 1.0 } else { rule.reach };
        for row in &rows {
            // The end of a joined strip tapers like the ends of its members.
            let taper = if single || level == Level::L3 {
                1.0
            } else {
                1.0 - 0.6 * smooth(0.75, 1.0, row.along)
            };
            let start = g.positions.len();
            for edge in [-1.0f32, 1.0] {
                g.positions.push(row.center + row.half * (edge * taper));
                let side = row.half.normalize_or_zero();
                let normal = row.normal + side * (0.14 * edge);
                g.normals.push(normal.normalize_or(row.normal));
                let px = x as f32 + 0.5 + (edge + 1.0) * 0.5 * (w - 1) as f32;
                let v = if band {
                    0.1 + 0.5 * row.along
                } else {
                    START + (1.0 - START) * reach * row.along
                };
                let py = y as f32 + 0.5 + v * (h - 1) as f32;
                g.uvs
                    .push(Vec2::new(px / columns as f32, py / lines as f32));
                g.render_to_logical.push(g.positions.len() as u32 - 1);
                if let Some(weights) = surface.skin_weights.get(row.vertex as usize) {
                    out.weights.push(weights.clone());
                }
            }
            if start == base {
                continue;
            }
            let corner = |i: usize| (g.positions[i], g.normals[i]);
            let [a, b, c, d] = [start - 2, start - 1, start, start + 1];
            let [p, q, r, s] = [a, b, c, d].map(corner);
            // The two faces of a row that turns over show different sides.
            let faces = [[(a, p), (b, q), (c, r)], [(c, r), (b, q), (d, s)]];
            for [i, j, k] in faces {
                let [i, j, k] = if forward(i.1, j.1, k.1) {
                    [i.0, j.0, k.0]
                } else {
                    [i.0, k.0, j.0]
                };
                g.indices.extend([i, j, k].map(|i| i as u32));
            }
        }
        if g.indices.len() / 3 > most {
            return None;
        }
    }
    Some(out)
}

/// A hair at a detail level.
#[derive(Clone, Default)]
pub struct HairLevel {
    pub surface: ReducedSurface,
    /// The locks that the level draws. Each of them is in the level before it too.
    pub locks: BTreeSet<u32>,
}

/// Draw a hair at a detail level: at most as many triangles as [`budgets`] has for it.
/// `surface` is the full surface of the build, and `atlas` is its atlas, at any size.
pub fn reduce(
    build: &HairBuild,
    surface: &HairSurface,
    atlas: &FiberImages,
    level: Level,
) -> HairLevel {
    if level == Level::L0 {
        return HairLevel {
            surface: ReducedSurface {
                geometry: surface.geometry.clone(),
                weights: surface.skin_weights.clone(),
            },
            locks: build.strips.iter().map(|s| s.lock).collect(),
        };
    }
    let strips = strips(build, surface, atlas);
    let mut tree = Tree::new(&strips);
    let most = budgets(build.kind)[level as usize];
    loop {
        if let Some(surface) = draw(surface, &strips, &tree, atlas, (level, most)) {
            let clusters = tree.clusters.iter().flatten();
            return HairLevel {
                surface,
                locks: clusters.map(|c| strips[c.strips[0]].lock).collect(),
            };
        }
        // One twentieth at a time comes near to the budget from above.
        tree.cut(tree.alive * 19 / 20, &strips);
    }
}

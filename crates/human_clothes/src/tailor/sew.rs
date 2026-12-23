//! Cuts the panels of a pattern at one spacing and joins them at their seams.
use super::{
    cut::{Cage, Finder, Flat, Side, even, fill},
    pattern::{Hem, Join, Node, Panel, Pattern, Span, error},
};
use human_core::{HumanResult, Vec2};
use std::{collections::BTreeMap, sync::Arc};

/// Two places on a side closer than this are the same place.
const SAME: f32 = 2e-3;

impl Panel {
    pub fn cage(&self) -> Cage<'_, Node> {
        Cage {
            rows: self.rows,
            cols: self.cols,
            nodes: &self.nodes,
            creases: [&self.creases[0], &self.creases[1]],
        }
    }

    pub fn sheet(&self, place: Vec2) -> Vec2 {
        self.cage().at(place.x, place.y).sheet
    }

    /// The place at this distance from an edge, measured on the sheet across the panel.
    pub fn inset(&self, side: Side, f: f32, distance: f32) -> Vec2 {
        let along = |d: f32| match side {
            Side::Top => Vec2::new(f, d),
            Side::Bottom => Vec2::new(f, 1. - d),
            Side::Left => Vec2::new(d, f),
            Side::Right => Vec2::new(1. - d, f),
        };
        const FINE: usize = 200;
        let mut last = self.sheet(along(0.));
        let mut sum = 0.;
        for i in 1..=FINE {
            let p = self.sheet(along(i as f32 / FINE as f32));
            let step = p.distance(last);
            if sum + step >= distance {
                let part = (distance - sum) / step.max(1e-9);
                return along((i as f32 - 1. + part) / FINE as f32);
            }
            sum += step;
            last = p;
        }
        along(1.)
    }

    /// The part of a side that a place lies over, and its distance from that side.
    pub fn over(&self, side: Side, place: Vec2) -> (f32, f32) {
        let (f, d) = match side {
            Side::Top => (place.x, place.y),
            Side::Bottom => (place.x, 1. - place.y),
            Side::Left => (place.y, place.x),
            Side::Right => (place.y, 1. - place.x),
        };
        const FINE: usize = 12;
        let at = |k: usize| {
            let d = d * k as f32 / FINE as f32;
            self.sheet(match side {
                Side::Top => Vec2::new(f, d),
                Side::Bottom => Vec2::new(f, 1. - d),
                Side::Left => Vec2::new(d, f),
                Side::Right => Vec2::new(1. - d, f),
            })
        };
        let length = (1..=FINE).map(|k| at(k).distance(at(k - 1))).sum();
        (f, length)
    }
}

/// The vertices of a part of a side, in the direction of rising nodes.
pub(super) struct Segment {
    pub from: f32,
    pub to: f32,
    pub ids: Vec<u32>,
}

/// One panel, cut out.
pub(super) struct Blank {
    pub flat: Flat,
    pub places: Vec<Vec2>,
    pub nodes: Vec<Node>,
    pub sides: [Vec<Segment>; 4],
}

/// One copy of a panel.
pub(super) struct Piece {
    pub panel: usize,
    pub mirrored: bool,
    /// The first corner of the piece. The corners of all pieces have one numbering.
    pub first: usize,
    pub blank: Arc<Blank>,
}

/// All pieces of a garment. A corner is a vertex of one piece. Corners that a seam joins share
/// a point.
pub(super) struct Sewn {
    pub pieces: Vec<Piece>,
    /// The point of each corner.
    pub points: Vec<u32>,
    pub count: usize,
}

type Breaks = BTreeMap<(usize, Side), Vec<f32>>;

fn add_break(breaks: &mut Breaks, panel: usize, side: Side, at: f32) -> bool {
    let list = breaks.entry((panel, side)).or_insert_with(|| vec![0., 1.]);
    if list.iter().any(|v| (v - at).abs() < SAME) {
        return false;
    }
    list.push(at);
    list.sort_by(f32::total_cmp);
    true
}

/// The place on `b` that lies on the place `f` of `a`, when a seam joins them.
fn across(a: &Span, b: &Span, f: f32) -> Option<f32> {
    let part = (f - a.from) / (a.to - a.from);
    (-SAME..=1. + SAME)
        .contains(&part)
        .then(|| b.from + (b.to - b.from) * part.clamp(0., 1.))
}

impl Sewn {
    pub fn new(pattern: &Pattern, spacing: f32) -> HumanResult<Self> {
        let breaks = Self::breaks(pattern);
        let counts = Self::counts(pattern, &breaks, spacing);
        let mut pieces = Vec::new();
        let mut first = 0;
        for (id, panel) in pattern.panels.iter().enumerate() {
            let bands: Vec<&Hem> = pattern
                .hems
                .iter()
                .filter(|h| h.span.panel == id && h.band > 0.)
                .collect();
            let blank = Arc::new(blank(panel, id, &breaks, &counts, &bands, spacing));
            for mirrored in [false, true] {
                if mirrored && !panel.mirrored {
                    continue;
                }
                pieces.push(Piece {
                    panel: id,
                    mirrored,
                    first,
                    blank: Arc::clone(&blank),
                });
                first += blank.flat.points.len();
            }
        }
        let mut sewn = Self {
            pieces,
            points: (0..first as u32).collect(),
            count: first,
        };
        sewn.join(pattern)?;
        Ok(sewn)
    }

    fn breaks(pattern: &Pattern) -> Breaks {
        let mut breaks = Breaks::new();
        for panel in 0..pattern.panels.len() {
            for side in Side::ALL {
                breaks.insert((panel, side), vec![0., 1.]);
            }
        }
        for span in pattern
            .seams
            .iter()
            .flat_map(|s| [s.a, s.b])
            .chain(pattern.hems.iter().map(|h| h.span))
        {
            add_break(&mut breaks, span.panel, span.side, span.from);
            add_break(&mut breaks, span.panel, span.side, span.to);
        }
        // The inner line of a trim ends on the two sides beside its edge.
        for hem in pattern.hems.iter().filter(|h| h.band > 0.) {
            let panel = &pattern.panels[hem.span.panel];
            let ends = match hem.span.side {
                Side::Top | Side::Bottom => [(Side::Left, 0.), (Side::Right, 1.)],
                Side::Left | Side::Right => [(Side::Top, 0.), (Side::Bottom, 1.)],
            };
            for (side, f) in ends {
                let place = panel.inset(hem.span.side, f, hem.band);
                let at = match side {
                    Side::Left | Side::Right => place.y,
                    Side::Top | Side::Bottom => place.x,
                };
                add_break(&mut breaks, hem.span.panel, side, at);
            }
        }
        // Both sides of a seam break at the same places.
        loop {
            let mut changed = false;
            for seam in &pattern.seams {
                for (a, b) in [(seam.a, seam.b), (seam.b, seam.a)] {
                    for f in breaks[&(a.panel, a.side)].clone() {
                        if let Some(g) = across(&a, &b, f) {
                            changed |= add_break(&mut breaks, b.panel, b.side, g);
                        }
                    }
                }
            }
            if !changed {
                return breaks;
            }
        }
    }

    /// The number of edges in each part of a side. Both sides of a seam have the same number.
    fn counts(
        pattern: &Pattern,
        breaks: &Breaks,
        spacing: f32,
    ) -> BTreeMap<(usize, Side), Vec<usize>> {
        let mut counts: BTreeMap<(usize, Side), Vec<usize>> = BTreeMap::new();
        for (&(id, side), list) in breaks {
            let panel = &pattern.panels[id];
            let parts = list
                .windows(2)
                .map(|w| {
                    let at = |k: usize| {
                        let f = w[0] + (w[1] - w[0]) * k as f32 / 24.;
                        panel.sheet(side.place(f))
                    };
                    let length: f32 = (1..=24).map(|k| at(k).distance(at(k - 1))).sum();
                    ((length / spacing).round() as usize).max(1)
                })
                .collect();
            counts.insert((id, side), parts);
        }
        loop {
            let mut changed = false;
            for seam in &pattern.seams {
                for (i, j) in pairs(breaks, &seam.a, &seam.b) {
                    let (a, b) = ((seam.a.panel, seam.a.side), (seam.b.panel, seam.b.side));
                    let most = counts[&a][i].max(counts[&b][j]);
                    for (key, k) in [(a, i), (b, j)] {
                        let list = counts.get_mut(&key).expect("each side has counts");
                        changed |= list[k] != most;
                        list[k] = most;
                    }
                }
            }
            if !changed {
                return counts;
            }
        }
    }

    fn join(&mut self, pattern: &Pattern) -> HumanResult<()> {
        let mut parent: Vec<u32> = self.points.clone();
        fn root(parent: &mut [u32], mut i: u32) -> u32 {
            while parent[i as usize] != i {
                parent[i as usize] = parent[parent[i as usize] as usize];
                i = parent[i as usize];
            }
            i
        }
        let copies = |panel: usize| {
            self.pieces
                .iter()
                .filter(move |p| p.panel == panel)
                .collect::<Vec<_>>()
        };
        for seam in &pattern.seams {
            let (a, b) = (copies(seam.a.panel), copies(seam.b.panel));
            for (i, a) in a.iter().enumerate() {
                let b = match seam.join {
                    Join::Same => b[i.min(b.len() - 1)],
                    Join::Across => b[(b.len() - 1).saturating_sub(i)],
                };
                let left = &a.blank.sides[seam.a.side as usize];
                let right = &b.blank.sides[seam.b.side as usize];
                let turned = (seam.a.to > seam.a.from) != (seam.b.to > seam.b.from);
                for (left, right) in matched(left, right, &seam.a, &seam.b) {
                    if left.ids.len() != right.ids.len() {
                        return Err(error("the sides of a seam have different vertices"));
                    }
                    let mut other = right.ids.clone();
                    if turned {
                        other.reverse();
                    }
                    for (l, r) in left.ids.iter().zip(other) {
                        let x = root(&mut parent, a.first as u32 + l);
                        let y = root(&mut parent, b.first as u32 + r);
                        parent[x.max(y) as usize] = x.min(y);
                    }
                }
            }
        }
        let mut names = vec![u32::MAX; parent.len()];
        let mut next = 0;
        for i in 0..parent.len() as u32 {
            let r = root(&mut parent, i) as usize;
            if names[r] == u32::MAX {
                names[r] = next;
                next += 1;
            }
            self.points[i as usize] = names[r];
        }
        self.count = next as usize;
        Ok(())
    }
}

/// The parts of two sides that lie on each other in a seam, by index.
fn pairs(breaks: &Breaks, a: &Span, b: &Span) -> Vec<(usize, usize)> {
    let (la, lb) = (&breaks[&(a.panel, a.side)], &breaks[&(b.panel, b.side)]);
    let mut out = Vec::new();
    for (i, w) in la.windows(2).enumerate() {
        let middle = (w[0] + w[1]) * 0.5;
        if middle < a.from.min(a.to) || middle > a.from.max(a.to) {
            continue;
        }
        let Some(g) = across(a, b, middle) else {
            continue;
        };
        if let Some(j) = lb.windows(2).position(|w| w[0] <= g && g <= w[1]) {
            out.push((i, j));
        }
    }
    out
}

fn matched<'a>(
    a: &'a [Segment],
    b: &'a [Segment],
    span_a: &Span,
    span_b: &Span,
) -> Vec<(&'a Segment, &'a Segment)> {
    a.iter()
        .filter_map(|x| {
            let middle = (x.from + x.to) * 0.5;
            if middle < span_a.from.min(span_a.to) || middle > span_a.from.max(span_a.to) {
                return None;
            }
            let g = across(span_a, span_b, middle)?;
            let y = b.iter().find(|y| y.from <= g && g <= y.to)?;
            Some((x, y))
        })
        .collect()
}

/// Cut one panel: its border, the lines of its trims and the triangles between them.
fn blank(
    panel: &Panel,
    id: usize,
    breaks: &Breaks,
    counts: &BTreeMap<(usize, Side), Vec<usize>>,
    bands: &[&Hem],
    spacing: f32,
) -> Blank {
    let mut places: Vec<Vec2> = Vec::new();
    let mut sides: [Vec<Segment>; 4] = Default::default();
    // Walk around the panel: along the top and down on the right, then back.
    for side in Side::ALL {
        let back = matches!(side, Side::Bottom | Side::Left);
        let list = &breaks[&(id, side)];
        let mut parts: Vec<Segment> = Vec::new();
        for k in 0..list.len() - 1 {
            let k = if back { list.len() - 2 - k } else { k };
            let (from, to) = (list[k], list[k + 1]);
            let count = counts[&(id, side)][k];
            let mut fs = even(count, |f| panel.sheet(side.place(from + (to - from) * f)));
            if back {
                fs.reverse();
            }
            let mut ids = Vec::new();
            for (i, f) in fs.iter().enumerate() {
                // The last vertex of a part is the first one of the next part.
                if i < count {
                    places.push(side.place(from + (to - from) * f));
                    ids.push(places.len() as u32 - 1);
                }
            }
            ids.push(places.len() as u32);
            if back {
                ids.reverse();
            }
            parts.push(Segment { from, to, ids });
        }
        parts.sort_by(|a, b| a.from.total_cmp(&b.from));
        sides[side as usize] = parts;
    }
    // The walk is closed: the vertex after the last one is the first one.
    let border = places.len() as u32;
    for segment in sides.iter_mut().flatten() {
        for i in &mut segment.ids {
            *i %= border;
        }
    }
    let points: Vec<Vec2> = places.iter().map(|p| panel.sheet(*p)).collect();
    let mut lines = lines(panel, bands, spacing);
    for line in &mut lines {
        // A line ends at a vertex of the border.
        let last = line.len().saturating_sub(1);
        for k in [0, last] {
            let Some(end) = line.get_mut(k) else { continue };
            let p = panel.sheet(*end);
            for (q, place) in points.iter().zip(&places) {
                if q.distance(p) < spacing * 0.4 {
                    *end = *place;
                }
            }
        }
    }
    let on_sheet: Vec<Vec<Vec2>> = lines
        .iter()
        .map(|line| line.iter().map(|p| panel.sheet(*p)).collect())
        .collect();
    let flat = fill(&points, &on_sheet, spacing);
    let finder = Finder::new(panel.rows, panel.cols, |s, t| panel.sheet(Vec2::new(s, t)));
    // A point of a line has its exact place, which decides the side of the line.
    let exact: Vec<(Vec2, Vec2)> = on_sheet
        .into_iter()
        .flatten()
        .zip(lines.into_iter().flatten())
        .collect();
    for p in &flat.points[places.len()..] {
        let place = exact
            .iter()
            .find(|(q, _)| q.distance_squared(*p) < 1e-6)
            .map_or_else(|| finder.place(*p).0, |(_, place)| *place);
        places.push(place);
    }
    let cage = panel.cage();
    let nodes = places.iter().map(|p| cage.at(p.x, p.y)).collect();
    Blank {
        flat,
        places,
        nodes,
        sides,
    }
}

/// The inner line of each trim, as places. A line ends where it meets an earlier trim.
fn lines(panel: &Panel, bands: &[&Hem], spacing: f32) -> Vec<Vec<Vec2>> {
    let mut lines: Vec<Vec<Vec2>> = Vec::new();
    for (k, hem) in bands.iter().enumerate() {
        let at = |f: f32| panel.inset(hem.span.side, f, hem.band);
        let length: f32 = (1..=24)
            .map(|i| {
                let [a, b] = [i - 1, i].map(|i| panel.sheet(at(i as f32 / 24.)));
                a.distance(b)
            })
            .sum();
        let count = ((length / spacing).round() as usize).max(2);
        let mut line: Vec<Vec2> = even(count, |f| panel.sheet(at(f)))
            .into_iter()
            .map(at)
            .collect();
        for (j, other) in bands[..k].iter().enumerate() {
            let depth = |p: Vec2| panel.over(other.span.side, p).1 - other.band;
            let hidden: Vec<bool> = line.iter().map(|p| depth(*p) < -1e-3).collect();
            if !hidden.contains(&true) {
                continue;
            }
            let mut kept: Vec<Vec2> = Vec::new();
            for i in 0..line.len() {
                if i > 0 && hidden[i] != hidden[i - 1] {
                    // The crossing of both lines becomes a vertex of both.
                    let (mut a, mut b) = (line[i - 1], line[i]);
                    let first = hidden[i - 1];
                    for _ in 0..24 {
                        let middle = (a + b) * 0.5;
                        if (depth(middle) < 0.) == first {
                            a = middle;
                        } else {
                            b = middle;
                        }
                    }
                    let crossing = (a + b) * 0.5;
                    if let Some(old) = lines[j].iter_mut().min_by(|x, y| {
                        x.distance_squared(crossing)
                            .total_cmp(&y.distance_squared(crossing))
                    }) {
                        *old = crossing;
                    }
                    if first {
                        kept.push(crossing);
                    } else {
                        kept.push(crossing);
                        break;
                    }
                }
                if !hidden[i] {
                    kept.push(line[i]);
                }
            }
            // A vertex right beside the crossing would leave a sliver.
            kept.dedup_by(|b, a| panel.sheet(*a).distance(panel.sheet(*b)) < spacing * 0.35);
            line = kept;
        }
        lines.push(line);
    }
    lines
}

//! Keep the outer cards in a set of horizontal slices and the cards that
//! define the crown. Never cut half a card out of its alpha texture.
use super::DetailLevel;
use crate::{Vec3, geometry::RenderGeometry};

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

pub(super) fn select_cards(g: &mut RenderGeometry, level: DetailLevel) {
    if g.indices.is_empty() {
        return;
    }
    let (fraction, bands, views) = match level {
        DetailLevel::L0 => return,
        DetailLevel::L1 => (0.65, 8, 16),
        DetailLevel::L2 => (0.38, 5, 12),
        DetailLevel::L3 => (0.18, 3, 8),
    };
    let n = g.positions.len();
    let mut parents: Vec<_> = (0..n).collect();
    // UV seams can split a single cap into separate render surfaces. Keep
    // those pieces together when choosing which cards cover the hairline.
    if level == DetailLevel::L1 {
        let mut copies = std::collections::BTreeMap::new();
        for (i, &logical) in g.render_to_logical.iter().enumerate() {
            parents[i] = *copies.entry(logical).or_insert(i);
        }
    }
    for &[a, b, c] in g.indices.as_chunks::<3>().0 {
        let first = root(&mut parents, a as usize);
        for i in [b, c] {
            let other = root(&mut parents, i as usize);
            parents[other] = first;
        }
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = -min;
    let mut area = vec![0.; n];
    for tri in g.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| g.positions[i as usize]);
        area[root(&mut parents, tri[0] as usize)] += (b - a).cross(c - a).length();
        min = min.min(a.min(b).min(c));
        max = max.max(a.max(b).max(c));
    }
    let mut cards: Vec<_> = (0..n).filter(|&i| area[i] > 0.).collect();
    // With only a few broad cards, removing even one can open a gap. The
    // ordinary edge reduction still simplifies each retained card.
    if cards.len() < 3 || (level == DetailLevel::L1 && cards.len() < 24) {
        return;
    }
    let center = (max + min) * 0.5;
    let scale = (max - min).max(Vec3::splat(1e-5));
    let directions: Vec<_> = (0..views)
        .map(|i| {
            let angle = std::f32::consts::TAU * i as f32 / views as f32;
            Vec3::new(angle.cos(), 0., angle.sin())
        })
        .collect();
    let mut profile = vec![(f32::NEG_INFINITY, 0); bands * views + 2];
    let mut depth = vec![0_f32; n];
    for &i in &g.indices {
        let i = i as usize;
        let card = root(&mut parents, i);
        let point = (g.positions[i] - center) / scale;
        let band = (((point.y + 0.5) * bands as f32) as usize).min(bands - 1);
        let mut sample = |index: usize, d: f32| {
            if d > profile[index].0 {
                profile[index] = (d, card);
            }
        };
        for (j, &dir) in directions.iter().enumerate() {
            sample(band * views + j, dir.dot(point));
        }
        sample(bands * views, point.y);
        sample(bands * views + 1, -point.y);
        depth[card] = depth[card].max(point.length_squared());
    }
    let mut keep = vec![false; n];
    for (d, i) in profile {
        if d.is_finite() {
            keep[i] = true;
        }
    }
    // Broad cards carry more opacity than a fine strand at the same depth.
    let score = |i: usize| depth[i] * area[i].sqrt();
    cards.sort_by(|&a, &b| {
        keep[b]
            .cmp(&keep[a])
            .then_with(|| score(b).total_cmp(&score(a)))
    });
    for &i in cards
        .iter()
        .take((cards.len() as f32 * fraction).ceil() as usize)
    {
        keep[i] = true;
    }
    g.indices.retain(|&i| keep[root(&mut parents, i as usize)]);
}

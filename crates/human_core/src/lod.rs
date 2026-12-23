//! Render-only derivatives of a fitted, masked rest surface. Nothing here changes
//! logical indices, the source of a fit, a coverage mask or the fitted skeleton.
mod collapse;

use crate::{
    ErrorCode, HumanError, HumanResult, Vec3,
    face::{FaceKind, eyebrows::BrowShape, strands::Patch},
    geometry::RenderGeometry,
    rig::Influence,
};

/// Change this version when the topology, UV layout or the reduction rules change.
pub const REDUCTION_VERSION: u32 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DetailLevel {
    #[default]
    L0,
    L1,
    L2,
    L3,
}

impl DetailLevel {
    pub const ALL: [Self; 4] = [Self::L0, Self::L1, Self::L2, Self::L3];

    pub fn map_size(self) -> Option<u32> {
        match self {
            Self::L0 => None,
            Self::L1 => Some(1024),
            Self::L2 => Some(512),
            Self::L3 => Some(256),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum SurfaceKind {
    Body,
    /// The remapped hm08 skin has separate eyelid and lip islands.
    Hm08Body,
    Garment,
    Brows(BrowShape),
    Face(FaceKind),
}

/// A compact draw, with one full influence list per vertex for a skinned model.
/// The renderer derives its own four-weight layout from these same lists.
#[derive(Clone, Default)]
pub struct ReducedSurface {
    pub geometry: RenderGeometry,
    pub weights: Vec<Vec<Influence>>,
}

impl ReducedSurface {
    pub fn append(&mut self, other: Self) {
        let first = self.geometry.positions.len() as u32;
        self.geometry.positions.extend(other.geometry.positions);
        self.geometry.normals.extend(other.geometry.normals);
        self.geometry.uvs.extend(other.geometry.uvs);
        self.geometry
            .render_to_logical
            .extend(other.geometry.render_to_logical);
        self.geometry
            .indices
            .extend(other.geometry.indices.into_iter().map(|i| i + first));
        self.weights.extend(other.weights);
    }

    fn compact(&mut self, smooth: bool) {
        let mut next = Self::default();
        let mut remap = vec![u32::MAX; self.geometry.positions.len()];
        let g = &self.geometry;
        for &i in &g.indices {
            let i = i as usize;
            if remap[i] == u32::MAX {
                remap[i] = next.geometry.positions.len() as u32;
                next.geometry.positions.push(g.positions[i]);
                next.geometry.uvs.push(g.uvs[i]);
                next.geometry.normals.push(g.normals[i]);
                next.geometry.render_to_logical.push(g.render_to_logical[i]);
                if !self.weights.is_empty() {
                    next.weights.push(std::mem::take(&mut self.weights[i]));
                }
            }
            next.geometry.indices.push(remap[i]);
        }
        if smooth {
            // Sum across the two sides of a UV seam, but never across unrelated
            // coincident vertices (for example the upper and lower eyelids).
            let g = &mut next.geometry;
            let mut sums = std::collections::HashMap::<u32, Vec3>::new();
            for tri in g.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| g.positions[i as usize]);
                let n = (b - a).cross(c - a);
                for i in tri {
                    *sums.entry(g.render_to_logical[*i as usize]).or_default() += n;
                }
            }
            for (n, id) in g.normals.iter_mut().zip(&g.render_to_logical) {
                *n = sums[id].normalize_or(*n);
            }
        }
        *self = next;
    }
}

/// Reduce only the triangles left after fitting and masking. Open contours are
/// fixed, including the cut lines between two overlapping clothes layers.
pub fn reduce(
    geometry: &RenderGeometry,
    weights: &[Vec<Influence>],
    kind: SurfaceKind,
    level: DetailLevel,
) -> HumanResult<ReducedSurface> {
    let n = geometry.positions.len();
    if geometry.normals.len() != n
        || geometry.uvs.len() != n
        || geometry.render_to_logical.len() != n
        || (!weights.is_empty() && weights.len() != n)
        || !geometry.indices.len().is_multiple_of(3)
        || geometry.indices.iter().any(|&i| i as usize >= n)
    {
        return Err(HumanError::new(
            ErrorCode::HumanGeometry,
            "",
            "incomplete render surface for reduction",
        ));
    }
    if level == DetailLevel::L0 {
        return Ok(ReducedSurface {
            geometry: geometry.clone(),
            weights: weights.to_vec(),
        });
    }
    // A refined surface has its logical mesh inside: a better start than the fine triangles.
    let geometry = geometry.unrefined().into_owned();
    let n = geometry.positions.len();
    let mut surface = ReducedSurface {
        weights: weights[..n.min(weights.len())].to_vec(),
        geometry,
    };
    let g = &mut surface.geometry;
    match kind {
        SurfaceKind::Brows(shape) => {
            g.indices = shape.detail_indices(level, n)?;
            // The roots follow the normal field of the face.
            surface.compact(false);
        }
        SurfaceKind::Face(FaceKind::Eyes) if n == 2 * crate::face::EYE_VERTICES => {
            g.indices = eyes(level);
            surface.compact(false);
        }
        SurfaceKind::Face(FaceKind::Lashes | FaceKind::Teeth) => {
            g.indices = strips(
                g,
                level,
                matches!(kind, SurfaceKind::Face(FaceKind::Lashes)),
            );
            surface.compact(true);
        }
        _ => {
            surface.compact(false);
            collapse::simplify(&mut surface, kind, level)?;
            // Keep the artist normals of the face during the close transition.
            surface.compact(!(level == DetailLevel::L1 && matches!(kind, SurfaceKind::Hm08Body)));
        }
    }
    Ok(surface)
}

// Keep both poles and choose rings around the iris before rings behind the lids.
// Every retained vertex still uses the original eye anchor.
fn eyes(level: DetailLevel) -> Vec<u32> {
    use crate::face::{EYE_SEGMENTS, EYE_VERTICES};
    let (rings, step): (&[usize], usize) = match level {
        DetailLevel::L1 => (&[2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 15], 2),
        DetailLevel::L2 => (&[3, 5, 7, 9, 11, 14], 4),
        _ => (&[5, 8, 12], 8),
    };
    let mut indices = Vec::new();
    for first in [0, EYE_VERTICES] {
        let pole = first as u32;
        let vertex =
            |r: usize, s: usize| (first + 1 + (r - 1) * EYE_SEGMENTS + s % EYE_SEGMENTS) as u32;
        for s in (0..EYE_SEGMENTS).step_by(step) {
            let mut a = vertex(rings[0], s);
            let mut b = vertex(rings[0], s + step);
            indices.extend([pole, a, b]);
            for &r in &rings[1..] {
                let c = vertex(r, s + step);
                let d = vertex(r, s);
                indices.extend([a, d, c, a, c, b]);
                (a, b) = (d, c);
            }
            indices.extend([a, (first + EYE_VERTICES - 1) as u32, b]);
        }
    }
    indices
}

// Lashes and tooth bands are independent row-major quad strips. Never connect
// different lids, the two jaws, or a wall to its hard-edged biting surface.
fn strips(g: &RenderGeometry, level: DetailLevel, lashes: bool) -> Vec<u32> {
    let stride = [1, 2, 3, 5][level as usize];
    let mut out = Vec::new();
    let mut quads = g.indices.as_chunks::<6>().0.iter().peekable();
    while let Some(q) = quads.next() {
        let first = q[0];
        let last = *q.iter().max().unwrap();
        let width = (last - first).saturating_sub(1);
        // Use the brow reduction rules for the curved strips. Preserve
        // the winding for each lid and never join neighbouring hairs.
        if lashes
            && width == 2
            && let Some(patch) = Patch::from_root(g.uvs[first as usize])
        {
            let (columns, rows) = patch.grid();
            if first as usize + ((columns + 1) * (rows + 1)) as usize > g.positions.len() {
                return g.indices.clone();
            }
            for _ in 1..columns * rows {
                if quads.next().is_none() {
                    return g.indices.clone();
                }
            }
            for mut triangle in patch.triangles_at(level) {
                if q[1] != first + 2 {
                    triangle.swap(1, 2);
                }
                out.extend(triangle.map(|i| first + i));
            }
            continue;
        }
        if width < 2 {
            return g.indices.clone();
        }
        let mut end = first + 1;
        while quads.peek().is_some_and(|next| next[0] == end) {
            end += 1;
            quads.next();
        }
        let mut i = first;
        while i < end {
            let j = (i + stride).min(end);
            if j + width >= g.positions.len() as u32 {
                return g.indices.clone();
            }
            let (a, b, c, d) = (i, j, j + width, i + width);
            if q[1] == first + 1 {
                out.extend([a, b, c, a, c, d]);
            } else {
                out.extend([a, c, b, a, d, c]);
            }
            i = j;
        }
    }
    out
}

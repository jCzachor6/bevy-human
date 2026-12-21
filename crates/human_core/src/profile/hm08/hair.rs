//! A thin strip and its supporting cap can share an edge in the texture
//! while their separate body bindings pull them apart on a fitted forehead.
use crate::{HumanRecipe, Vec3, attachment::AttachmentDefinition, deform::RenderSurface};
use std::collections::BTreeMap;

pub(crate) fn fit_hair(
    positions: &mut [Vec3],
    definition: &AttachmentDefinition,
    recipe: &HumanRecipe,
    eyes: Option<[Vec3; 2]>,
) {
    let pinned = |id: &str, rev: &str| {
        recipe
            .packages
            .iter()
            .any(|p| p.id.as_str() == id && p.revision == rev)
    };
    let id = definition.id.as_str();
    let flowing =
        id.starts_with("human.hair/hair/") && pinned("human.hair", "system-20240414-hm08-v2");
    let cropped = id.starts_with("human.wardrobe/hair/")
        && pinned("human.wardrobe", super::WARDROBE_REVISION);
    if recipe.model.as_str() != super::MODEL || !(flowing || cropped) {
        return;
    }
    if flowing {
        align_edges(positions, &definition.render);
    }
    // At the temples the flat triangles between neighbouring bindings can
    // pass through the convex scalp. Allow a small clearance above each ear.
    // Fade to zero before the front hairline and the long, free ends.
    if let Some([a, b]) = eyes {
        let width = a.distance(b);
        if width > 1e-5 {
            for p in positions {
                let q = (*p - (a + b) * 0.5) / width;
                let r = Vec3::new((q.x.abs() - 1.14) * 2.8, q.y - 0.64, q.z + 0.97);
                let weight = (1. - r.length_squared()).max(0.);
                p.x += q.x.signum() * 0.021 * width * weight * weight;
            }
        }
    }
}

fn align_edges(positions: &mut [Vec3], g: &RenderSurface) {
    // Let assemble_render report malformed topology without indexing it here.
    if g.render_to_logical.len() != g.uvs.len()
        || g.render_to_logical
            .iter()
            .any(|&v| v as usize >= positions.len())
        || g.indices.iter().any(|&i| i as usize >= g.uvs.len())
    {
        return;
    }
    // The short edge crosses a strand. The wide surface below has the same
    // UV at the root and a much longer transverse edge. Compare in UV space
    // so the classification does not change with head size.
    let mut across: Vec<_> = (0..g.uvs.len()).map(|i| (f32::INFINITY, i)).collect();
    for tri in g.indices.as_chunks::<3>().0 {
        for &a in tri {
            for &b in tri {
                if a == b {
                    continue;
                }
                let (i, j) = (a as usize, b as usize);
                let d = g.uvs[i].distance_squared(g.uvs[j]);
                if d < across[i].0 {
                    across[i] = (d, j);
                }
            }
        }
    }
    let mut cap = BTreeMap::new();
    let uv_key = |i: usize| g.uvs[i].to_array().map(f32::to_bits);
    for (i, &(span, _)) in across.iter().enumerate() {
        if span.is_finite() && span > 0.01_f32.powi(2) {
            cap.insert(uv_key(i), i);
        }
    }
    let mut moved = vec![false; positions.len()];
    for (i, &(span, j)) in across.iter().enumerate() {
        if span > 0.005_f32.powi(2) || i != across[j].1 {
            continue;
        }
        let Some(&k) = cap.get(&uv_key(i)) else {
            continue;
        };
        let [a, b, c] = [i, j, k].map(|v| g.render_to_logical[v] as usize);
        if moved[a] || moved[b] {
            continue;
        }
        let width = positions[a].distance(positions[b]);
        let gap = positions[c] - positions[a];
        let distance = gap.length();
        if distance <= 0.45 * width || distance > 4. * width {
            continue;
        }
        // Move the entire cross section, keeping its width, the UVs, the
        // fitted weights and a fraction of a strand of relief over the cap.
        let shift = gap * (1. - 0.45 * width / distance);
        positions[a] += shift;
        positions[b] += shift;
        moved[a] = true;
        moved[b] = true;
    }
}

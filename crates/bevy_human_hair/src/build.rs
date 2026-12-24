//! The fitted hair of one shape on one head. One build serves every actor with the same
//! hair product key; each actor keeps its own motion state.
use crate::{
    FiberAtlas, GuideLayout, HairKind, HairSpec, ScalpInput, beard::Jaw, chart::Chart,
    contact::Contact, error, layout::FIRST_AXIS, levels, look::strand_width, of_kind, paths::paths,
    ribbons,
};
use human_core::{
    ContentDigest, ErrorCode, HumanResult, Vec3,
    build::GeneratedPart,
    geometry::{Bounds, RenderGeometry},
    lod::ReducedSurface,
    rig::Influence,
};
use std::collections::HashMap;

/// Where a guide grows: a triangle of the skin and barycentric weights in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideBinding {
    /// The ID of the guide in its layout.
    pub guide: u32,
    /// The index of the triangle in [`crate::ScalpInput::triangles`].
    pub triangle: u32,
    /// Original logical vertex IDs, independent of render splits.
    pub vertices: [u32; 3],
    pub barycentric: [f32; 3],
}

/// A kind of hair surface, in draw order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum HairLayer {
    /// The thin layer at the roots that covers the scalp.
    #[default]
    Roots,
    /// Curved strips of the main volume.
    Strips,
    /// Smaller strips that cross the main volume.
    Wisps,
    /// Single tapered hairs at the part, the temples and the outline.
    Strands,
}

/// A strip of the hair surface: rows of two vertices from the root to the tip, over one tile
/// of the fiber atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HairStrip {
    pub layer: HairLayer,
    /// The ID of the guide that the strip follows, or of the bundle that it winds around.
    pub guide: u32,
    pub lock: u32,
    /// The number of rows. The rows of all strips follow each other in the surface, so row
    /// `k` of the hair has the vertices `2 k` and `2 k + 1`.
    pub rows: u32,
}

/// The fitted hair of a body beside its drawn surface: what the motion, the detail levels
/// and the inspection need to know about each vertex of [`HairSurface`].
#[derive(Clone, Debug, PartialEq)]
pub struct HairBuild {
    pub kind: HairKind,
    /// The hair product key of the build.
    pub key: ContentDigest,
    pub bindings: Vec<GuideBinding>,
    pub guides: Vec<HairGuide>,
    /// The tails and braids. The IDs of their axes are not IDs of guides.
    pub bundles: Vec<HairBundle>,
    /// The strips in the order of their vertices, layer after layer.
    pub strips: Vec<HairStrip>,
    /// The point of its curve that each row lies beside: an index in [`HairGuide::curve`],
    /// or in the knots of the bundle for a strip that winds around one.
    pub rows: Vec<u16>,
    pub bounds: Bounds,
    /// The key of the fiber atlas of the surface.
    pub atlas: ContentDigest,
}

/// The drawn surface of a build: all layers in one mesh, with the bone influences of each
/// vertex. The generated human holds it as a part.
pub type HairSurface = GeneratedPart;

/// Fitted knots in body space. The debug draw and motion use these same guides.
#[derive(Clone, Debug, PartialEq)]
pub struct HairGuide {
    pub id: u32,
    pub lock: u32,
    pub uv: [f32; 2],
    pub normal: Vec3,
    pub knots: Vec<Vec3>,
    /// The half width of the strip at each knot, in meters.
    pub widths: Vec<f32>,
    /// The points of the smooth curve through the knots that the rows of the strips follow,
    /// each with its distance from the root along the curve.
    pub curve: Vec<(Vec3, f32)>,
    /// The ID of the bundle that the guide joins, and how far each knot follows the axis of
    /// the bundle: 0 at the root, 1 from the tie on.
    pub bundle: Option<u32>,
    pub tied: Vec<f32>,
    /// Bone influences of the root. Empty without a rig.
    pub weights: Vec<Influence>,
}

/// Hair that moves as one piece from its tie on, such as a tail or a braid.
#[derive(Clone, Debug, PartialEq)]
pub struct HairBundle {
    pub id: u32,
    /// The knot of its guides at the tie. The axis starts there: its knot `k` lies beside
    /// the knot `tie + k` of each guide.
    pub tie: u32,
    /// Bone influences of the whole bundle. Empty without a rig.
    pub weights: Vec<Influence>,
    pub knots: Vec<Vec3>,
    /// The distance from each knot of the axis to the farthest guide of the bundle, in
    /// meters.
    pub radii: Vec<f32>,
}

/// Paint is shared separately from the shape of the fitted hair.
pub fn image_key(spec: &HairSpec) -> ContentDigest {
    let mut bytes = crate::generator().0.to_vec();
    bytes.extend(spec.seed.to_le_bytes());
    bytes.extend(spec.tint);
    bytes.extend(spec.gray.to_le_bytes());
    ContentDigest::of(&bytes)
}

/// Fit checked data from either the embedded programs or the host: a hair or a beard, with
/// its product key. Use the original model for the chart, the fitted logical head for growth
/// and the actual body (including a proxy, when selected) for final contact.
pub fn fit(
    of: (HairKind, ContentDigest),
    reference: &[Vec3],
    input: ScalpInput<'_>,
    visible: &RenderGeometry,
    layout: &GuideLayout,
    atlas: &FiberAtlas,
) -> HumanResult<(HairBuild, HairSurface)> {
    grow(of, reference, input, visible, layout, atlas).map_err(of_kind(of.0))
}

fn grow(
    (kind, key): (HairKind, ContentDigest),
    reference: &[Vec3],
    input: ScalpInput<'_>,
    visible: &RenderGeometry,
    layout: &GuideLayout,
    atlas: &FiberAtlas,
) -> HumanResult<(HairBuild, HairSurface)> {
    // A host can pair a valid layout with the wrong atlas. Check the
    // actual tile count before allocating the first vertex buffer.
    if let Some(guide) = layout
        .guides()
        .iter()
        .find(|g| g.tile as usize >= atlas.tiles().len())
    {
        return Err(error(
            ErrorCode::HumanGeometry,
            format!("guide {} is missing tile {}", guide.id, guide.tile),
        ));
    }
    let contact = Contact::new(input.landmarks, visible)?;
    let guides = layout.guides().iter();
    let (roots, (paths, bundles)) = match kind {
        HairKind::Scalp => {
            let chart = Chart::new(reference, input)?;
            let roots = guides.map(|guide| chart.bind(guide));
            let roots = roots.collect::<HumanResult<Vec<_>>>()?;
            let grown = paths(layout, &roots, &chart.carry, &contact)?;
            (roots, grown)
        }
        HairKind::Beard => {
            let jaw = Jaw::new(input)?;
            let roots = guides.map(|guide| jaw.bind(guide));
            let roots = roots.collect::<HumanResult<Vec<_>>>()?;
            (roots, (jaw.paths(layout, &contact)?, Vec::new()))
        }
    };
    let most = levels::budgets(kind)[0];
    let bundle = |id: u32| bundles.iter().find(|b| b.id == FIRST_AXIS + id);
    // The curves are those of the guides, in their order.
    type Curves = Vec<Vec<(Vec3, f32)>>;
    let draw = |apart: f32| -> HumanResult<([Sheet; 4], Curves)> {
        let mut sheets = std::array::from_fn(|_| Sheet::default());
        let mut curves = Vec::with_capacity(paths.len());
        for ((guide, root), path) in layout.guides().iter().zip(&roots).zip(&paths) {
            // The bed lies below the other hair. Nobody sees its bends.
            let coarse = if guide.layer == 0 { 1.8 } else { 1.0 };
            let line = (path, layout.knots(guide), apart * coarse);
            let from = (root, guide.tie.and_then(|tie| bundle(tie.bundle)));
            // The strips of a beard are narrow, and their middle keeps clear of the skin.
            let clear = |point| match kind {
                HairKind::Scalp => contact.over(point, 0.0025, root.point),
                HairKind::Beard => point,
            };
            let single = strand_width(kind);
            let skin = (contact.width, single, &clear as &dyn Fn(Vec3) -> Vec3);
            let curve = ribbons::emit(&mut sheets, guide, line, from, skin, atlas)?;
            curves.push(curve);
        }
        for band in layout.bands() {
            let bundle = bundle(band.bundle).expect("a checked layout has the bundle of each band");
            let sheet = &mut sheets[HairLayer::Strips as usize];
            let knot = (band.knot - bundle.tie) as usize;
            ribbons::wind(sheet, bundle, knot, contact.width, atlas);
        }
        Ok((sheets, curves))
    };
    // Much long hair has its rows farther apart, so that every hair stays in the budget.
    let mut apart = 1.0;
    let (sheets, curves) = loop {
        let drawn = draw(apart)?;
        let count = drawn.0.iter().map(|s| s.geometry.indices.len() / 3);
        let count = count.sum::<usize>();
        if count <= most || apart > 5.0 {
            break drawn;
        }
        apart *= (count as f32 / most as f32).max(1.04);
    };
    let guides = layout.guides().iter().zip(&roots).zip(paths).zip(curves);
    let guides = guides
        .map(|(((guide, root), path), curve)| HairGuide {
            id: guide.id,
            lock: guide.lock,
            uv: guide.root,
            normal: root.normal,
            knots: path.points,
            widths: layout
                .knots(guide)
                .iter()
                .map(|k| k.half_width * contact.width)
                .collect(),
            curve,
            bundle: guide.tie.map(|tie| FIRST_AXIS + tie.bundle),
            tied: path.tied,
            weights: root.weights.clone(),
        })
        .collect();
    let bindings = roots.into_iter().map(|root| root.binding).collect();
    let (mut strips, mut rows) = (Vec::new(), Vec::new());
    let mut surface = ReducedSurface::default();
    for sheet in sheets {
        strips.extend(sheet.strips);
        rows.extend(sheet.rows);
        surface.append(ReducedSurface {
            geometry: sheet.geometry,
            weights: sheet.weights,
        });
    }
    let ReducedSurface {
        mut geometry,
        weights,
    } = surface;
    if geometry.positions.is_empty() {
        return Err(error(
            ErrorCode::HumanGeometry,
            "the hair layout produced no strips",
        ));
    }
    geometry.render_to_logical = (0..geometry.positions.len() as u32).collect();
    let build = HairBuild {
        kind,
        key,
        bindings,
        guides,
        bundles,
        strips,
        rows,
        bounds: Bounds::from_positions(&geometry.positions)?,
        atlas: atlas.key(),
    };
    let surface = GeneratedPart {
        asset: kind.part(),
        material: kind.material(),
        geometry,
        skin_weights: weights,
    };
    Ok((build, surface))
}

/// The strips of one layer while the builder draws them.
#[derive(Default)]
pub(crate) struct Sheet {
    pub geometry: RenderGeometry,
    pub weights: Vec<Vec<Influence>>,
    pub strips: Vec<HairStrip>,
    pub rows: Vec<u16>,
}

/// What a row of the hair surface follows.
#[derive(Clone, Copy, Debug)]
pub struct HairRow {
    /// The number of its strip.
    pub strip: usize,
    /// The point of the curve beside it, and its distance from the root. A strip that winds
    /// around a bundle has the distance 0.
    pub point: Vec3,
    pub arc: f32,
}

impl HairBuild {
    /// The bytes of the build, without the headers of its lists.
    pub fn bytes(&self) -> usize {
        let guides = self.guides.iter().map(|g| {
            let knot = size_of::<Vec3>() + 2 * size_of::<f32>();
            size_of::<HairGuide>()
                + g.knots.len() * knot
                + size_of_val(&g.curve[..])
                + size_of_val(&g.weights[..])
        });
        guides.sum::<usize>()
            + size_of_val(&self.bindings[..])
            + size_of_val(&self.strips[..])
            + size_of_val(&self.rows[..])
    }

    /// What each row of the surface follows, in their order.
    pub fn rows(&self) -> impl Iterator<Item = HairRow> + '_ {
        let guides = self.guides.iter().map(|g| (g.id, &g.curve));
        let guides = guides.collect::<HashMap<_, _>>();
        let mut rows = self.rows.iter();
        self.strips.iter().enumerate().flat_map(move |(k, strip)| {
            let curve = guides.get(&strip.guide).copied();
            let bundle = self.bundles.iter().find(|b| b.id == strip.guide);
            let own = rows.by_ref().take(strip.rows as usize);
            let own = own.map(|&row| {
                let around = || bundle.and_then(|b| b.knots.get(row as usize));
                let on = curve.and_then(|c| c.get(row as usize)).copied();
                let (point, arc) = on
                    .or_else(|| Some((*around()?, 0.0)))
                    .expect("a build has the curve of each strip");
                HairRow {
                    strip: k,
                    point,
                    arc,
                }
            });
            own.collect::<Vec<_>>()
        })
    }

    /// The number of vertices of the surface.
    pub fn vertices(&self) -> usize {
        2 * self.rows.len()
    }
}

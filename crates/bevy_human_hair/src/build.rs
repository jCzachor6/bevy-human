//! The fitted hair of one shape on one head. One build serves every actor with the same
//! hair product key; each actor keeps its own motion state.
use crate::{
    FiberAtlas, GuideLayout, HairSpec, ScalpInput, chart::Chart, contact::Contact, error, ribbons,
};
use human_core::{
    AssetId, ContentDigest, ErrorCode, HumanResult, Vec2, Vec3,
    build::GeneratedPart,
    geometry::{Bounds, RenderGeometry},
    hair::PACKAGE,
    rig::Influence,
};

/// Where a guide grows: a triangle of the scalp and barycentric weights in it.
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

/// A surface of the hair. Each vertex keeps the ID of its guide and its distance along
/// the guide, for motion.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HairSurface {
    pub layer: HairLayer,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Along the hair, with the handedness in the fourth value.
    pub tangents: Vec<[f32; 4]>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    pub guides: Vec<u32>,
    pub locks: Vec<u32>,
    /// Vector from the rest curve to the vertex in body space, in meters.
    pub offsets: Vec<Vec3>,
    /// The distance from the root along the guide, in meters.
    pub arc: Vec<f32>,
    /// Bone influences of each vertex. Empty without a rig.
    pub weights: Vec<Vec<Influence>>,
}

/// The hair of a body, shared by the renderer, bakes and GLB export.
#[derive(Clone, Debug, PartialEq)]
pub struct HairBuild {
    /// The hair product key of the build.
    pub key: ContentDigest,
    pub bindings: Vec<GuideBinding>,
    pub guides: Vec<HairGuide>,
    pub surfaces: Vec<HairSurface>,
    pub bounds: Bounds,
    /// The key of the fiber atlas of the surfaces.
    pub atlas: ContentDigest,
}

/// Fitted knots in body space. The debug draw and motion use these same guides.
#[derive(Clone, Debug, PartialEq)]
pub struct HairGuide {
    pub id: u32,
    pub lock: u32,
    pub uv: [f32; 2],
    pub normal: Vec3,
    pub knots: Vec<Vec3>,
}

/// The part and material are generated. Neither ID is a package dependency.
pub fn asset() -> AssetId {
    AssetId::new(format!("{PACKAGE}/parts/scalp")).expect("constant hair identifier")
}

pub fn material() -> AssetId {
    AssetId::new(format!("{PACKAGE}/materials/fibers")).expect("constant hair identifier")
}

/// Paint is shared separately from the shape of the fitted hair.
pub fn image_key(spec: &HairSpec) -> ContentDigest {
    let mut bytes = crate::generator().0.to_vec();
    bytes.extend(spec.seed.to_le_bytes());
    bytes.extend(spec.tint.unwrap_or_default());
    bytes.push(spec.tint.is_some() as u8);
    bytes.extend(spec.gray.to_le_bytes());
    ContentDigest::of(&bytes)
}

/// Fit checked data from either the embedded programs or the host. Use the
/// original model for the chart, the fitted logical head for growth and the
/// actual body (including a proxy, when selected) for final contact.
pub fn fit(
    key: ContentDigest,
    reference: &[Vec3],
    input: ScalpInput<'_>,
    visible: &RenderGeometry,
    layout: &GuideLayout,
    atlas: &FiberAtlas,
) -> HumanResult<HairBuild> {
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
    let chart = Chart::new(reference, input)?;
    let contact = Contact::new(input.landmarks, visible)?;
    let mut bindings = Vec::with_capacity(layout.guides().len());
    let mut guides = Vec::with_capacity(layout.guides().len());
    let mut layers = [
        HairLayer::Roots,
        HairLayer::Strips,
        HairLayer::Wisps,
        HairLayer::Strands,
    ]
    .map(|layer| HairSurface {
        layer,
        ..Default::default()
    });
    for guide in layout.guides() {
        let root = chart.bind(guide)?;
        let profile = layout.knots(guide);
        let knots = ribbons::grow(guide, profile, &root, &contact)?;
        ribbons::emit(&mut layers, guide, &knots, profile, &root, &contact, atlas)?;
        bindings.push(root.binding);
        guides.push(HairGuide {
            id: guide.id,
            lock: guide.lock,
            uv: guide.root,
            normal: root.normal,
            knots,
        });
    }
    let surfaces = layers
        .into_iter()
        .filter(|s| !s.positions.is_empty())
        .collect::<Vec<_>>();
    let mut bounds = Bounds {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };
    for surface in &surfaces {
        let b = Bounds::from_positions(&surface.positions)?;
        bounds.min = bounds.min.min(b.min);
        bounds.max = bounds.max.max(b.max);
    }
    if surfaces.is_empty() {
        return Err(error(
            ErrorCode::HumanGeometry,
            "the hair layout produced no strips",
        ));
    }
    Ok(HairBuild {
        key,
        bindings,
        guides,
        surfaces,
        bounds,
        atlas: atlas.key(),
    })
}

impl HairBuild {
    /// The four layers share a masked atlas. Batch them into a single draw
    /// and preserve their order for inspection, skinning and export.
    pub fn part(&self) -> GeneratedPart {
        let mut geometry = RenderGeometry::default();
        let mut skin_weights = Vec::new();
        for surface in &self.surfaces {
            let start = geometry.positions.len() as u32;
            geometry.positions.extend_from_slice(&surface.positions);
            geometry.normals.extend_from_slice(&surface.normals);
            geometry.uvs.extend_from_slice(&surface.uvs);
            geometry
                .indices
                .extend(surface.indices.iter().map(|i| i + start));
            skin_weights.extend_from_slice(&surface.weights);
        }
        geometry.render_to_logical = (0..geometry.positions.len() as u32).collect();
        GeneratedPart {
            asset: asset(),
            material: material(),
            geometry,
            skin_weights,
        }
    }
}

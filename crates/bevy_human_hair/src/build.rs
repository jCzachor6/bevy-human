//! The fitted hair of one shape on one head. One build serves every actor with the same
//! hair product key; each actor keeps its own motion state.
use human_core::{ContentDigest, Vec2, Vec3, geometry::Bounds, rig::Influence};

/// Where a guide grows: a triangle of the scalp and barycentric weights in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideBinding {
    /// The ID of the guide in its layout.
    pub guide: u32,
    /// The index of the triangle in [`crate::ScalpInput::triangles`].
    pub triangle: u32,
    pub barycentric: [f32; 3],
}

/// A kind of hair surface, in draw order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HairLayer {
    /// The thin layer at the roots that covers the scalp.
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
#[derive(Clone, Debug, PartialEq)]
pub struct HairSurface {
    pub layer: HairLayer,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Along the hair, with the handedness in the fourth value.
    pub tangents: Vec<[f32; 4]>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    pub guides: Vec<u32>,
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
    pub surfaces: Vec<HairSurface>,
    pub bounds: Bounds,
    /// The key of the fiber atlas of the surfaces.
    pub atlas: ContentDigest,
}

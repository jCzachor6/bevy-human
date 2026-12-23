//! Clothing meshes and fitted bindings.
//!
//! All positions in this module are in metres.
//! A clothing mesh uses the same coordinate space as the hm08 reference body.
//! That is the rest pose of the generated body, with no deformation applied.

use human_core::attachment::{AxisScale, Cloth};
use human_core::geometry::Polygon;
use human_core::{Vec2, Vec3};
use std::collections::BTreeMap;

/// A clothing mesh that a caller supplies for fitting.
///
/// The positions are in metres in the reference-body space.
/// The `uvs` slice holds one UV coordinate for each position.
/// Each polygon has three or four corners.
/// Each vertex belongs to exactly one entry of `groups`.
/// Each group name matches a group of the reference body.
/// Every vertex is referenced by at least one polygon.
#[derive(Clone, Debug)]
pub struct ClothingMesh {
    /// The vertex positions in metres in the reference-body space.
    pub positions: Vec<Vec3>,
    /// One UV coordinate for each position in `positions`.
    pub uvs: Vec<Vec2>,
    /// The polygons of the mesh.
    ///
    /// Each polygon has three or four corners.
    /// Each corner refers to a position and to a UV coordinate.
    pub polygons: Vec<Polygon>,
    /// The vertex groups of the mesh, by group name.
    ///
    /// Each vertex appears in exactly one group.
    /// Each group name matches a group of the reference body.
    pub groups: BTreeMap<String, Vec<u32>>,
    /// The free weight of each position and the fabric, for a garment that moves on its own.
    pub cloth: Option<Cloth>,
    /// How often the drawn surface is refined at full detail, from 0 to 2. The polygons then
    /// give the shape of a smooth surface: a border stays a smooth curve, and a turn needs a
    /// row of polygons at each side to stay tight.
    pub subdivision: u8,
}

/// The fitted binding of one clothing vertex.
///
/// The three reference vertices and the three weights form an affine fit.
/// The weights sum to one.
/// The offset is in metres in the reference-body space.
/// Applying the weights and the offset to a deformed body gives the fitted position.
#[derive(Clone, Debug, PartialEq)]
pub struct FittedVertex {
    /// The three reference body vertex indices.
    pub vertices: [u32; 3],
    /// The three affine weights for the reference vertices.
    pub weights: [f32; 3],
    /// The offset in metres in the reference-body space.
    pub offset: Vec3,
}

/// The result of fitting one clothing mesh to the reference body.
///
/// The bindings hold one entry for each clothing vertex.
/// The entries keep the order of the input positions.
/// The scale entries keep the pack axis order `[x, y, z]`.
/// A scale entry is `None` when the axis has no usable scale pair.
/// The delete vertices are sorted and unique.
#[derive(Clone, Debug)]
pub struct FittedClothing {
    /// One fitted binding for each clothing vertex, in input order.
    pub bindings: Vec<FittedVertex>,
    /// The scale pair for each pack axis, in the order `[x, y, z]`.
    pub scale: [Option<AxisScale>; 3],
    /// The sorted reference body vertices that the clothing hides completely.
    pub delete_vertices: Vec<u32>,
}
